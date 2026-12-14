# Network Test — Phased Execution Plan

## Goal
Add a comprehensive **Network Test** tab directly below **Uninstaller** in JunksCleaner, covering:
1. Active Wi-Fi / Ethernet / Internet connection details (SSID, BSSID, Signal % & RSSI dBm, Band & Channel, PHY `Wi-Fi 4/5/6/6E/7`, Security/Cipher, Adapter MAC & OUI vendor, IPv4/IPv6, Gateway, DHCP, DNS, Link Speed, opt-in Public IP / ISP PoP lookup).
2. Multi-stream HTTPS Speed Test (Download Mbps, Upload Mbps, Idle & Loaded Latency / Bufferbloat, server info, cooperative cancellation).
3. Unprivileged Ping, Jitter, Packet Loss & Traceroute hop diagnostics, plus DNS resolver comparison (`System`, `1.1.1.1`, `8.8.8.8`, `9.9.9.9`).
4. Local Wi-Fi / LAN Connected Devices scanner (ARP neighbor + bounded `/24` sweep + OUI vendor + reverse DNS + gateway/local role), strict RFC1918/loopback-scoped Local Port & Service Inspector (`nmap`-style quick security audit), and Live PC Active Connections (`netstat`-style TCP/UDP + Process/PID).

## Build Order & Stack Choice
- **Backend First (`Rust` -> `Python Service/Workers` -> `PySide6 UI`):**
  1. **Rust Native Core (`jc_abi`, `jc_core`, `jc_platform_windows`, `jc_platform_linux`, `jc_ffi`):** Owns OS adapter/Wi-Fi telemetry (`wlanapi` + `iphlpapi` on Windows; `/proc`/`/sys`/`getifaddrs`/`arp` on Linux), unprivileged ICMP Ping & Traceroute (`IcmpSendEcho`), bounded parallel `/24` ARP LAN discovery (`SendARP`), strictly private-IP scoped port probing, and TCP/UDP process socket enumeration (`GetExtendedTcpTable`).
  2. **Python Orchestration & Speed Test (`services/network.py`, `workers/network_worker.py`, `native/types.py`, `ffi.py`):** C ABI bindings + `NetworkService` implementing multi-stream HTTPS Speed Test, DNS latency benchmark, and opt-in Public IP trace via Python stdlib (`http.client`, `ssl`, `socket`, `ThreadPoolExecutor`) with zero extra external dependencies.
  3. **PySide6 Frontend (`views/network_page.py`, `views/network_tabs/*`, `main_window.py`):** 4 clean sub-tabs (*Overview & Wi-Fi*, *Speed Test*, *Ping & Traceroute*, *LAN & Security*) supporting Light & Dark themes cleanly via existing stylesheets & `wifi.svg`.

> Note on `/google-antigravity-sdk`: JunksCleaner is a local desktop utility without agent LLM orchestration or `GEMINI_API_KEY`, so `google-antigravity` cloud SDK packages are intentionally omitted per `AGENTS.md` (zero unrequested/unapproved dependencies) and `CLAUDE.md` (*Simplicity First*).

## Safety & Privacy Boundaries (`SECURITY.md` Alignment)
- External HTTPS checks (Speed Test, Public IP/ISP lookup) run **only** on explicit user click—never silently in the background.
- LAN scanning is strictly capped to the local IPv4 `/24` host range (`<= 254` hosts).
- Port probing rejects public/routable Internet IPs (`JC_ERROR_INVALID_ARGUMENT`), allowing only private RFC1918 (`10/8`, `172.16/12`, `192.168/16`), RFC6598 CGNAT? No—strictly RFC1918, loopback `127/8`, or link-local `169.254/16`.
- Read-only diagnostics only: no packet sniffing, ARP spoofing, deauth, or intrusive exploitation.

## Parts & Verification
1. **Part 1 — Rust C ABI & Core Network Utilities (`jc_abi`, `jc_core`, `jc_ffi`):** `[Done]` `#[repr(C)]` network structs, OUI vendor lookup, Wi-Fi channel math, IP safety guard, ping stats, additive C ABI symbols (`jc_get_network_overview`, `jc_ping_host`, `jc_trace_route`, `jc_scan_lan_devices`, `jc_probe_lan_ports`, `jc_list_network_connections`, plus `jc_free_*`).
2. **Part 2 — Windows & Linux Platform Adapters (`jc_platform_windows`, `jc_platform_linux`):** `[Done]` Win32 `wlanapi`/`iphlpapi`/`winsock`/`toolhelp` implementation + POSIX Linux implementation + `jc_ffi` integration tests (`src/rust/crates/jc_ffi/tests/network_test.rs`).
3. **Part 3 — Python FFI, NetworkService & Workers:** `[Done]` `ctypes` structs, `NativeCore` methods, `NetworkService` (HTTPS download/upload speed test + idle/loaded latency + DNS benchmark + Public IP), and cancellable `QThread` workers.
4. **Part 4 — PySide6 `NetworkPage` & `MainWindow` Integration:** `[Done]` 4 sub-tabs below Uninstaller (`wifi.svg` nav icon, Dark/Light themes, reactive states, `MainWindow.closeEvent` shutdown).
5. **Part 5 — Documentation & Full Regression Suite:** `[Done]` Updated `docs/API_CONTRACT.md`, `docs/PRODUCT_SPEC.md`, `docs/FEATURE_MATRIX.md`, `docs/CHANGELOG.md`, and verified Rust & Python test/lint suites.
