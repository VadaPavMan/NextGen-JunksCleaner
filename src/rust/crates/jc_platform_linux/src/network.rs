//! Linux native network adapters reading `/sys/class/net`, `/proc/net/{route,arp,tcp,udp}`,
//! `/etc/resolv.conf`, `libc::getifaddrs`, and unprivileged ping fallback.

use core::ffi::CStr;
use core::net::{Ipv4Addr, Ipv6Addr};
use core::ptr;
use std::collections::HashMap;
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::process::Command;
use std::time::{Duration, Instant};

use jc_abi::network_model::{
    JC_NET_ADAPTER_ETHERNET, JC_NET_ADAPTER_LOOPBACK, JC_NET_ADAPTER_OTHER, JC_NET_ADAPTER_VIRTUAL,
    JC_NET_ADAPTER_WIFI, NativeAdapterInfo, NativeIcmpReply, NativeSocketEntry,
};

pub fn get_local_hostname() -> String {
    fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn parse_proc_net_route_gateways() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(txt) = fs::read_to_string("/proc/net/route") else {
        return map;
    };
    for line in txt.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 3 && cols[1] == "00000000" {
            if let Ok(gw_raw) = u32::from_str_radix(cols[2], 16) {
                let ip = Ipv4Addr::from(gw_raw.to_ne_bytes());
                map.insert(cols[0].to_string(), ip.to_string());
            }
        }
    }
    map
}

fn parse_resolv_conf() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(txt) = fs::read_to_string("/etc/resolv.conf") else {
        return out;
    };
    for line in txt.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("nameserver") {
            let ns = rest.trim();
            if !ns.is_empty() && !out.contains(&ns.to_string()) {
                out.push(ns.to_string());
            }
        }
    }
    out
}

fn prefix_len_to_mask(prefix: u32) -> String {
    let p = prefix.min(32);
    let m = if p == 0 { 0u32 } else { !0u32 << (32 - p) };
    Ipv4Addr::from(m).to_string()
}

pub fn enumerate_adapters() -> Vec<NativeAdapterInfo> {
    let gateways = parse_proc_net_route_gateways();
    let dns_servers = parse_resolv_conf();
    let mut if_ips: HashMap<String, (String, u32, String)> = HashMap::new();

    let mut ifa_ptr: *mut libc::ifaddrs = ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut ifa_ptr) } == 0 && !ifa_ptr.is_null() {
        let mut cur = ifa_ptr;
        while !cur.is_null() {
            let ifa = unsafe { &*cur };
            if !ifa.ifa_name.is_null() && !ifa.ifa_addr.is_null() {
                let name = unsafe { CStr::from_ptr(ifa.ifa_name) }
                    .to_string_lossy()
                    .into_owned();
                let family = unsafe { (*ifa.ifa_addr).sa_family } as i32;
                let entry = if_ips.entry(name).or_default();
                if family == libc::AF_INET && entry.0.is_empty() {
                    let sin = unsafe { &*(ifa.ifa_addr.cast::<libc::sockaddr_in>()) };
                    entry.0 = Ipv4Addr::from(sin.sin_addr.s_addr.to_ne_bytes()).to_string();
                    if !ifa.ifa_netmask.is_null() {
                        let mask = unsafe { &*(ifa.ifa_netmask.cast::<libc::sockaddr_in>()) };
                        entry.1 = u32::from_be(mask.sin_addr.s_addr).count_ones();
                    }
                } else if family == libc::AF_INET6 && entry.2.is_empty() {
                    let sin6 = unsafe { &*(ifa.ifa_addr.cast::<libc::sockaddr_in6>()) };
                    entry.2 = Ipv6Addr::from(sin6.sin6_addr.s6_addr).to_string();
                }
            }
            cur = ifa.ifa_next;
        }
        unsafe { libc::freeifaddrs(ifa_ptr) };
    }

    let mut adapters = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return adapters;
    };
    for ent in entries.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        let base = ent.path();
        let oper = fs::read_to_string(base.join("operstate"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let is_up = oper == "up" || oper == "unknown";
        let is_wifi = base.join("wireless").is_dir();
        let adapter_kind = if name == "lo" {
            JC_NET_ADAPTER_LOOPBACK
        } else if is_wifi {
            JC_NET_ADAPTER_WIFI
        } else if name.starts_with("en") || name.starts_with("eth") {
            JC_NET_ADAPTER_ETHERNET
        } else if name.starts_with("docker")
            || name.starts_with("veth")
            || name.starts_with("tun")
            || name.starts_with("wg")
            || name.starts_with("vir")
        {
            JC_NET_ADAPTER_VIRTUAL
        } else {
            JC_NET_ADAPTER_OTHER
        };

        let mac_str = fs::read_to_string(base.join("address"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let mut mac_bytes = None;
        let parts: Vec<&str> = mac_str.split(':').collect();
        if parts.len() == 6 {
            let mut b = [0u8; 6];
            if parts
                .iter()
                .enumerate()
                .all(|(i, p)| u8::from_str_radix(p, 16).map(|v| b[i] = v).is_ok())
                && b != [0u8; 6]
            {
                mac_bytes = Some(b);
            }
        }

        let mtu = fs::read_to_string(base.join("mtu"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(1500);
        let speed = fs::read_to_string(base.join("speed"))
            .ok()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(0) as u64;

        let (ipv4_address, ipv4_prefix_len, ipv6_address) =
            if_ips.get(&name).cloned().unwrap_or_default();
        let gateway_ipv4 = gateways.get(&name).cloned().unwrap_or_default();
        let subnet_mask = if !ipv4_address.is_empty() {
            prefix_len_to_mask(ipv4_prefix_len)
        } else {
            String::new()
        };

        adapters.push(NativeAdapterInfo {
            adapter_kind,
            is_up,
            is_default: is_up
                && !gateway_ipv4.is_empty()
                && adapter_kind != JC_NET_ADAPTER_LOOPBACK,
            has_wifi: is_wifi,
            dhcp_enabled: false,
            ipv4_prefix_len,
            mtu,
            wifi_signal_percent: 0,
            wifi_rssi_dbm: 0,
            wifi_channel: 0,
            wifi_freq_mhz: 0,
            tx_link_mbps: speed,
            rx_link_mbps: speed,
            name: name.clone(),
            description: if is_wifi {
                "Wireless Network Adapter".into()
            } else {
                format!("Linux Network Interface ({name})")
            },
            mac_bytes,
            ipv4_address,
            subnet_mask,
            ipv6_address,
            gateway_ipv4,
            dhcp_server: String::new(),
            dns_servers: dns_servers.clone(),
            ..Default::default()
        });
    }

    adapters
}

pub fn icmp_echo(target: Ipv4Addr, ttl: Option<u8>, timeout_ms: u32) -> NativeIcmpReply {
    let wait_sec = ((timeout_ms.max(1000)) / 1000).max(1).to_string();
    let target_s = target.to_string();
    let mut cmd = Command::new("ping");
    cmd.args(["-c", "1", "-W", &wait_sec]);
    if let Some(t) = ttl {
        cmd.args(["-t", &t.to_string()]);
    }
    cmd.arg(&target_s);

    let start = Instant::now();
    if let Ok(output) = cmd.output() {
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let stdout = String::from_utf8_lossy(&output.stdout);
        if output.status.success() {
            let rtt = stdout
                .split("time=")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .and_then(|n| n.parse::<f64>().ok())
                .unwrap_or(elapsed_ms);
            return NativeIcmpReply {
                responder_ip: target_s,
                rtt_ms: rtt,
                ttl: 64,
                is_echo_reply: true,
                ..Default::default()
            };
        }
        if stdout.contains("Time to live exceeded") || stdout.contains("From ") {
            let hop_ip = stdout
                .split("From ")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .unwrap_or("")
                .trim_end_matches(':')
                .to_string();
            return NativeIcmpReply {
                responder_ip: hop_ip,
                rtt_ms: elapsed_ms,
                is_ttl_expired: true,
                ..Default::default()
            };
        }
    }

    // Fallback TCP port 443 / 80 timing when unprivileged ICMP is blocked
    if ttl.is_none() {
        for port in [443u16, 80] {
            let t0 = Instant::now();
            if TcpStream::connect_timeout(
                &SocketAddr::from((target, port)),
                Duration::from_millis(timeout_ms.max(200) as u64),
            )
            .is_ok()
            {
                return NativeIcmpReply {
                    responder_ip: target_s,
                    rtt_ms: t0.elapsed().as_secs_f64() * 1000.0,
                    ttl: 64,
                    is_echo_reply: true,
                    ..Default::default()
                };
            }
        }
    }

    NativeIcmpReply {
        timed_out: true,
        ..Default::default()
    }
}

pub fn read_arp_table() -> HashMap<Ipv4Addr, [u8; 6]> {
    let mut map = HashMap::new();
    let Ok(txt) = fs::read_to_string("/proc/net/arp") else {
        return map;
    };
    for line in txt.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4
            && let Ok(ip) = cols[0].parse::<Ipv4Addr>()
        {
            let parts: Vec<&str> = cols[3].split(':').collect();
            if parts.len() == 6 {
                let mut mac = [0u8; 6];
                if parts
                    .iter()
                    .enumerate()
                    .all(|(i, p)| u8::from_str_radix(p, 16).map(|v| mac[i] = v).is_ok())
                    && mac != [0u8; 6]
                {
                    map.insert(ip, mac);
                }
            }
        }
    }
    map
}

pub fn probe_arp(dst: Ipv4Addr) -> Option<[u8; 6]> {
    // Trigger ARP resolution quietly via TCP connect attempt, then re-read `/proc/net/arp`.
    let _ = TcpStream::connect_timeout(&SocketAddr::from((dst, 80)), Duration::from_millis(60));
    read_arp_table().get(&dst).copied()
}

pub fn reverse_dns(_ip: Ipv4Addr) -> String {
    String::new()
}

pub fn list_active_sockets() -> Vec<NativeSocketEntry> {
    let mut out = Vec::new();
    for (proto, path) in [("TCP", "/proc/net/tcp"), ("UDP", "/proc/net/udp")] {
        let Ok(txt) = fs::read_to_string(path) else {
            continue;
        };
        for line in txt.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 {
                continue;
            }
            let Some((l_ip, l_port)) = cols[1].split_once(':') else {
                continue;
            };
            let Some((r_ip, r_port)) = cols[2].split_once(':') else {
                continue;
            };
            let Ok(l_addr_u32) = u32::from_str_radix(l_ip, 16) else {
                continue;
            };
            let Ok(r_addr_u32) = u32::from_str_radix(r_ip, 16) else {
                continue;
            };
            let l_p = u32::from_str_radix(l_port, 16).unwrap_or(0);
            let r_p = u32::from_str_radix(r_port, 16).unwrap_or(0);
            let st_code = u8::from_str_radix(cols[3], 16).unwrap_or(0);
            let state = match (proto, st_code) {
                ("TCP", 0x0A) => "LISTEN",
                ("TCP", 0x01) => "ESTABLISHED",
                ("TCP", 0x06) => "TIME_WAIT",
                ("TCP", 0x08) => "CLOSE_WAIT",
                ("UDP", _) => "LISTEN",
                _ => "ACTIVE",
            };
            let is_listening = state == "LISTEN";
            out.push(NativeSocketEntry {
                pid: 0,
                local_port: l_p,
                remote_port: if is_listening { 0 } else { r_p },
                is_listening,
                protocol: proto.into(),
                local_addr: Ipv4Addr::from(l_addr_u32.to_ne_bytes()).to_string(),
                remote_addr: if is_listening {
                    "*".into()
                } else {
                    Ipv4Addr::from(r_addr_u32.to_ne_bytes()).to_string()
                },
                state: state.into(),
                process_name: String::new(),
            });
        }
    }
    out
}
