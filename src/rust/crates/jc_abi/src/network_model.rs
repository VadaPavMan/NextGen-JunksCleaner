//! C ABI types and constants for the Network Test module (`jc_network_*`).

use core::ffi::{c_char, c_void};

use crate::types::jc_disk_progress_callback_t;

pub const JC_NET_STR_PROTO: usize = 16;
pub const JC_NET_STR_STATE: usize = 32;
pub const JC_NET_STR_SHORT: usize = 64;
pub const JC_NET_STR_MED: usize = 128;
pub const JC_NET_STR_LONG: usize = 256;

pub const JC_NET_ADAPTER_OTHER: u32 = 0;
pub const JC_NET_ADAPTER_WIFI: u32 = 1;
pub const JC_NET_ADAPTER_ETHERNET: u32 = 2;
pub const JC_NET_ADAPTER_LOOPBACK: u32 = 3;
pub const JC_NET_ADAPTER_VIRTUAL: u32 = 4;

pub const JC_PORT_CLOSED: u32 = 0;
pub const JC_PORT_OPEN: u32 = 1;
pub const JC_PORT_FILTERED: u32 = 2;

pub const JC_NET_RISK_INFO: u32 = 0;
pub const JC_NET_RISK_LOW: u32 = 1;
pub const JC_NET_RISK_MEDIUM: u32 = 2;
pub const JC_NET_RISK_HIGH: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_network_adapter_t {
    pub adapter_kind: u32,
    pub is_up: u32,
    pub is_default: u32,
    pub has_wifi: u32,
    pub dhcp_enabled: u32,
    pub ipv4_prefix_len: u32,
    pub mtu: u32,
    pub wifi_signal_percent: u32,
    pub wifi_rssi_dbm: i32,
    pub wifi_channel: u32,
    pub wifi_freq_mhz: u32,
    pub reserved0: u32,
    pub tx_link_mbps: u64,
    pub rx_link_mbps: u64,
    pub name: [c_char; JC_NET_STR_MED],
    pub description: [c_char; JC_NET_STR_LONG],
    pub mac_address: [c_char; JC_NET_STR_SHORT],
    pub mac_vendor: [c_char; JC_NET_STR_MED],
    pub ipv4_address: [c_char; JC_NET_STR_SHORT],
    pub subnet_mask: [c_char; JC_NET_STR_SHORT],
    pub ipv6_address: [c_char; JC_NET_STR_SHORT],
    pub gateway_ipv4: [c_char; JC_NET_STR_SHORT],
    pub dhcp_server: [c_char; JC_NET_STR_SHORT],
    pub dns_servers: [c_char; JC_NET_STR_LONG],
    pub wifi_ssid: [c_char; JC_NET_STR_MED],
    pub wifi_bssid: [c_char; JC_NET_STR_SHORT],
    pub wifi_phy_type: [c_char; JC_NET_STR_SHORT],
    pub wifi_band: [c_char; JC_NET_STR_SHORT],
    pub wifi_auth: [c_char; JC_NET_STR_SHORT],
    pub wifi_cipher: [c_char; JC_NET_STR_SHORT],
    pub security_note: [c_char; JC_NET_STR_MED],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_network_overview_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub adapter_count: u32,
    pub has_default_route: u32,
    pub primary_index: i32,
    pub reserved0: u32,
    pub timestamp_ms: u64,
    pub adapters: *mut jc_network_adapter_t,
    pub primary_gateway: [c_char; JC_NET_STR_SHORT],
    pub primary_dns: [c_char; JC_NET_STR_LONG],
    pub hostname: [c_char; JC_NET_STR_MED],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_ping_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub count: u32,
    pub timeout_ms: u32,
    pub cancel_token: *const c_void,
    pub host: [c_char; JC_NET_STR_LONG],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_ping_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub probes_sent: u32,
    pub probes_received: u32,
    pub packet_loss_percent: f64,
    pub dns_resolve_ms: f64,
    pub min_rtt_ms: f64,
    pub avg_rtt_ms: f64,
    pub max_rtt_ms: f64,
    pub jitter_ms: f64,
    pub last_ttl: u32,
    pub was_cancelled: u32,
    pub host: [c_char; JC_NET_STR_LONG],
    pub resolved_ip: [c_char; JC_NET_STR_SHORT],
    pub error_message: [c_char; JC_NET_STR_LONG],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_traceroute_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub max_hops: u32,
    pub timeout_ms: u32,
    pub cancel_token: *const c_void,
    pub progress_cb: jc_disk_progress_callback_t,
    pub user_data: *mut c_void,
    pub host: [c_char; JC_NET_STR_LONG],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_traceroute_hop_t {
    pub hop_number: u32,
    pub timed_out: u32,
    pub rtt_ms: f64,
    pub ip_address: [c_char; JC_NET_STR_SHORT],
    pub hostname: [c_char; JC_NET_STR_MED],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_traceroute_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub hop_count: u32,
    pub reached_target: u32,
    pub was_cancelled: u32,
    pub reserved0: u32,
    pub hops: *mut jc_traceroute_hop_t,
    pub resolved_ip: [c_char; JC_NET_STR_SHORT],
    pub error_message: [c_char; JC_NET_STR_LONG],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_lan_scan_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub timeout_ms: u32,
    pub include_ping_rtt: u32,
    pub cancel_token: *const c_void,
    pub progress_cb: jc_disk_progress_callback_t,
    pub user_data: *mut c_void,
    pub subnet_cidr: [c_char; JC_NET_STR_SHORT],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_lan_device_t {
    pub is_gateway: u32,
    pub is_local_host: u32,
    pub is_reachable: u32,
    pub reserved0: u32,
    pub rtt_ms: f64,
    pub ip_address: [c_char; JC_NET_STR_SHORT],
    pub mac_address: [c_char; JC_NET_STR_SHORT],
    pub vendor: [c_char; JC_NET_STR_MED],
    pub hostname: [c_char; JC_NET_STR_MED],
    pub device_role: [c_char; JC_NET_STR_SHORT],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_lan_scan_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub device_count: u32,
    pub hosts_probed: u32,
    pub was_cancelled: u32,
    pub reserved0: u32,
    pub duration_ms: u64,
    pub devices: *mut jc_lan_device_t,
    pub subnet_cidr: [c_char; JC_NET_STR_SHORT],
    pub gateway_ip: [c_char; JC_NET_STR_SHORT],
    pub local_ip: [c_char; JC_NET_STR_SHORT],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_port_probe_options_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub timeout_ms: u32,
    pub custom_port_count: u32,
    pub cancel_token: *const c_void,
    pub custom_ports: *const u16,
    pub target_ip: [c_char; JC_NET_STR_SHORT],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_port_probe_entry_t {
    pub port: u32,
    pub state: u32,
    pub risk_level: u32,
    pub reserved0: u32,
    pub service_name: [c_char; JC_NET_STR_SHORT],
    pub banner: [c_char; JC_NET_STR_LONG],
    pub risk_note: [c_char; JC_NET_STR_MED],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_port_probe_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub entry_count: u32,
    pub open_count: u32,
    pub was_cancelled: u32,
    pub reserved0: u32,
    pub duration_ms: u64,
    pub entries: *mut jc_port_probe_entry_t,
    pub target_ip: [c_char; JC_NET_STR_SHORT],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_net_connection_t {
    pub pid: u32,
    pub local_port: u32,
    pub remote_port: u32,
    pub is_listening: u32,
    pub protocol: [c_char; JC_NET_STR_PROTO],
    pub local_addr: [c_char; JC_NET_STR_SHORT],
    pub remote_addr: [c_char; JC_NET_STR_SHORT],
    pub state: [c_char; JC_NET_STR_STATE],
    pub process_name: [c_char; JC_NET_STR_MED],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct jc_net_connections_result_t {
    pub struct_size: u32,
    pub abi_version: u32,
    pub connection_count: u32,
    pub tcp_established_count: u32,
    pub tcp_listening_count: u32,
    pub udp_endpoint_count: u32,
    pub connections: *mut jc_net_connection_t,
}

// ── Shared Platform-Neutral Adapter DTOs (Rust internal, not C ABI) ────────

/// Platform adapter description returned to `jc_core::network`.
#[derive(Clone, Debug, Default)]
pub struct NativeAdapterInfo {
    pub adapter_kind: u32,
    pub is_up: bool,
    pub is_default: bool,
    pub has_wifi: bool,
    pub dhcp_enabled: bool,
    pub ipv4_prefix_len: u32,
    pub mtu: u32,
    pub wifi_signal_percent: u32,
    pub wifi_rssi_dbm: i32,
    pub wifi_channel: u32,
    pub wifi_freq_mhz: u32,
    pub tx_link_mbps: u64,
    pub rx_link_mbps: u64,
    pub name: String,
    pub description: String,
    pub mac_bytes: Option<[u8; 6]>,
    pub ipv4_address: String,
    pub subnet_mask: String,
    pub ipv6_address: String,
    pub gateway_ipv4: String,
    pub dhcp_server: String,
    pub dns_servers: Vec<String>,
    pub wifi_ssid: String,
    pub wifi_bssid: String,
    pub wifi_phy_type: String,
    pub wifi_auth: String,
    pub wifi_cipher: String,
}

/// Platform ICMP echo reply returned by native echo helper.
#[derive(Clone, Debug, Default)]
pub struct NativeIcmpReply {
    pub responder_ip: String,
    pub rtt_ms: f64,
    pub ttl: u32,
    pub is_echo_reply: bool,
    pub is_ttl_expired: bool,
    pub timed_out: bool,
    pub error: String,
}

/// Platform TCP/UDP socket entry returned to `jc_core::network`.
#[derive(Clone, Debug, Default)]
pub struct NativeSocketEntry {
    pub pid: u32,
    pub local_port: u32,
    pub remote_port: u32,
    pub is_listening: bool,
    pub protocol: String,
    pub local_addr: String,
    pub remote_addr: String,
    pub state: String,
    pub process_name: String,
}
