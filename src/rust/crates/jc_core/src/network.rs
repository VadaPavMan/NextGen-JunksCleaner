//! Platform-neutral network intelligence: OUI MAC vendor lookup, Wi-Fi channel/security
//! analysis, strict local-probe IPv4 validation, and ping/latency math.

use core::ffi::c_void;
use core::mem::zeroed;
use core::net::{Ipv4Addr, SocketAddr};
use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use jc_abi::ffi::{alloc_c_array, cancel_requested, copy_cstr, cstr_to_str, free_c_array};
use jc_abi::{
    JC_CURRENT_ABI_VERSION, JC_ERROR_CANCELLED, JC_ERROR_INVALID_ARGUMENT, JC_ERROR_IO_ERROR,
    JC_NET_RISK_HIGH, JC_NET_RISK_INFO, JC_NET_RISK_LOW, JC_NET_RISK_MEDIUM, JC_OK, JC_PORT_OPEN,
    JcStatus, jc_lan_device_t, jc_lan_scan_options_t, jc_lan_scan_result_t, jc_net_connection_t,
    jc_net_connections_result_t, jc_network_adapter_t, jc_network_overview_t, jc_ping_options_t,
    jc_ping_result_t, jc_port_probe_entry_t, jc_port_probe_options_t, jc_port_probe_result_t,
    jc_traceroute_hop_t, jc_traceroute_options_t, jc_traceroute_result_t,
};
use std::collections::HashSet;
use std::ffi::CString;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use jc_platform_windows::network as plat;

#[cfg(target_os = "linux")]
use jc_platform_linux::network as plat;

struct CancelTokenRef(*const c_void);
// SAFETY: Read-only atomic polling across scoped worker threads within one active FFI call.
unsafe impl Sync for CancelTokenRef {}
impl CancelTokenRef {
    #[inline]
    fn is_cancelled(&self) -> bool {
        unsafe { cancel_requested(self.0.cast::<i32>()) }
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn build_dns_ptr_query(ip: Ipv4Addr, tx_id: u16) -> Vec<u8> {
    let [a, b, c, d] = ip.octets();
    let qname_str = format!("{d}.{c}.{b}.{a}.in-addr.arpa");
    let mut pkt = Vec::with_capacity(18 + qname_str.len());
    pkt.extend_from_slice(&tx_id.to_be_bytes());
    pkt.extend_from_slice(&0x0100_u16.to_be_bytes()); // standard query RD=1
    pkt.extend_from_slice(&1_u16.to_be_bytes()); // QDCOUNT=1
    pkt.extend_from_slice(&[0u8; 6]); // AN/NS/AR counts
    for label in qname_str.split('.') {
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&12_u16.to_be_bytes()); // QTYPE=PTR
    pkt.extend_from_slice(&1_u16.to_be_bytes()); // QCLASS=IN
    pkt
}

fn decode_dns_name(buf: &[u8], start: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut off = start;
    let mut next_after_ptr: Option<usize> = None;
    for _depth in 0..16 {
        let len = *buf.get(off)?;
        if len == 0 {
            let end_off = next_after_ptr.unwrap_or(off + 1);
            return Some((labels.join("."), end_off));
        }
        if (len & 0xC0) == 0xC0 {
            let b2 = *buf.get(off + 1)?;
            if next_after_ptr.is_none() {
                next_after_ptr = Some(off + 2);
            }
            off = (((len & 0x3F) as usize) << 8) | (b2 as usize);
            continue;
        }
        let l = len as usize;
        let end = off + 1 + l;
        if end > buf.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&buf[off + 1..end]).into_owned());
        off = end;
    }
    None
}

fn parse_dns_ptr_response(buf: &[u8], expected_tx_id: u16) -> Option<String> {
    if buf.len() < 12 {
        return None;
    }
    let tx_id = u16::from_be_bytes([buf[0], buf[1]]);
    if tx_id != expected_tx_id {
        return None;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    if ancount == 0 {
        return None;
    }
    let mut off = 12;
    for _ in 0..qdcount {
        let (_, next) = decode_dns_name(buf, off)?;
        off = next + 4; // QTYPE + QCLASS
    }
    for _ in 0..ancount {
        let (_, next) = decode_dns_name(buf, off)?;
        if next + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[next], buf[next + 1]]);
        let rdlen = u16::from_be_bytes([buf[next + 8], buf[next + 9]]) as usize;
        let rdata_off = next + 10;
        if rdata_off + rdlen > buf.len() {
            return None;
        }
        if rtype == 12
            && let Some((name, _)) = decode_dns_name(buf, rdata_off)
        {
            let clean = name.trim_end_matches('.').trim().to_string();
            if !clean.is_empty() {
                return Some(clean);
            }
        }
        off = rdata_off + rdlen;
    }
    None
}

fn parse_netbios_nbstat_response(buf: &[u8], expected_tx_id: u16) -> Option<String> {
    if buf.len() < 57 {
        return None;
    }
    let tx_id = u16::from_be_bytes([buf[0], buf[1]]);
    if tx_id != expected_tx_id {
        return None;
    }
    let mut off = 12;
    // Skip Answer RR name (either compression pointer or labels)
    while off < buf.len() {
        let b = buf[off];
        if b == 0 {
            off += 1;
            break;
        }
        if (b & 0xC0) == 0xC0 {
            off += 2;
            break;
        }
        off += 1 + (b as usize);
    }
    // TYPE(2) + CLASS(2) + TTL(4) + RDLENGTH(2)
    off += 10;
    let num_names = *buf.get(off)? as usize;
    off += 1;
    for i in 0..num_names {
        let rec_off = off + i * 18;
        if rec_off + 18 > buf.len() {
            break;
        }
        let suffix = buf[rec_off + 15];
        let flags = u16::from_be_bytes([buf[rec_off + 16], buf[rec_off + 17]]);
        // Unique name (not group 0x8000), Workstation (0x00) or File Server (0x20)
        if (flags & 0x8000) == 0 && (suffix == 0x00 || suffix == 0x20) {
            let raw = String::from_utf8_lossy(&buf[rec_off..rec_off + 15]);
            let clean = raw.trim_matches(['\0', ' ']).trim().to_string();
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

fn fast_udp_dns_ptr(
    target_ip: Ipv4Addr,
    dns_server: Ipv4Addr,
    port: u16,
    timeout: Duration,
) -> Option<String> {
    let tx_id = 0x51A0_u16 ^ u16::from(target_ip.octets()[3]);
    let pkt = build_dns_ptr_query(target_ip, tx_id);
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = sock.set_read_timeout(Some(timeout));
    let _ = sock.set_write_timeout(Some(timeout));
    sock.send_to(&pkt, (dns_server, port)).ok()?;
    let mut buf = [0u8; 512];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    parse_dns_ptr_response(&buf[..n], tx_id)
}

fn fast_udp_netbios_name(target_ip: Ipv4Addr, timeout: Duration) -> Option<String> {
    let tx_id = 0x7B20_u16 ^ u16::from(target_ip.octets()[3]);
    let mut pkt = [0u8; 50];
    pkt[0..2].copy_from_slice(&tx_id.to_be_bytes());
    pkt[4..6].copy_from_slice(&1_u16.to_be_bytes()); // QDCOUNT=1 (AN=0, Flags=0)
    pkt[12] = 0x20;
    pkt[13..45].copy_from_slice(b"CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    pkt[45] = 0x00;
    pkt[46..48].copy_from_slice(&0x0021_u16.to_be_bytes()); // NBSTAT
    pkt[48..50].copy_from_slice(&0x0001_u16.to_be_bytes()); // IN

    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = sock.set_read_timeout(Some(timeout));
    let _ = sock.set_write_timeout(Some(timeout));
    sock.send_to(&pkt, (target_ip, 137)).ok()?;
    let mut buf = [0u8; 1024];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    parse_netbios_nbstat_response(&buf[..n], tx_id)
}

fn resolve_lan_hostname_fast(
    ip: Ipv4Addr,
    gateway: Option<Ipv4Addr>,
    local_dns: Option<Ipv4Addr>,
) -> String {
    let short_wait = Duration::from_millis(200);
    if let Some(gw) = gateway
        && let Some(name) = fast_udp_dns_ptr(ip, gw, 53, short_wait)
    {
        return name;
    }
    if let Some(dns) = local_dns
        && Some(dns) != gateway
        && is_authorized_local_probe_ip(dns)
        && let Some(name) = fast_udp_dns_ptr(ip, dns, 53, short_wait)
    {
        return name;
    }
    if let Some(name) = fast_udp_netbios_name(ip, Duration::from_millis(220)) {
        return name;
    }
    if let Some(name) = fast_udp_dns_ptr(ip, ip, 5353, Duration::from_millis(160)) {
        return name;
    }
    String::new()
}

fn resolve_ipv4(host: &str) -> Result<(Ipv4Addr, f64), String> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return Err("Host cannot be empty".into());
    }
    if let Ok(ip) = trimmed.parse::<Ipv4Addr>() {
        return Ok((ip, 0.0));
    }
    let t0 = Instant::now();
    let addrs = (trimmed, 0u16)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for '{trimmed}': {e}"))?;
    let dns_ms = t0.elapsed().as_secs_f64() * 1000.0;
    for sa in addrs {
        if let SocketAddr::V4(v4) = sa {
            return Ok((*v4.ip(), dns_ms));
        }
    }
    Err(format!("No IPv4 address resolved for '{trimmed}'"))
}

/// Collect adapter inventory, Wi-Fi radio/link metadata, gateway, DNS, and primary interface.
///
/// # Safety
/// Caller must free `out_overview` internals via [`free_network_overview`].
pub unsafe fn get_network_overview(out_overview: &mut jc_network_overview_t) -> JcStatus {
    let adapters = plat::enumerate_adapters();
    let host = plat::get_local_hostname();

    let mut primary_idx: i32 = -1;
    for (idx, a) in adapters.iter().enumerate() {
        if a.is_default && (primary_idx < 0 || a.has_wifi) {
            primary_idx = idx as i32;
        }
    }
    if primary_idx < 0 {
        for (idx, a) in adapters.iter().enumerate() {
            if a.is_up && !a.ipv4_address.is_empty() && a.ipv4_address != "127.0.0.1" {
                primary_idx = idx as i32;
                break;
            }
        }
    }

    let mut c_list = Vec::with_capacity(adapters.len());
    for a in &adapters {
        let mut row: jc_network_adapter_t = unsafe { zeroed() };
        row.adapter_kind = a.adapter_kind;
        row.is_up = u32::from(a.is_up);
        row.is_default = u32::from(a.is_default);
        row.has_wifi = u32::from(a.has_wifi);
        row.dhcp_enabled = u32::from(a.dhcp_enabled);
        row.ipv4_prefix_len = a.ipv4_prefix_len;
        row.mtu = a.mtu;
        row.wifi_signal_percent = a.wifi_signal_percent;
        row.wifi_rssi_dbm = a.wifi_rssi_dbm;
        row.tx_link_mbps = a.tx_link_mbps;
        row.rx_link_mbps = a.rx_link_mbps;

        copy_cstr(&mut row.name, &a.name);
        copy_cstr(&mut row.description, &a.description);
        if let Some(mac) = &a.mac_bytes {
            copy_cstr(&mut row.mac_address, &format_mac(mac));
            copy_cstr(&mut row.mac_vendor, lookup_oui_vendor(mac));
        }
        copy_cstr(&mut row.ipv4_address, &a.ipv4_address);
        copy_cstr(&mut row.subnet_mask, &a.subnet_mask);
        copy_cstr(&mut row.ipv6_address, &a.ipv6_address);
        copy_cstr(&mut row.gateway_ipv4, &a.gateway_ipv4);
        copy_cstr(&mut row.dhcp_server, &a.dhcp_server);
        copy_cstr(&mut row.dns_servers, &a.dns_servers.join(", "));

        if a.has_wifi {
            let (ch, mhz, band) = normalize_wifi_channel(a.wifi_freq_mhz, a.wifi_channel);
            row.wifi_channel = ch;
            row.wifi_freq_mhz = mhz;
            copy_cstr(&mut row.wifi_ssid, &a.wifi_ssid);
            copy_cstr(&mut row.wifi_bssid, &a.wifi_bssid);
            copy_cstr(&mut row.wifi_phy_type, &a.wifi_phy_type);
            copy_cstr(&mut row.wifi_band, band);
            copy_cstr(&mut row.wifi_auth, &a.wifi_auth);
            copy_cstr(&mut row.wifi_cipher, &a.wifi_cipher);
            copy_cstr(
                &mut row.security_note,
                assess_wifi_security(&a.wifi_auth, &a.wifi_cipher),
            );
        }

        c_list.push(row);
    }

    let (arr_ptr, arr_cnt) = alloc_c_array(c_list);

    out_overview.abi_version = JC_CURRENT_ABI_VERSION;
    out_overview.adapter_count = arr_cnt;
    out_overview.adapters = arr_ptr;
    out_overview.primary_index = primary_idx;
    out_overview.has_default_route =
        u32::from(primary_idx >= 0 && !adapters[primary_idx as usize].gateway_ipv4.is_empty());
    out_overview.timestamp_ms = now_epoch_ms();
    copy_cstr(&mut out_overview.hostname, &host);

    if primary_idx >= 0 {
        let p = &adapters[primary_idx as usize];
        copy_cstr(&mut out_overview.primary_gateway, &p.gateway_ipv4);
        copy_cstr(&mut out_overview.primary_dns, &p.dns_servers.join(", "));
    }

    JC_OK
}

/// Free heap array owned by `jc_network_overview_t`.
///
/// # Safety
/// Must be called with a valid pointer previously filled by [`get_network_overview`].
pub unsafe fn free_network_overview(overview: *mut jc_network_overview_t) {
    if overview.is_null() || !overview.is_aligned() {
        return;
    }
    let ov = unsafe { &mut *overview };
    unsafe { free_c_array(ov.adapters, ov.adapter_count) };
    ov.adapters = ptr::null_mut();
    ov.adapter_count = 0;
}

/// Run ICMP ping series measuring Min/Avg/Max RTT, jitter, packet loss %, and DNS lookup latency.
///
/// # Safety
/// Pointers in `options` must follow C ABI validity rules.
pub unsafe fn ping_host(
    options: &jc_ping_options_t,
    out_result: &mut jc_ping_result_t,
) -> JcStatus {
    let host = unsafe { cstr_to_str(options.host.as_ptr()) }
        .unwrap_or("")
        .trim();
    if host.is_empty() {
        copy_cstr(&mut out_result.error_message, "Host/IP cannot be empty");
        return JC_ERROR_INVALID_ARGUMENT;
    }
    copy_cstr(&mut out_result.host, host);

    let (target_ip, dns_ms) = match resolve_ipv4(host) {
        Ok(v) => v,
        Err(msg) => {
            copy_cstr(&mut out_result.error_message, &msg);
            return JC_ERROR_IO_ERROR;
        }
    };
    copy_cstr(&mut out_result.resolved_ip, &target_ip.to_string());
    out_result.dns_resolve_ms = dns_ms;

    let count = options.count.clamp(1, 20);
    let timeout_ms = if options.timeout_ms == 0 {
        1500
    } else {
        options.timeout_ms.clamp(100, 10_000)
    };
    let cancel = CancelTokenRef(options.cancel_token);

    let mut samples = Vec::with_capacity(count as usize);
    let mut sent = 0u32;
    let mut received = 0u32;
    let mut last_ttl = 0u32;

    for i in 0..count {
        if cancel.is_cancelled() {
            out_result.was_cancelled = 1;
            break;
        }
        sent += 1;
        let rep = plat::icmp_echo(target_ip, None, timeout_ms);
        if rep.is_echo_reply {
            received += 1;
            samples.push(rep.rtt_ms);
            last_ttl = rep.ttl;
        }
        if i + 1 < count && !cancel.is_cancelled() {
            thread::sleep(Duration::from_millis(120));
        }
    }

    out_result.probes_sent = sent;
    out_result.probes_received = received;
    out_result.last_ttl = last_ttl;
    out_result.packet_loss_percent = if sent == 0 {
        0.0
    } else {
        ((sent - received) as f64 / sent as f64) * 100.0
    };
    let (min_r, avg_r, max_r, jitter) = compute_rtt_stats(&samples);
    out_result.min_rtt_ms = min_r;
    out_result.avg_rtt_ms = avg_r;
    out_result.max_rtt_ms = max_r;
    out_result.jitter_ms = jitter;

    if out_result.was_cancelled != 0 {
        JC_ERROR_CANCELLED
    } else {
        JC_OK
    }
}

/// Run hop-by-hop unprivileged traceroute (`TTL 1..max_hops`).
///
/// # Safety
/// Caller must free `out_result` internals via [`free_traceroute_result`].
pub unsafe fn trace_route(
    options: &jc_traceroute_options_t,
    out_result: &mut jc_traceroute_result_t,
) -> JcStatus {
    let host = unsafe { cstr_to_str(options.host.as_ptr()) }
        .unwrap_or("")
        .trim();
    if host.is_empty() {
        copy_cstr(&mut out_result.error_message, "Host/IP cannot be empty");
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let (target_ip, _) = match resolve_ipv4(host) {
        Ok(v) => v,
        Err(msg) => {
            copy_cstr(&mut out_result.error_message, &msg);
            return JC_ERROR_IO_ERROR;
        }
    };
    copy_cstr(&mut out_result.resolved_ip, &target_ip.to_string());

    let max_hops = options.max_hops.clamp(1, 30);
    let timeout_ms = if options.timeout_ms == 0 {
        1200
    } else {
        options.timeout_ms.clamp(150, 5_000)
    };
    let cancel = CancelTokenRef(options.cancel_token);
    let mut hops = Vec::with_capacity(max_hops as usize);
    let mut reached = false;

    for ttl in 1..=max_hops {
        if cancel.is_cancelled() {
            out_result.was_cancelled = 1;
            break;
        }
        let rep = plat::icmp_echo(target_ip, Some(ttl as u8), timeout_ms);
        let mut hop: jc_traceroute_hop_t = unsafe { zeroed() };
        hop.hop_number = ttl;
        if !rep.timed_out && !rep.responder_ip.is_empty() {
            hop.timed_out = 0;
            hop.rtt_ms = rep.rtt_ms;
            copy_cstr(&mut hop.ip_address, &rep.responder_ip);
            if let Ok(ip_parsed) = rep.responder_ip.parse::<Ipv4Addr>() {
                let hname = plat::reverse_dns(ip_parsed);
                copy_cstr(&mut hop.hostname, &hname);
            }
            if let Some(cb) = options.progress_cb
                && let Ok(c_ip) = CString::new(rep.responder_ip.as_str())
            {
                unsafe {
                    cb(
                        ttl as u64,
                        rep.rtt_ms as u64,
                        c_ip.as_ptr(),
                        options.user_data,
                    )
                };
            }
            let at_target = rep.responder_ip == target_ip.to_string() && rep.is_echo_reply;
            hops.push(hop);
            if at_target {
                reached = true;
                break;
            }
        } else {
            hop.timed_out = 1;
            copy_cstr(&mut hop.ip_address, "*");
            if let Some(cb) = options.progress_cb
                && let Ok(c_ip) = CString::new("*")
            {
                unsafe { cb(ttl as u64, 0, c_ip.as_ptr(), options.user_data) };
            }
            hops.push(hop);
        }
    }

    let (arr_ptr, arr_cnt) = alloc_c_array(hops);
    out_result.abi_version = JC_CURRENT_ABI_VERSION;
    out_result.hops = arr_ptr;
    out_result.hop_count = arr_cnt;
    out_result.reached_target = u32::from(reached);

    if out_result.was_cancelled != 0 {
        JC_ERROR_CANCELLED
    } else {
        JC_OK
    }
}

/// Free heap array owned by `jc_traceroute_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously filled by [`trace_route`].
pub unsafe fn free_traceroute_result(res: *mut jc_traceroute_result_t) {
    if res.is_null() || !res.is_aligned() {
        return;
    }
    let r = unsafe { &mut *res };
    unsafe { free_c_array(r.hops, r.hop_count) };
    r.hops = ptr::null_mut();
    r.hop_count = 0;
}

/// Discover active LAN/Wi-Fi devices on the active `/24` IPv4 subnet via ARP + ping + OUI + rDNS.
///
/// # Safety
/// Caller must free `out_result` internals via [`free_lan_scan_result`].
pub unsafe fn scan_lan_devices(
    options: &jc_lan_scan_options_t,
    out_result: &mut jc_lan_scan_result_t,
) -> JcStatus {
    let start = Instant::now();
    let adapters = plat::enumerate_adapters();
    let mut local_ip_opt: Option<Ipv4Addr> = None;
    let mut gateway_opt: Option<Ipv4Addr> = None;
    let mut local_mac: Option<[u8; 6]> = None;
    let mut prefix_len: u32 = 24;

    let mut local_dns_opt: Option<Ipv4Addr> = None;

    // Prefer default-route adapter cleanly
    if let Some(primary) = adapters
        .iter()
        .find(|a| a.is_default && !a.ipv4_address.is_empty())
        .or_else(|| {
            adapters
                .iter()
                .find(|a| a.is_up && !a.ipv4_address.is_empty() && a.ipv4_address != "127.0.0.1")
        })
    {
        local_ip_opt = primary.ipv4_address.parse::<Ipv4Addr>().ok();
        gateway_opt = primary.gateway_ipv4.parse::<Ipv4Addr>().ok();
        local_dns_opt = primary
            .dns_servers
            .iter()
            .find_map(|s| s.parse::<Ipv4Addr>().ok());
        local_mac = primary.mac_bytes;
        if primary.ipv4_prefix_len > 0 {
            prefix_len = primary.ipv4_prefix_len;
        }
    }

    let custom_cidr = unsafe { cstr_to_str(options.subnet_cidr.as_ptr()) }
        .unwrap_or("")
        .trim();
    if !custom_cidr.is_empty() {
        if let Some((ip_part, mask_part)) = custom_cidr.split_once('/') {
            if let Ok(parsed) = ip_part.trim().parse::<Ipv4Addr>() {
                local_ip_opt = Some(parsed);
            }
            if let Ok(p) = mask_part.trim().parse::<u32>() {
                prefix_len = p;
            }
        } else if let Ok(parsed) = custom_cidr.parse::<Ipv4Addr>() {
            local_ip_opt = Some(parsed);
        }
    }

    let Some(local_ip) = local_ip_opt else {
        return JC_ERROR_IO_ERROR;
    };

    let (cidr, targets) = build_capped_subnet_targets(local_ip, prefix_len, gateway_opt);
    let arp_cache = plat::read_arp_table();
    let include_ping = options.include_ping_rtt != 0;
    let timeout_ms = if options.timeout_ms == 0 {
        250
    } else {
        options.timeout_ms.clamp(80, 1000)
    };
    let cancel = CancelTokenRef(options.cancel_token);

    struct LanProgressSink {
        cb: jc_abi::jc_disk_progress_callback_t,
        user_data: *mut c_void,
        lock: Mutex<()>,
    }
    // SAFETY: `cb` and `user_data` are invoked strictly under `lock` within this synchronous scope.
    unsafe impl Sync for LanProgressSink {}
    impl LanProgressSink {
        fn emit(&self, done: u64, total: u64, label: &Option<CString>) {
            if let Some(cb) = self.cb
                && let Some(c_str) = label
                && let Ok(_g) = self.lock.lock()
            {
                unsafe { cb(done, total, c_str.as_ptr(), self.user_data) };
            }
        }
    }

    let prog_sink = LanProgressSink {
        cb: options.progress_cb,
        user_data: options.user_data,
        lock: Mutex::new(()),
    };
    let next_idx = AtomicUsize::new(0);
    let probed_cnt = AtomicU32::new(0);
    type DiscoveredHost = (Ipv4Addr, Option<[u8; 6]>, f64, bool);
    let discovered: Mutex<Vec<DiscoveredHost>> = Mutex::new(Vec::new());
    let total = targets.len();
    // Use high I/O concurrency across `/24` so Win32 SendARP (~4.2s timeout per dead host) completes in ~4.3s total.
    let worker_cnt = total.clamp(1, 254);
    let c_cidr = CString::new(cidr.as_str()).ok();

    prog_sink.emit(0, total as u64, &c_cidr);

    thread::scope(|s| {
        for _ in 0..worker_cnt {
            s.spawn(|| {
                loop {
                    if cancel.is_cancelled() {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= total {
                        break;
                    }
                    let ip = targets[idx];

                    if ip == local_ip {
                        if let Ok(mut g) = discovered.lock() {
                            g.push((ip, local_mac, 0.0, true));
                        }
                    } else {
                        let mac = plat::probe_arp(ip).or_else(|| arp_cache.get(&ip).copied());
                        let mut rtt = 0.0;
                        let mut reachable = false;
                        if mac.is_some() {
                            if include_ping && !cancel.is_cancelled() {
                                let ping_rep = plat::icmp_echo(ip, None, timeout_ms);
                                if ping_rep.is_echo_reply {
                                    reachable = true;
                                    rtt = ping_rep.rtt_ms;
                                }
                            } else {
                                reachable = true;
                            }
                        } else if !cfg!(windows) && include_ping && !cancel.is_cancelled() {
                            // On Linux/POSIX `probe_arp` passively reads /proc/net/arp; try quick ICMP fallback
                            let ping_rep = plat::icmp_echo(ip, None, timeout_ms.min(180));
                            if ping_rep.is_echo_reply {
                                reachable = true;
                                rtt = ping_rep.rtt_ms;
                            }
                        }

                        if mac.is_some() || reachable {
                            if let Ok(mut g) = discovered.lock() {
                                g.push((ip, mac, rtt, reachable || mac.is_some()));
                            }
                        }
                    }

                    let done_now = probed_cnt.fetch_add(1, Ordering::Relaxed) + 1;
                    if done_now == 1 || done_now % 24 == 0 || done_now as usize == total {
                        prog_sink.emit(done_now as u64, total as u64, &c_cidr);
                    }
                }
            });
        }
    });

    prog_sink.emit(
        probed_cnt.load(Ordering::Relaxed) as u64,
        total as u64,
        &c_cidr,
    );

    let mut raw_list = discovered.into_inner().unwrap_or_default();
    raw_list.sort_by_key(|(ip, _, _, _)| u32::from(*ip));

    // Resolve local hostnames in parallel with strict UDP timeouts (~220ms max total)
    let local_hostname = plat::get_local_hostname();
    let resolved_names: Vec<String> = if cancel.is_cancelled() || raw_list.is_empty() {
        vec![String::new(); raw_list.len()]
    } else {
        thread::scope(|s| {
            let handles: Vec<_> = raw_list
                .iter()
                .map(|(ip, _, _, _)| {
                    let ip_val = *ip;
                    let lh = &local_hostname;
                    s.spawn(move || {
                        if ip_val == local_ip && !lh.is_empty() {
                            lh.clone()
                        } else {
                            resolve_lan_hostname_fast(ip_val, gateway_opt, local_dns_opt)
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        })
    };

    let mut c_devices = Vec::with_capacity(raw_list.len());
    for ((ip, mac_opt, rtt, reachable), hname) in raw_list.into_iter().zip(resolved_names) {
        let mut dev: jc_lan_device_t = unsafe { zeroed() };
        let is_gw = gateway_opt == Some(ip);
        let is_self = ip == local_ip;
        dev.is_gateway = u32::from(is_gw);
        dev.is_local_host = u32::from(is_self);
        dev.is_reachable = u32::from(reachable);
        dev.rtt_ms = rtt;
        copy_cstr(&mut dev.ip_address, &ip.to_string());

        if let Some(m) = mac_opt {
            copy_cstr(&mut dev.mac_address, &format_mac(&m));
            copy_cstr(&mut dev.vendor, lookup_oui_vendor(&m));
        } else {
            copy_cstr(&mut dev.mac_address, "--");
            copy_cstr(&mut dev.vendor, "Unknown");
        }

        copy_cstr(&mut dev.hostname, &hname);

        let role = if is_self {
            "This PC"
        } else if is_gw {
            "Router / Gateway"
        } else {
            "Connected Device"
        };
        copy_cstr(&mut dev.device_role, role);
        c_devices.push(dev);
    }

    let (arr_ptr, arr_cnt) = alloc_c_array(c_devices);
    out_result.abi_version = JC_CURRENT_ABI_VERSION;
    out_result.devices = arr_ptr;
    out_result.device_count = arr_cnt;
    out_result.hosts_probed = probed_cnt.load(Ordering::Relaxed);
    out_result.was_cancelled = u32::from(cancel.is_cancelled());
    out_result.duration_ms = start.elapsed().as_millis() as u64;
    copy_cstr(&mut out_result.subnet_cidr, &cidr);
    copy_cstr(
        &mut out_result.gateway_ip,
        &gateway_opt.map(|g| g.to_string()).unwrap_or_default(),
    );
    copy_cstr(&mut out_result.local_ip, &local_ip.to_string());

    if out_result.was_cancelled != 0 {
        JC_ERROR_CANCELLED
    } else {
        JC_OK
    }
}

/// Free heap array owned by `jc_lan_scan_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously filled by [`scan_lan_devices`].
pub unsafe fn free_lan_scan_result(res: *mut jc_lan_scan_result_t) {
    if res.is_null() || !res.is_aligned() {
        return;
    }
    let r = unsafe { &mut *res };
    unsafe { free_c_array(r.devices, r.device_count) };
    r.devices = ptr::null_mut();
    r.device_count = 0;
}

/// Probe common service ports on a strictly validated local LAN/loopback IPv4 target.
///
/// # Safety
/// Caller must free `out_result` internals via [`free_port_probe_result`].
pub unsafe fn probe_lan_ports(
    options: &jc_port_probe_options_t,
    out_result: &mut jc_port_probe_result_t,
) -> JcStatus {
    let start = Instant::now();
    let target_str = unsafe { cstr_to_str(options.target_ip.as_ptr()) }
        .unwrap_or("")
        .trim();
    let Ok(target_ip) = target_str.parse::<Ipv4Addr>() else {
        return JC_ERROR_INVALID_ARGUMENT;
    };
    if !is_authorized_local_probe_ip(target_ip) {
        return JC_ERROR_INVALID_ARGUMENT;
    }

    let ports: Vec<u16> = if options.custom_port_count > 0 && !options.custom_ports.is_null() {
        let cnt = (options.custom_port_count as usize).min(256);
        let slice = unsafe { core::slice::from_raw_parts(options.custom_ports, cnt) };
        let mut seen = HashSet::with_capacity(cnt);
        slice
            .iter()
            .copied()
            .filter(|&p| p > 0 && seen.insert(p))
            .collect()
    } else {
        DEFAULT_AUDIT_PORTS.to_vec()
    };

    let timeout = Duration::from_millis(if options.timeout_ms == 0 {
        350
    } else {
        options.timeout_ms.clamp(80, 2000) as u64
    });
    let cancel = CancelTokenRef(options.cancel_token);
    let idx_atom = AtomicUsize::new(0);
    let results: Mutex<Vec<jc_port_probe_entry_t>> = Mutex::new(Vec::new());
    let total = ports.len();
    let worker_cnt = total.clamp(1, 12);

    thread::scope(|s| {
        for _ in 0..worker_cnt {
            s.spawn(|| {
                loop {
                    if cancel.is_cancelled() {
                        break;
                    }
                    let i = idx_atom.fetch_add(1, Ordering::Relaxed);
                    if i >= total {
                        break;
                    }
                    let port = ports[i];
                    let sa = SocketAddr::from((target_ip, port));
                    if let Ok(mut stream) = TcpStream::connect_timeout(&sa, timeout) {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                        let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));

                        // Read non-intrusive service greeting or HTTP Server header on open web ports
                        let mut banner = String::new();
                        if matches!(port, 80 | 8080 | 5000) {
                            let _ = stream.write_all(b"HEAD / HTTP/1.0\r\nHost: local\r\n\r\n");
                        }
                        if matches!(port, 21 | 22 | 80 | 8080 | 5000) {
                            let mut buf = [0u8; 256];
                            if let Ok(n) = stream.read(&mut buf)
                                && n > 0
                            {
                                let text = String::from_utf8_lossy(&buf[..n]);
                                if let Some(srv) = text
                                    .lines()
                                    .find(|l| l.to_ascii_lowercase().starts_with("server:"))
                                {
                                    banner = srv.trim().to_string();
                                } else if let Some(first) = text.lines().next() {
                                    banner = first.trim().to_string();
                                }
                            }
                        }

                        let (svc, risk, note) = describe_port_service(port);
                        let mut ent: jc_port_probe_entry_t = unsafe { zeroed() };
                        ent.port = port as u32;
                        ent.state = JC_PORT_OPEN;
                        ent.risk_level = risk;
                        copy_cstr(&mut ent.service_name, svc);
                        copy_cstr(&mut ent.banner, &banner);
                        copy_cstr(&mut ent.risk_note, note);
                        if let Ok(mut g) = results.lock() {
                            g.push(ent);
                        }
                    }
                }
            });
        }
    });

    let mut entries = results.into_inner().unwrap_or_default();
    entries.sort_by_key(|e| e.port);
    let open_count = entries.len() as u32;

    let (arr_ptr, arr_cnt) = alloc_c_array(entries);
    out_result.abi_version = JC_CURRENT_ABI_VERSION;
    out_result.entries = arr_ptr;
    out_result.entry_count = arr_cnt;
    out_result.open_count = open_count;
    out_result.was_cancelled = u32::from(cancel.is_cancelled());
    out_result.duration_ms = start.elapsed().as_millis() as u64;
    copy_cstr(&mut out_result.target_ip, &target_ip.to_string());

    if out_result.was_cancelled != 0 {
        JC_ERROR_CANCELLED
    } else {
        JC_OK
    }
}

/// Free heap array owned by `jc_port_probe_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously filled by [`probe_lan_ports`].
pub unsafe fn free_port_probe_result(res: *mut jc_port_probe_result_t) {
    if res.is_null() || !res.is_aligned() {
        return;
    }
    let r = unsafe { &mut *res };
    unsafe { free_c_array(r.entries, r.entry_count) };
    r.entries = ptr::null_mut();
    r.entry_count = 0;
}

/// Enumerate active TCP & UDP sockets mapped to owning processes (`netstat` parity).
///
/// # Safety
/// Caller must free `out_result` internals via [`free_net_connections_result`].
pub unsafe fn list_network_connections(out_result: &mut jc_net_connections_result_t) -> JcStatus {
    let mut raw = plat::list_active_sockets();
    raw.sort_by(|a, b| {
        b.is_listening
            .cmp(&a.is_listening)
            .then_with(|| a.local_port.cmp(&b.local_port))
    });

    let mut tcp_est: u32 = 0;
    let mut tcp_lis: u32 = 0;
    let mut udp_ep: u32 = 0;
    let mut c_rows = Vec::with_capacity(raw.len());

    for s in raw {
        if s.protocol == "TCP" {
            if s.is_listening {
                tcp_lis = tcp_lis.saturating_add(1);
            } else if s.state == "ESTABLISHED" {
                tcp_est = tcp_est.saturating_add(1);
            }
        } else if s.protocol == "UDP" {
            udp_ep = udp_ep.saturating_add(1);
        }
        let mut c: jc_net_connection_t = unsafe { zeroed() };
        c.pid = s.pid;
        c.local_port = s.local_port;
        c.remote_port = s.remote_port;
        c.is_listening = u32::from(s.is_listening);
        copy_cstr(&mut c.protocol, &s.protocol);
        copy_cstr(&mut c.local_addr, &s.local_addr);
        copy_cstr(&mut c.remote_addr, &s.remote_addr);
        copy_cstr(&mut c.state, &s.state);
        copy_cstr(&mut c.process_name, &s.process_name);
        c_rows.push(c);
    }

    let (arr_ptr, arr_cnt) = alloc_c_array(c_rows);
    out_result.abi_version = JC_CURRENT_ABI_VERSION;
    out_result.connections = arr_ptr;
    out_result.connection_count = arr_cnt;
    out_result.tcp_established_count = tcp_est;
    out_result.tcp_listening_count = tcp_lis;
    out_result.udp_endpoint_count = udp_ep;
    JC_OK
}

/// Free heap array owned by `jc_net_connections_result_t`.
///
/// # Safety
/// Must be called with a valid pointer previously filled by [`list_network_connections`].
pub unsafe fn free_net_connections_result(res: *mut jc_net_connections_result_t) {
    if res.is_null() || !res.is_aligned() {
        return;
    }
    let r = unsafe { &mut *res };
    unsafe { free_c_array(r.connections, r.connection_count) };
    r.connections = ptr::null_mut();
    r.connection_count = 0;
}

/// Common LAN service audit ports probed when caller provides no custom list.
pub const DEFAULT_AUDIT_PORTS: &[u16] = &[
    21, 22, 23, 53, 80, 135, 139, 443, 445, 554, 1883, 3306, 3389, 5000, 5353, 5900, 8080, 8443,
    9100,
];

/// Enforce `SECURITY.md` local-only probing rule: permit RFC1918 private, loopback, or
/// link-local IPv4 addresses only so JunksCleaner can never scan arbitrary public hosts.
pub fn is_authorized_local_probe_ip(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback() || ip.is_link_local()
}

/// Format 6 MAC bytes as uppercase colon-delimited hex (`AA:BB:CC:DD:EE:FF`).
pub fn format_mac(bytes: &[u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    )
}

/// Look up common hardware/router/device vendor names from a 3-byte IEEE OUI prefix.
pub fn lookup_oui_vendor(mac: &[u8; 6]) -> &'static str {
    // Check locally administered bit (random MACs on modern iOS/Android/Windows privacy mode)
    if (mac[0] & 0x02) != 0 && (mac[0] & 0x01) == 0 {
        return "Randomized / Private MAC";
    }
    match [mac[0], mac[1], mac[2]] {
        // Hypervisors / Virtual NICs
        [0x00, 0x05, 0x69] | [0x00, 0x0C, 0x29] | [0x00, 0x1C, 0x14] | [0x00, 0x50, 0x56] => {
            "VMware"
        }
        [0x00, 0x15, 0x5D] => "Microsoft Hyper-V",
        [0x08, 0x00, 0x27] => "Oracle VirtualBox",
        [0x52, 0x54, 0x00] => "QEMU / KVM",
        // SBC / IoT
        [0xB8, 0x27, 0xEB]
        | [0xDC, 0xA6, 0x32]
        | [0xE4, 0x5F, 0x01]
        | [0x2C, 0xCF, 0x67]
        | [0xD8, 0x3A, 0xDD] => "Raspberry Pi",
        [0x24, 0x0A, 0xC4]
        | [0x30, 0xAE, 0xA4]
        | [0x7C, 0x9E, 0xBD]
        | [0x84, 0xCC, 0xA8]
        | [0xA4, 0xCF, 0x12]
        | [0xCC, 0x50, 0xE3]
        | [0xEC, 0xFA, 0xBC] => "Espressif IoT",
        // Routers / Networking
        [0x18, 0xE8, 0x29]
        | [0x24, 0x5A, 0x4C]
        | [0x44, 0xD9, 0xE7]
        | [0x68, 0xD7, 0x9A]
        | [0x74, 0x83, 0xC2]
        | [0x80, 0x2A, 0xA8]
        | [0xB4, 0xFB, 0xE4]
        | [0xF0, 0x9F, 0xC2] => "Ubiquiti",
        [0x08, 0x55, 0x31]
        | [0x48, 0xA9, 0x8A]
        | [0x4C, 0x5E, 0x0C]
        | [0x64, 0xD1, 0x54]
        | [0x74, 0x4D, 0x28]
        | [0xB8, 0x69, 0xF4]
        | [0xCC, 0x2D, 0xE0] => "MikroTik",
        [0x14, 0xCC, 0x20]
        | [0x18, 0xA6, 0xF7]
        | [0x30, 0xB5, 0xC2]
        | [0x50, 0xC7, 0xBF]
        | [0x60, 0x32, 0xB1]
        | [0x74, 0xDA, 0x88]
        | [0x98, 0xDA, 0xC4]
        | [0xB0, 0x4E, 0x26]
        | [0xC0, 0x25, 0xE9]
        | [0xD8, 0x0D, 0x17]
        | [0xE8, 0x94, 0xF6]
        | [0xF4, 0xF2, 0x6D] => "TP-Link",
        [0x04, 0x92, 0x26]
        | [0x04, 0xD4, 0xC4]
        | [0x1C, 0x87, 0x2C]
        | [0x2C, 0x56, 0xDC]
        | [0x38, 0xD5, 0x47]
        | [0x40, 0xB0, 0x76]
        | [0x50, 0x46, 0x5D]
        | [0x60, 0x45, 0xCB]
        | [0x70, 0x8B, 0xCD]
        | [0xAC, 0x22, 0x0B]
        | [0xB0, 0x6E, 0xBF]
        | [0xD8, 0x50, 0xE6] => "ASUS",
        [0x00, 0x1E, 0x2A]
        | [0x10, 0xDA, 0x43]
        | [0x20, 0x4E, 0x7F]
        | [0x28, 0xC6, 0x8E]
        | [0x44, 0x94, 0xFC]
        | [0x6C, 0xB0, 0xCE]
        | [0x84, 0x1B, 0x5E]
        | [0xA0, 0x63, 0x91]
        | [0xC0, 0x3F, 0x0E]
        | [0xE0, 0x46, 0x9A] => "Netgear",
        [0x00, 0x00, 0x0C] | [0x00, 0x1B, 0xD5] | [0x00, 0x23, 0xEB] | [0x64, 0x00, 0xF1] => {
            "Cisco"
        }
        // NIC / PC / Mobile
        [0x00, 0x1B, 0x21]
        | [0x18, 0x3D, 0xA2]
        | [0x34, 0x13, 0xE8]
        | [0x3C, 0x97, 0x0E]
        | [0x48, 0x51, 0xB7]
        | [0x5C, 0x87, 0x9C]
        | [0x68, 0x05, 0xCA]
        | [0x8C, 0x8D, 0x28]
        | [0x94, 0x65, 0x9C]
        | [0xA4, 0xC4, 0x94]
        | [0xB4, 0xB6, 0x76]
        | [0xD0, 0xAB, 0xD5]
        | [0xDC, 0x71, 0x96]
        | [0xE4, 0xB3, 0x18]
        | [0xF8, 0x63, 0x3F] => "Intel",
        [0x00, 0xE0, 0x4C]
        | [0x10, 0x7B, 0x44]
        | [0x1C, 0x1B, 0x0D]
        | [0x4C, 0xED, 0xFB]
        | [0x54, 0x04, 0xA6]
        | [0x70, 0x85, 0xC2]
        | [0x80, 0xFA, 0x5B]
        | [0x98, 0xFA, 0x9B]
        | [0xD4, 0x5D, 0x64] => "Realtek",
        [0x00, 0x03, 0x93]
        | [0x00, 0x1C, 0xB3]
        | [0x28, 0xCF, 0xDA]
        | [0x3C, 0x15, 0xC2]
        | [0x40, 0xA6, 0xD9]
        | [0x60, 0xF8, 0x1D]
        | [0x78, 0x31, 0xC1]
        | [0x98, 0x01, 0xA7]
        | [0xA4, 0x83, 0xE7]
        | [0xBC, 0x52, 0xB7]
        | [0xD0, 0x81, 0x7A]
        | [0xF0, 0x18, 0x98] => "Apple",
        [0x00, 0x16, 0x32]
        | [0x18, 0x21, 0x95]
        | [0x34, 0x23, 0xBA]
        | [0x50, 0x01, 0xBB]
        | [0x78, 0x47, 0x1D]
        | [0x8C, 0x77, 0x12]
        | [0xB4, 0x3A, 0x28]
        | [0xD0, 0x66, 0x7B] => "Samsung",
        [0x00, 0x9E, 0xC8]
        | [0x28, 0x6C, 0x07]
        | [0x34, 0xCE, 0x00]
        | [0x64, 0xCC, 0x2E]
        | [0x78, 0x11, 0xDC]
        | [0x98, 0xFA, 0xE3]
        | [0xF8, 0xA4, 0x5F] => "Xiaomi",
        [0x3C, 0x5A, 0xB4] | [0x54, 0x60, 0x09] | [0x94, 0xEB, 0x2C] | [0xF4, 0xF5, 0xD8] => {
            "Google"
        }
        [0x00, 0x14, 0x22] | [0x18, 0x03, 0x73] | [0x54, 0x9F, 0x35] | [0xF8, 0xB1, 0x56] => "Dell",
        [0x00, 0x1A, 0x4B] | [0x3C, 0x52, 0x82] | [0x94, 0x57, 0xA5] | [0xD4, 0x85, 0x64] => "HP",
        [0x00, 0x21, 0xCC] | [0x28, 0xD2, 0x44] | [0x54, 0xEE, 0x75] | [0xC8, 0x5B, 0x76] => {
            "Lenovo"
        }
        _ => "Unknown Vendor",
    }
}

/// Convert Wi-Fi frequency (MHz) or channel into `(channel, freq_mhz, band_label)`.
pub fn normalize_wifi_channel(freq_khz_or_mhz: u32, channel_hint: u32) -> (u32, u32, &'static str) {
    let freq_mhz = if freq_khz_or_mhz > 100_000 {
        freq_khz_or_mhz / 1000
    } else {
        freq_khz_or_mhz
    };

    if freq_mhz > 0 {
        if (2400..=2500).contains(&freq_mhz) {
            let ch = if channel_hint > 0 {
                channel_hint
            } else if freq_mhz == 2484 {
                14
            } else {
                (freq_mhz.saturating_sub(2407)) / 5
            };
            return (ch, freq_mhz, "2.4 GHz");
        }
        if (5000..=5925).contains(&freq_mhz) {
            let ch = if channel_hint > 0 {
                channel_hint
            } else {
                (freq_mhz.saturating_sub(5000)) / 5
            };
            return (ch, freq_mhz, "5 GHz");
        }
        if (5926..=7200).contains(&freq_mhz) {
            let ch = if channel_hint > 0 {
                channel_hint
            } else {
                (freq_mhz.saturating_sub(5950)) / 5
            };
            return (ch, freq_mhz, "6 GHz");
        }
    }

    if (1..=14).contains(&channel_hint) {
        let mhz = if channel_hint == 14 {
            2484
        } else {
            2407 + channel_hint * 5
        };
        (channel_hint, mhz, "2.4 GHz")
    } else if (32..=177).contains(&channel_hint) {
        (channel_hint, 5000 + channel_hint * 5, "5 GHz")
    } else {
        (channel_hint, freq_mhz, "Unknown")
    }
}

/// Evaluate Wi-Fi authentication/cipher posture for diagnostic security note.
pub fn assess_wifi_security(auth: &str, cipher: &str) -> &'static str {
    let a = auth.to_ascii_lowercase();
    let c = cipher.to_ascii_lowercase();
    if a.contains("open") || c.contains("none") {
        "Open Wi-Fi (Unencrypted — avoid sensitive logins)"
    } else if a.contains("wep") || c.contains("wep") || c.contains("tkip") {
        "Legacy Weak Security (WEP/TKIP — upgrade router to WPA2/WPA3)"
    } else if a.contains("wpa3") || a.contains("sae") {
        "Strong (WPA3-SAE / Modern Encryption)"
    } else if a.contains("wpa2") && c.contains("aes") {
        "Good (WPA2-AES CCMP)"
    } else if a.contains("wpa") {
        "Moderate (WPA/Mixed)"
    } else {
        "Standard Protected Link"
    }
}

/// Service metadata and local security posture notes for audited common TCP ports.
pub fn describe_port_service(port: u16) -> (&'static str, u32, &'static str) {
    match port {
        21 => (
            "FTP",
            JC_NET_RISK_HIGH,
            "Cleartext FTP open — prefer SFTP/SSH (port 22)",
        ),
        22 => ("SSH", JC_NET_RISK_LOW, "Secure Shell remote administration"),
        23 => (
            "Telnet",
            JC_NET_RISK_HIGH,
            "Insecure cleartext Telnet exposed on LAN",
        ),
        53 => (
            "DNS",
            JC_NET_RISK_INFO,
            "Local DNS resolver/router forwarder",
        ),
        80 => (
            "HTTP",
            JC_NET_RISK_LOW,
            "Unencrypted web/router admin portal",
        ),
        135 => ("MS-RPC", JC_NET_RISK_MEDIUM, "Windows RPC Endpoint Mapper"),
        139 => (
            "NetBIOS-SSN",
            JC_NET_RISK_MEDIUM,
            "Legacy NetBIOS file sharing session",
        ),
        443 => ("HTTPS", JC_NET_RISK_INFO, "TLS encrypted web interface"),
        445 => (
            "SMB",
            JC_NET_RISK_MEDIUM,
            "Windows/NAS file share (keep restricted to trusted LAN)",
        ),
        554 => (
            "RTSP",
            JC_NET_RISK_LOW,
            "Network camera / media streaming endpoint",
        ),
        1883 => ("MQTT", JC_NET_RISK_LOW, "Unencrypted IoT telemetry broker"),
        3306 => (
            "MySQL",
            JC_NET_RISK_MEDIUM,
            "Database port reachable over LAN",
        ),
        3389 => (
            "RDP",
            JC_NET_RISK_MEDIUM,
            "Remote Desktop exposed on LAN — verify strong credentials",
        ),
        5000 => ("UPnP / Web", JC_NET_RISK_LOW, "NAS / UPnP HTTP management"),
        5353 => ("mDNS", JC_NET_RISK_INFO, "Multicast DNS service discovery"),
        5900 => (
            "VNC",
            JC_NET_RISK_HIGH,
            "Remote desktop VNC exposed — ensure encrypted tunnel",
        ),
        8080 => (
            "HTTP-Alt",
            JC_NET_RISK_LOW,
            "Alternate web proxy / router UI",
        ),
        8443 => ("HTTPS-Alt", JC_NET_RISK_INFO, "Alternate TLS admin web UI"),
        9100 => ("JetDirect", JC_NET_RISK_INFO, "Raw network printer port"),
        _ => ("Custom TCP", JC_NET_RISK_INFO, "Open TCP listener"),
    }
}

/// Compute `(min_ms, avg_ms, max_ms, jitter_ms)` from valid RTT samples in milliseconds.
pub fn compute_rtt_stats(samples: &[f64]) -> (f64, f64, f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mut min_v = samples[0];
    let mut max_v = samples[0];
    let mut sum = 0.0;
    for &s in samples {
        if s < min_v {
            min_v = s;
        }
        if s > max_v {
            max_v = s;
        }
        sum += s;
    }
    let avg = sum / samples.len() as f64;
    let jitter = if samples.len() <= 1 {
        0.0
    } else {
        let mut diff_sum = 0.0;
        for w in samples.windows(2) {
            diff_sum += (w[1] - w[0]).abs();
        }
        diff_sum / (samples.len() - 1) as f64
    };
    (min_v, avg, max_v, jitter)
}

/// Compute capped `/24` host IPs to scan around a local IPv4 address & subnet mask/prefix.
pub fn build_capped_subnet_targets(
    local_ip: Ipv4Addr,
    prefix_len: u32,
    gateway_ip: Option<Ipv4Addr>,
) -> (String, Vec<Ipv4Addr>) {
    let effective_prefix = prefix_len.clamp(24, 30);
    let mask = if effective_prefix == 0 {
        0u32
    } else {
        !0u32 << (32 - effective_prefix)
    };
    let ip_u32 = u32::from(local_ip);
    let net_u32 = ip_u32 & mask;
    let bcast_u32 = net_u32 | !mask;
    let cidr = format!("{}/{effective_prefix}", Ipv4Addr::from(net_u32));

    let mut targets = Vec::with_capacity(254);
    for addr_u32 in (net_u32 + 1)..bcast_u32 {
        let cand = Ipv4Addr::from(addr_u32);
        if targets.len() >= 254 {
            break;
        }
        targets.push(cand);
    }
    if let Some(gw) = gateway_ip
        && !targets.contains(&gw)
    {
        targets.insert(0, gw);
    }
    (cidr, targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oui_channel_security_and_local_ip_guard() {
        assert!(is_authorized_local_probe_ip(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(is_authorized_local_probe_ip(Ipv4Addr::new(10, 0, 0, 5)));
        assert!(is_authorized_local_probe_ip(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_authorized_local_probe_ip(Ipv4Addr::new(1, 1, 1, 1)));
        assert!(!is_authorized_local_probe_ip(Ipv4Addr::new(8, 8, 8, 8)));

        assert_eq!(
            lookup_oui_vendor(&[0xB8, 0x27, 0xEB, 1, 2, 3]),
            "Raspberry Pi"
        );
        assert_eq!(
            lookup_oui_vendor(&[0x02, 0x11, 0x22, 3, 4, 5]),
            "Randomized / Private MAC"
        );
        assert_eq!(
            format_mac(&[0xAA, 0x0B, 0xCC, 1, 2, 3]),
            "AA:0B:CC:01:02:03"
        );

        assert_eq!(normalize_wifi_channel(5180, 0), (36, 5180, "5 GHz"));
        assert_eq!(normalize_wifi_channel(2437, 0), (6, 2437, "2.4 GHz"));
        assert!(assess_wifi_security("WPA3-SAE", "GCMP-256").contains("Strong"));
        assert!(assess_wifi_security("Open", "None").contains("Open Wi-Fi"));

        let (mn, av, mx, jit) = compute_rtt_stats(&[10.0, 20.0, 14.0]);
        assert!((mn - 10.0).abs() < 1e-6);
        assert!((mx - 20.0).abs() < 1e-6);
        assert!((av - 14.666666).abs() < 1e-3);
        assert!((jit - 8.0).abs() < 1e-6);

        let (cidr, hosts) = build_capped_subnet_targets(
            Ipv4Addr::new(10, 20, 30, 45),
            16,
            Some(Ipv4Addr::new(10, 20, 0, 1)),
        );
        assert_eq!(cidr, "10.20.30.0/24");
        assert!(hosts.len() <= 255);
        assert_eq!(hosts[0], Ipv4Addr::new(10, 20, 0, 1));

        // Verify DNS PTR packet builder & response decoder
        let ptr_pkt = build_dns_ptr_query(Ipv4Addr::new(192, 168, 0, 1), 0x1234);
        assert_eq!(u16::from_be_bytes([ptr_pkt[0], ptr_pkt[1]]), 0x1234);
        assert!(ptr_pkt.windows(12).any(|w| w == b"in-addr\x04arpa"));

        // Minimal PTR answer for query above
        let mut ptr_resp = ptr_pkt.clone();
        ptr_resp[2] = 0x81;
        ptr_resp[3] = 0x80;
        ptr_resp[7] = 1; // ANCOUNT = 1
        ptr_resp.extend_from_slice(&[0xC0, 0x0C]); // Name pointer
        ptr_resp.extend_from_slice(&12_u16.to_be_bytes()); // PTR
        ptr_resp.extend_from_slice(&1_u16.to_be_bytes()); // IN
        ptr_resp.extend_from_slice(&60_u32.to_be_bytes()); // TTL
        let target_rdata = b"\x06router\x03lan\x00";
        ptr_resp.extend_from_slice(&(target_rdata.len() as u16).to_be_bytes());
        ptr_resp.extend_from_slice(target_rdata);
        assert_eq!(
            parse_dns_ptr_response(&ptr_resp, 0x1234).as_deref(),
            Some("router.lan")
        );

        // Minimal NetBIOS NBSTAT response parser test
        let mut nb = Vec::with_capacity(96);
        nb.extend_from_slice(&0x4455_u16.to_be_bytes());
        nb.extend_from_slice(&0x8400_u16.to_be_bytes());
        nb.extend_from_slice(&[0u8; 8]);
        nb.push(0x20);
        nb.extend_from_slice(b"CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        nb.push(0x00);
        nb.extend_from_slice(&[0, 0x21, 0, 1, 0, 0, 0, 0, 0, 19]);
        nb.push(1); // NUM_NAMES = 1
        nb.extend_from_slice(b"DESKTOP-TEST   "); // 15 bytes
        nb.push(0x00); // Workstation unique
        nb.extend_from_slice(&0x0400_u16.to_be_bytes());
        assert_eq!(
            parse_netbios_nbstat_response(&nb, 0x4455).as_deref(),
            Some("DESKTOP-TEST")
        );
    }
}
