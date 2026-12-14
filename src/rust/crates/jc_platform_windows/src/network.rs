//! Windows native network adapters: Wi-Fi (`wlanapi`), IP/DNS/Gateway (`iphlpapi`),
//! unprivileged ICMP Ping/Traceroute, ARP discovery, reverse DNS, and TCP/UDP socket tables.

use core::ffi::c_void;
use core::mem::size_of;
use core::net::{Ipv4Addr, Ipv6Addr};
use core::ptr;
use std::collections::HashMap;
use std::sync::OnceLock;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Foundation::{
    ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, HANDLE, WIN32_ERROR,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_INCLUDE_PREFIX, GetAdaptersAddresses, GetExtendedTcpTable,
    GetExtendedUdpTable, GetIpNetTable, IP_ADAPTER_ADDRESSES_LH, IP_OPTION_INFORMATION,
    IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, MIB_IPNETROW_LH, MIB_IPNETTABLE,
    MIB_TCPTABLE_OWNER_PID, MIB_UDPTABLE_OWNER_PID, SendARP, TCP_TABLE_OWNER_PID_ALL,
    UDP_TABLE_OWNER_PID,
};
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_AUTH_ALGORITHM, DOT11_CIPHER_ALGORITHM, DOT11_PHY_TYPE, WLAN_CONNECTION_ATTRIBUTES,
    WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle,
    WlanQueryInterface, wlan_intf_opcode_channel_number, wlan_intf_opcode_current_connection,
};
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, GetNameInfoW, NI_NAMEREQD, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6,
    WSADATA, WSAStartup, gethostname, socklen_t,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

use jc_abi::network_model::{
    JC_NET_ADAPTER_ETHERNET, JC_NET_ADAPTER_LOOPBACK, JC_NET_ADAPTER_OTHER, JC_NET_ADAPTER_VIRTUAL,
    JC_NET_ADAPTER_WIFI, NativeAdapterInfo, NativeIcmpReply, NativeSocketEntry,
};

const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_IEEE80211: u32 = 71;
const IF_TYPE_TUNNEL: u32 = 131;
const IF_OPER_STATUS_UP: i32 = 1;

const IP_SUCCESS_CODE: u32 = 0;
const IP_REQ_TIMED_OUT_CODE: u32 = 11010;
const IP_TTL_EXPIRED_TRANSIT_CODE: u32 = 11013;

struct WlanClientGuard(HANDLE);
impl Drop for WlanClientGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                let _ = WlanCloseHandle(self.0, None);
            }
        }
    }
}

struct WlanMemGuard(*mut c_void);
impl Drop for WlanMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WlanFreeMemory(self.0);
            }
        }
    }
}

struct IcmpHandleGuard(HANDLE);
impl Drop for IcmpHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = IcmpCloseHandle(self.0);
            }
        }
    }
}

struct SnapGuard(HANDLE);
impl Drop for SnapGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[derive(Clone)]
struct WifiLinkInfo {
    ssid: String,
    bssid: String,
    signal_percent: u32,
    rssi_dbm: i32,
    channel: u32,
    phy_type: String,
    auth: String,
    cipher: String,
    rx_mbps: u64,
    tx_mbps: u64,
}

fn ensure_winsock() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let mut wsa = WSADATA::default();
        unsafe {
            let _ = WSAStartup(0x0202, &mut wsa);
        }
    });
}

fn wide_ptr_to_string(ptr: windows::core::PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.0.add(len) != 0 && len < 512 {
            len += 1;
        }
        String::from_utf16_lossy(core::slice::from_raw_parts(ptr.0, len))
    }
}

fn wide_buf_to_string(buf: &[u16]) -> String {
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..nul])
}

fn sockaddr_to_string(sa: *const SOCKADDR) -> Option<(bool, String)> {
    if sa.is_null() {
        return None;
    }
    let family = unsafe { (*sa).sa_family };
    if family == AF_INET {
        let sin = unsafe { &*(sa.cast::<SOCKADDR_IN>()) };
        let addr = unsafe { sin.sin_addr.S_un.S_addr };
        let ip = Ipv4Addr::from(addr.to_ne_bytes());
        return Some((true, ip.to_string()));
    }
    if family == AF_INET6 {
        let sin6 = unsafe { &*(sa.cast::<SOCKADDR_IN6>()) };
        let bytes = unsafe { sin6.sin6_addr.u.Byte };
        let ip = Ipv6Addr::from(bytes);
        return Some((false, ip.to_string()));
    }
    None
}

fn phy_type_name(phy: DOT11_PHY_TYPE) -> &'static str {
    match phy.0 {
        11 => "Wi-Fi 7 (802.11be)",
        10 => "Wi-Fi 6 (802.11ax)",
        9 => "WiGig (802.11ad)",
        8 => "Wi-Fi 5 (802.11ac)",
        7 => "Wi-Fi 4 (802.11n)",
        6 => "802.11g",
        5 | 2 => "802.11b",
        4 => "802.11a",
        1 | 3 => "Legacy 802.11",
        _ => "802.11 Wireless",
    }
}

fn auth_algo_name(auth: DOT11_AUTH_ALGORITHM) -> &'static str {
    match auth.0 {
        9 => "WPA3-Personal (SAE)",
        8 | 11 => "WPA3-Enterprise",
        10 => "OWE (Enhanced Open)",
        7 => "WPA2-Personal (PSK)",
        6 => "WPA2-Enterprise",
        4 => "WPA-Personal",
        3 => "WPA-Enterprise",
        1 => "Open",
        2 => "Shared WEP",
        _ => "Protected",
    }
}

fn cipher_algo_name(cipher: DOT11_CIPHER_ALGORITHM) -> &'static str {
    match cipher.0 {
        10 => "AES-CCMP-256",
        4 => "AES-CCMP",
        9 => "GCMP-256",
        8 => "GCMP",
        2 => "TKIP",
        1 | 5 => "WEP",
        0 => "None",
        _ => "Unknown",
    }
}

fn format_guid(g: &windows::core::GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn query_wifi_connections() -> HashMap<String, WifiLinkInfo> {
    let mut map = HashMap::new();
    let mut negotiated = 0u32;
    let mut handle = HANDLE::default();
    let open_st = unsafe { WlanOpenHandle(2, None, &mut negotiated, &mut handle) };
    if open_st != 0 || handle.0.is_null() {
        return map;
    }
    let _client = WlanClientGuard(handle);

    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
    if unsafe { WlanEnumInterfaces(handle, None, &mut list_ptr) } != 0 || list_ptr.is_null() {
        return map;
    }
    let _list_guard = WlanMemGuard(list_ptr.cast());

    let count = unsafe { (*list_ptr).dwNumberOfItems as usize };
    for idx in 0..count {
        let iface = unsafe { &*(*list_ptr).InterfaceInfo.as_ptr().add(idx) };
        let guid_key = format_guid(&iface.InterfaceGuid).to_ascii_uppercase();

        let mut data_size = 0u32;
        let mut data_ptr: *mut c_void = ptr::null_mut();
        let q_st = unsafe {
            WlanQueryInterface(
                handle,
                &iface.InterfaceGuid,
                wlan_intf_opcode_current_connection,
                None,
                &mut data_size,
                &mut data_ptr,
                None,
            )
        };
        if q_st != 0
            || data_ptr.is_null()
            || (data_size as usize) < size_of::<WLAN_CONNECTION_ATTRIBUTES>()
        {
            if !data_ptr.is_null() {
                unsafe { WlanFreeMemory(data_ptr) };
            }
            continue;
        }
        let _attr_guard = WlanMemGuard(data_ptr);
        let attrs = unsafe { &*(data_ptr.cast::<WLAN_CONNECTION_ATTRIBUTES>()) };
        let assoc = &attrs.wlanAssociationAttributes;
        let sec = &attrs.wlanSecurityAttributes;

        let ssid_len = (assoc.dot11Ssid.uSSIDLength as usize).min(32);
        let ssid = String::from_utf8_lossy(&assoc.dot11Ssid.ucSSID[..ssid_len]).into_owned();
        let bssid_bytes = &assoc.dot11Bssid;
        let bssid = format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            bssid_bytes[0],
            bssid_bytes[1],
            bssid_bytes[2],
            bssid_bytes[3],
            bssid_bytes[4],
            bssid_bytes[5]
        );
        let signal = assoc.wlanSignalQuality.min(100);
        let rssi_dbm = (signal as i32 / 2) - 100;

        let mut channel = 0u32;
        let mut ch_sz = 0u32;
        let mut ch_ptr: *mut c_void = ptr::null_mut();
        if unsafe {
            WlanQueryInterface(
                handle,
                &iface.InterfaceGuid,
                wlan_intf_opcode_channel_number,
                None,
                &mut ch_sz,
                &mut ch_ptr,
                None,
            )
        } == 0
            && !ch_ptr.is_null()
        {
            if (ch_sz as usize) >= size_of::<u32>() {
                channel = unsafe { *(ch_ptr.cast::<u32>()) };
            }
            unsafe { WlanFreeMemory(ch_ptr) };
        }

        let auth = auth_algo_name(sec.dot11AuthAlgorithm).to_string();
        let cipher = cipher_algo_name(sec.dot11CipherAlgorithm).to_string();
        let phy_type = phy_type_name(assoc.dot11PhyType).to_string();

        map.insert(
            guid_key,
            WifiLinkInfo {
                ssid,
                bssid,
                signal_percent: signal,
                rssi_dbm,
                channel,
                phy_type,
                auth,
                cipher,
                rx_mbps: (assoc.ulRxRate as u64) / 1000,
                tx_mbps: (assoc.ulTxRate as u64) / 1000,
            },
        );
    }

    map
}

pub fn get_local_hostname() -> String {
    ensure_winsock();
    let mut buf = [0u8; 256];
    if unsafe { gethostname(&mut buf) } == 0 {
        let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        return String::from_utf8_lossy(&buf[..nul]).into_owned();
    }
    String::new()
}

pub fn enumerate_adapters() -> Vec<NativeAdapterInfo> {
    let wifi_map = query_wifi_connections();
    let flags = GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS;
    let mut size = 16_384u32;
    let mut buf = vec![0u8; size as usize];

    for _ in 0..3 {
        let st = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut size,
            )
        };
        if st == 0 {
            break;
        }
        if st == ERROR_BUFFER_OVERFLOW.0 || st == ERROR_INSUFFICIENT_BUFFER.0 {
            buf.resize(size as usize, 0);
            continue;
        }
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut cur = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !cur.is_null() {
        let row = unsafe { &*cur };
        let desc = wide_ptr_to_string(row.Description);
        let friendly = wide_ptr_to_string(row.FriendlyName);
        let adapter_name = if !row.AdapterName.0.is_null() {
            unsafe { core::ffi::CStr::from_ptr(row.AdapterName.0.cast()) }
                .to_string_lossy()
                .to_ascii_uppercase()
        } else {
            String::new()
        };

        let is_up = row.OperStatus.0 == IF_OPER_STATUS_UP;
        let desc_low = desc.to_ascii_lowercase();
        let adapter_kind = if row.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
            JC_NET_ADAPTER_LOOPBACK
        } else if row.IfType == IF_TYPE_IEEE80211 {
            JC_NET_ADAPTER_WIFI
        } else if row.IfType == IF_TYPE_TUNNEL
            || desc_low.contains("virtual")
            || desc_low.contains("vmware")
            || desc_low.contains("virtualbox")
            || desc_low.contains("hyper-v")
            || desc_low.contains("vpn")
            || desc_low.contains("wireguard")
            || desc_low.contains("tailscale")
        {
            JC_NET_ADAPTER_VIRTUAL
        } else if row.IfType == IF_TYPE_ETHERNET_CSMACD {
            JC_NET_ADAPTER_ETHERNET
        } else {
            JC_NET_ADAPTER_OTHER
        };

        let mac_bytes = if row.PhysicalAddressLength == 6 {
            let mut m = [0u8; 6];
            m.copy_from_slice(&row.PhysicalAddress[..6]);
            Some(m)
        } else {
            None
        };

        let mut ipv4_address = String::new();
        let mut subnet_mask = String::new();
        let mut ipv4_prefix_len = 0u32;
        let mut ipv6_address = String::new();

        let mut ucast = row.FirstUnicastAddress;
        while !ucast.is_null() {
            let ua = unsafe { &*ucast };
            if let Some((is_v4, ip_str)) = sockaddr_to_string(ua.Address.lpSockaddr) {
                if is_v4 && ipv4_address.is_empty() {
                    ipv4_address = ip_str;
                    ipv4_prefix_len = ua.OnLinkPrefixLength as u32;
                    let prefix = ipv4_prefix_len.min(32);
                    let mask_u32 = if prefix == 0 {
                        0u32
                    } else {
                        !0u32 << (32 - prefix)
                    };
                    subnet_mask = Ipv4Addr::from(mask_u32).to_string();
                } else if !is_v4 && ipv6_address.is_empty() {
                    ipv6_address = ip_str;
                }
            }
            ucast = ua.Next;
        }

        let mut gateway_ipv4 = String::new();
        let mut gw = row.FirstGatewayAddress;
        while !gw.is_null() {
            let ga = unsafe { &*gw };
            if let Some((true, ip_str)) = sockaddr_to_string(ga.Address.lpSockaddr)
                && ip_str != "0.0.0.0"
            {
                gateway_ipv4 = ip_str;
                break;
            }
            gw = ga.Next;
        }

        let mut dns_servers = Vec::new();
        let mut dns = row.FirstDnsServerAddress;
        while !dns.is_null() {
            let da = unsafe { &*dns };
            if let Some((_, ip_str)) = sockaddr_to_string(da.Address.lpSockaddr)
                && !ip_str.starts_with("fec0:")
                && !dns_servers.contains(&ip_str)
            {
                dns_servers.push(ip_str);
            }
            dns = da.Next;
        }

        let dhcp_server = if let Some((true, s)) = sockaddr_to_string(row.Dhcpv4Server.lpSockaddr) {
            s
        } else {
            String::new()
        };
        let dhcp_enabled =
            (unsafe { row.Anonymous2.Flags } & 0x0004) != 0 || !dhcp_server.is_empty();

        let mut tx_link_mbps = if row.TransmitLinkSpeed != u64::MAX {
            row.TransmitLinkSpeed / 1_000_000
        } else {
            0
        };
        let mut rx_link_mbps = if row.ReceiveLinkSpeed != u64::MAX {
            row.ReceiveLinkSpeed / 1_000_000
        } else {
            0
        };

        let mut info = NativeAdapterInfo {
            adapter_kind,
            is_up,
            is_default: is_up
                && !gateway_ipv4.is_empty()
                && adapter_kind != JC_NET_ADAPTER_LOOPBACK,
            has_wifi: false,
            dhcp_enabled,
            ipv4_prefix_len,
            mtu: row.Mtu,
            wifi_signal_percent: 0,
            wifi_rssi_dbm: 0,
            wifi_channel: 0,
            wifi_freq_mhz: 0,
            tx_link_mbps,
            rx_link_mbps,
            name: friendly,
            description: desc,
            mac_bytes,
            ipv4_address,
            subnet_mask,
            ipv6_address,
            gateway_ipv4,
            dhcp_server,
            dns_servers,
            wifi_ssid: String::new(),
            wifi_bssid: String::new(),
            wifi_phy_type: String::new(),
            wifi_auth: String::new(),
            wifi_cipher: String::new(),
        };

        if let Some(wlan) = wifi_map.get(&adapter_name) {
            info.has_wifi = true;
            info.wifi_ssid = wlan.ssid.clone();
            info.wifi_bssid = wlan.bssid.clone();
            info.wifi_signal_percent = wlan.signal_percent;
            info.wifi_rssi_dbm = wlan.rssi_dbm;
            info.wifi_channel = wlan.channel;
            info.wifi_phy_type = wlan.phy_type.clone();
            info.wifi_auth = wlan.auth.clone();
            info.wifi_cipher = wlan.cipher.clone();
            if rx_link_mbps == 0 && wlan.rx_mbps > 0 {
                rx_link_mbps = wlan.rx_mbps;
                info.rx_link_mbps = rx_link_mbps;
            }
            if tx_link_mbps == 0 && wlan.tx_mbps > 0 {
                tx_link_mbps = wlan.tx_mbps;
                info.tx_link_mbps = tx_link_mbps;
            }
        }

        out.push(info);
        cur = row.Next;
    }

    out
}

pub fn icmp_echo(target: Ipv4Addr, ttl: Option<u8>, timeout_ms: u32) -> NativeIcmpReply {
    let h_raw = match unsafe { IcmpCreateFile() } {
        Ok(h) if !h.is_invalid() && !h.0.is_null() => h,
        Ok(_) => {
            return NativeIcmpReply {
                error: "IcmpCreateFile returned invalid handle".into(),
                ..Default::default()
            };
        }
        Err(e) => {
            return NativeIcmpReply {
                error: format!("IcmpCreateFile failed: {e}"),
                ..Default::default()
            };
        }
    };
    let _icmp = IcmpHandleGuard(h_raw);

    let payload = [0x4A_u8; 32]; // 32 bytes standard ping payload
    let mut reply_buf = vec![0u8; 256];
    let opts = IP_OPTION_INFORMATION {
        Ttl: ttl.unwrap_or(128),
        ..Default::default()
    };

    let dst_be = u32::from_ne_bytes(target.octets());
    let replies = unsafe {
        IcmpSendEcho(
            h_raw,
            dst_be,
            payload.as_ptr().cast(),
            payload.len() as u16,
            ttl.map(|_| &opts as *const IP_OPTION_INFORMATION),
            reply_buf.as_mut_ptr().cast(),
            reply_buf.len() as u32,
            timeout_ms.max(100),
        )
    };

    if replies == 0 {
        return NativeIcmpReply {
            timed_out: true,
            ..Default::default()
        };
    }

    // Read fields explicitly at fixed 32-bit/pointer layout from ICMP_ECHO_REPLY
    // On 64-bit Windows, `ICMP_ECHO_REPLY` has Status @ +4, RoundTripTime @ +8, DataSize @ +12,
    // Options @ +24 with Ttl @ +24. Using the `windows` struct directly matches exact target ABI!
    #[cfg(target_pointer_width = "64")]
    type EchoReplyTy = windows::Win32::NetworkManagement::IpHelper::ICMP_ECHO_REPLY32;
    #[cfg(target_pointer_width = "32")]
    type EchoReplyTy = windows::Win32::NetworkManagement::IpHelper::ICMP_ECHO_REPLY;

    let rep = unsafe { &*(reply_buf.as_ptr().cast::<EchoReplyTy>()) };
    let responder_ip = Ipv4Addr::from(rep.Address.to_ne_bytes()).to_string();
    let status = rep.Status;
    let rtt_ms = rep.RoundTripTime as f64;
    let rep_ttl = rep.Options.Ttl as u32;

    if status == IP_SUCCESS_CODE {
        NativeIcmpReply {
            responder_ip,
            rtt_ms,
            ttl: rep_ttl,
            is_echo_reply: true,
            ..Default::default()
        }
    } else if status == IP_TTL_EXPIRED_TRANSIT_CODE {
        NativeIcmpReply {
            responder_ip,
            rtt_ms,
            ttl: rep_ttl,
            is_ttl_expired: true,
            ..Default::default()
        }
    } else if status == IP_REQ_TIMED_OUT_CODE {
        NativeIcmpReply {
            timed_out: true,
            ..Default::default()
        }
    } else {
        NativeIcmpReply {
            responder_ip,
            rtt_ms,
            ttl: rep_ttl,
            timed_out: true,
            error: format!("ICMP status {status}"),
            ..Default::default()
        }
    }
}

pub fn read_arp_table() -> HashMap<Ipv4Addr, [u8; 6]> {
    let mut map = HashMap::new();
    let mut size = 0u32;
    let _ = unsafe { GetIpNetTable(None, &mut size, false) };
    if size == 0 {
        return map;
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe {
        GetIpNetTable(
            Some(buf.as_mut_ptr().cast::<MIB_IPNETTABLE>()),
            &mut size,
            false,
        )
    } != 0
    {
        return map;
    }
    let table = unsafe { &*(buf.as_ptr().cast::<MIB_IPNETTABLE>()) };
    let count = table.dwNumEntries as usize;
    let max_fit = (buf.len().saturating_sub(4)) / size_of::<MIB_IPNETROW_LH>();
    for i in 0..count.min(max_fit) {
        let row = unsafe { &*table.table.as_ptr().add(i) };
        if row.dwPhysAddrLen == 6 && unsafe { row.Anonymous.dwType } != 2 {
            let ip = Ipv4Addr::from(row.dwAddr.to_ne_bytes());
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&row.bPhysAddr[..6]);
            if mac != [0u8; 6] && mac != [0xFF; 6] {
                map.insert(ip, mac);
            }
        }
    }
    map
}

pub fn probe_arp(dst: Ipv4Addr) -> Option<[u8; 6]> {
    let dst_be = u32::from_ne_bytes(dst.octets());
    let mut mac_words = [0u32; 2];
    let mut len = 6u32;
    let st = unsafe { SendARP(dst_be, 0, mac_words.as_mut_ptr().cast(), &mut len) };
    if st == 0 && len == 6 {
        let mut bytes = [0u8; 6];
        let raw = [
            (mac_words[0] & 0xFF) as u8,
            ((mac_words[0] >> 8) & 0xFF) as u8,
            ((mac_words[0] >> 16) & 0xFF) as u8,
            ((mac_words[0] >> 24) & 0xFF) as u8,
            (mac_words[1] & 0xFF) as u8,
            ((mac_words[1] >> 8) & 0xFF) as u8,
        ];
        bytes.copy_from_slice(&raw);
        if bytes != [0u8; 6] {
            return Some(bytes);
        }
    }
    None
}

pub fn reverse_dns(ip: Ipv4Addr) -> String {
    ensure_winsock();
    let mut sin = SOCKADDR_IN {
        sin_family: AF_INET,
        ..Default::default()
    };
    sin.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
    let mut host_buf = [0u16; 260];
    let res = unsafe {
        GetNameInfoW(
            (&sin as *const SOCKADDR_IN).cast::<SOCKADDR>(),
            socklen_t(size_of::<SOCKADDR_IN>() as i32),
            Some(&mut host_buf),
            None,
            NI_NAMEREQD as i32,
        )
    };
    if res == 0 {
        let name = wide_buf_to_string(&host_buf);
        if name != ip.to_string() {
            return name;
        }
    }
    String::new()
}

fn tcp_state_name(state: u32) -> &'static str {
    match state {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN_SENT",
        4 => "SYN_RCVD",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT1",
        7 => "FIN_WAIT2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

fn build_pid_name_map() -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return map;
    };
    let _guard = SnapGuard(snap);
    let mut pe = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap, &mut pe) }.is_ok() {
        loop {
            map.insert(pe.th32ProcessID, wide_buf_to_string(&pe.szExeFile));
            if unsafe { Process32NextW(snap, &mut pe) }.is_err() {
                break;
            }
        }
    }
    map
}

pub fn list_active_sockets() -> Vec<NativeSocketEntry> {
    let pid_names = build_pid_name_map();
    let mut out = Vec::new();

    // 1. TCP IPv4 owning-PID table
    let mut size = 0u32;
    let _ = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size,
            false,
            AF_INET.0 as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if size > 0 {
        let mut buf = vec![0u8; size as usize];
        let st = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut size,
                true,
                AF_INET.0 as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if st == WIN32_ERROR(0).0 {
            let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>()) };
            let count = table.dwNumEntries as usize;
            let row_sz =
                size_of::<windows::Win32::NetworkManagement::IpHelper::MIB_TCPROW_OWNER_PID>();
            let max_fit = (buf.len().saturating_sub(4)) / row_sz;
            for i in 0..count.min(max_fit) {
                let r = unsafe { &*table.table.as_ptr().add(i) };
                let local_ip = Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string();
                let remote_ip = Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes()).to_string();
                let local_port = u16::from_be((r.dwLocalPort & 0xFFFF) as u16) as u32;
                let remote_port = u16::from_be((r.dwRemotePort & 0xFFFF) as u16) as u32;
                let st_str = tcp_state_name(r.dwState);
                let is_listening = r.dwState == 2;
                let pname = pid_names
                    .get(&r.dwOwningPid)
                    .cloned()
                    .unwrap_or_else(|| format!("PID {}", r.dwOwningPid));
                out.push(NativeSocketEntry {
                    pid: r.dwOwningPid,
                    local_port,
                    remote_port: if is_listening { 0 } else { remote_port },
                    is_listening,
                    protocol: "TCP".into(),
                    local_addr: local_ip,
                    remote_addr: if is_listening { "*".into() } else { remote_ip },
                    state: st_str.into(),
                    process_name: pname,
                });
            }
        }
    }

    // 2. UDP IPv4 owning-PID endpoints
    let mut udp_sz = 0u32;
    let _ = unsafe {
        GetExtendedUdpTable(
            None,
            &mut udp_sz,
            false,
            AF_INET.0 as u32,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    if udp_sz > 0 {
        let mut buf = vec![0u8; udp_sz as usize];
        let st = unsafe {
            GetExtendedUdpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut udp_sz,
                true,
                AF_INET.0 as u32,
                UDP_TABLE_OWNER_PID,
                0,
            )
        };
        if st == WIN32_ERROR(0).0 {
            let table = unsafe { &*(buf.as_ptr().cast::<MIB_UDPTABLE_OWNER_PID>()) };
            let count = table.dwNumEntries as usize;
            let row_sz =
                size_of::<windows::Win32::NetworkManagement::IpHelper::MIB_UDPROW_OWNER_PID>();
            let max_fit = (buf.len().saturating_sub(4)) / row_sz;
            for i in 0..count.min(max_fit) {
                let r = unsafe { &*table.table.as_ptr().add(i) };
                let local_ip = Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string();
                let local_port = u16::from_be((r.dwLocalPort & 0xFFFF) as u16) as u32;
                let pname = pid_names
                    .get(&r.dwOwningPid)
                    .cloned()
                    .unwrap_or_else(|| format!("PID {}", r.dwOwningPid));
                out.push(NativeSocketEntry {
                    pid: r.dwOwningPid,
                    local_port,
                    remote_port: 0,
                    is_listening: true,
                    protocol: "UDP".into(),
                    local_addr: local_ip,
                    remote_addr: "*".into(),
                    state: "LISTEN".into(),
                    process_name: pname,
                });
            }
        }
    }

    out
}
