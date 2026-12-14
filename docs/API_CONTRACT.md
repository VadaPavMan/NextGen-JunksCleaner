# Native C ABI Contract

## 1. Purpose
Define a stable, versioned C ABI consumed by Python. The ABI (`crates/jc_abi`) is a binary contract; internal Rust implementation may change without breaking callers.

## 2. Rules
- Public structs and exports must remain pure C ABI compatible (`#[repr(C)]`, `extern "C"`).
- Export symbols with `#[unsafe(no_mangle)]` and documented safety contracts.
- Use fixed-width types (`uint32_t`/`u32`, `uint64_t`/`u64`, `int32_t`/`i32`).
- Prefix public symbols and types with `jc_`.
- Every public struct includes `struct_size` and `abi_version` where extensibility is needed.
- No Rust-specific types (`Vec`, `String`, slices), traits, or panics in public signatures.
- No ownership ambiguity.
- Every returned allocation has a matching release function or caller-provided buffer contract.
- All functions return explicit status codes.
- Validate all input pointers and lengths.
- Catch all panics via `ffi_guard` (`std::panic::catch_unwind`) inside exported `jc_*` functions.

## 3. Initial API surface (proposal)
- `jc_get_abi_version`
- `jc_get_library_version`
- `jc_get_capabilities`
- `jc_get_system_snapshot`
- `jc_get_hardware_info`
- `jc_get_device_telemetry`
- `jc_scan_cleanup_targets`
- `jc_free_scan_result`
- `jc_execute_cleanup`
- `jc_execute_memory_clean`
- `jc_get_memory_details`
- `jc_execute_memory_operations`
- `jc_list_installed_apps`
- `jc_free_app_list_result`
- `jc_extract_app_icon`
- `jc_estimate_app_size`
- `jc_run_app_uninstaller`
- `jc_scan_app_leftovers`
- `jc_free_leftover_scan_result`
- `jc_execute_leftover_cleanup`
- `jc_scan_app_registry_leftovers`
- `jc_free_registry_scan_result`
- `jc_execute_registry_cleanup`
- `jc_cancel_operation`
- `jc_get_last_error_message` or explicit result error payload
- `jc_free_string` only if the API intentionally returns allocated strings

Names and signatures must be reviewed and finalized before implementation. Do not invent parallel APIs in Python.

## 4. Status model
Define stable status codes such as:
`JC_OK`, `JC_INVALID_ARGUMENT`, `JC_UNSUPPORTED`, `JC_PERMISSION_DENIED`, `JC_CANCELLED`, `JC_PARTIAL_SUCCESS`, `JC_IO_ERROR`, `JC_INTERNAL_ERROR`, `JC_ABI_MISMATCH`.

OS-specific numeric error codes may be included as diagnostic metadata.

## 5. Memory ownership
Document whether buffers are caller-owned or library-owned. Prefer caller-provided buffers or opaque result handles with explicit free functions. No pointer may outlive its documented owner.

## 6. Progress and cancellation
Callbacks must include operation ID, stage, completed count, total count if known, and safe message code. Callback may run on a worker thread. Callbacks must not retain caller pointers after return. Cancellation must be thread-safe and cooperative.

## 7. ABI compatibility
Increment ABI major for breaking changes. Additive fields require size/version-aware handling. Python wrapper checks ABI version before invoking operations. Test x64 and ARM64 if supported.


## Disk Space & Deep Cleanup C ABI Extensions (v1.x additive)
Added additive, `struct_size` + `abi_version` guarded C APIs and explicit `jc_free_*` cleanup functions:
- `jc_list_volumes` / `jc_free_volume_list`
- `jc_list_deep_cleanup_targets` / `jc_free_deep_target_list`
- `jc_scan_deep_cleanup` / `jc_free_deep_scan_result` / `jc_execute_deep_cleanup`
- `jc_analyze_disk_space` / `jc_free_space_analysis_result`
- `jc_scan_large_files` / `jc_free_large_file_scan_result`
- `jc_scan_duplicate_files` / `jc_free_duplicate_scan_result`
- `jc_execute_path_cleanup`

## Network Test & Diagnostics C ABI Extensions (v1.x additive)
Added additive, `struct_size` + `abi_version` guarded C APIs, cooperative cancellation support, strict local-IP scope guards, and explicit `jc_free_*` cleanup functions (`src/rust/crates/jc_abi/src/network_model.rs`, `src/rust/crates/jc_ffi/src/lib.rs`):
- `jc_get_network_overview` / `jc_free_network_overview` (interface enumeration + Wi-Fi radio/SSID/RSSI/PHY/security metadata via Win32 `wlanapi`/`iphlpapi` or Linux `/sys/class/net` & `/proc`)
- `jc_ping_host` (unprivileged ICMP ping series reporting DNS lookup ms, Min/Avg/Max RTT, jitter, packet loss %, TTL)
- `jc_trace_route` / `jc_free_traceroute_result` (hop-by-hop unprivileged ICMP traceroute with live progress callbacks)
- `jc_scan_lan_devices` / `jc_free_lan_scan_result` (bounded `/24` ARP neighbor + ICMP sweep with OUI vendor lookup, rDNS, gateway/local roles)
- `jc_probe_lan_ports` / `jc_free_port_probe_result` (TCP port & service banner audit strictly restricted to RFC1918 private, loopback `127/8`, or link-local `169.254/16` targets; public IPs rejected with `JC_ERROR_INVALID_ARGUMENT`)
- `jc_list_network_connections` / `jc_free_net_connections_result` (`netstat`-style TCP/UDP endpoint snapshot mapped to owning process IDs and names)
