# Feature Matrix

Legend: `P0` initial foundation, `P1` next milestone, `P2` later, `Research` requires design/verification. Nothing here means implemented.

| Feature | Windows | Linux | Priority | Notes |
|---|---|---|---|---|
| Temporary-file scan | Yes | Yes | P0 | Allow-listed targets only |
| Temporary-file cleanup | Yes | Yes | P0 | Preview, confirmation, revalidation |
| Cleanup history | Yes | Yes | P0 | Privacy-minimal metadata |
| CPU monitoring | Yes | Yes | P0 | Platform adapter |
| Memory monitoring | Yes | Yes | P0 | Different OS metric semantics |
| Disk usage monitoring | Yes | Yes | P0 | Per-volume |
| Process list/basic metrics | Yes | Yes | P1 | Permission-limited fields |
| Storage analyzer | Supported | Supported | P1 | Volume inventory, bounded directory tree & category breakdown; skips symlinks & mount boundaries |
| Deep cleanup (multi-target junk) | Supported | Supported | P1 | Temp, crash dumps, thumb/shader cache, WU/WER, closed-browser cache-only, opt-in Recycle Bin/Trash |
| Large file finder & cleanup | Supported | Supported | P1 | Bounded heap scan, manual selection, Trash/Recycle Bin default, OS-protected blocklist |
| Duplicate file finder & cleanup | Supported | Supported | P1 | 3-stage pipeline (size -> partial hash -> full SHA-256), hardlink-safe, manual keep/delete |
| Recycle bin/trash cleanup | Supported | Supported | P1 | Opt-in preview + platform-supported shell/XDG Trash APIs |
| Browser cache cleanup | Supported | Supported | P1 | Safe cache subdirs only when browser closed; never removes profiles, logins, or bookmarks |
| App-specific cache cleanup | Supported | Supported | P1 | Shader, thumbnail, WER, Windows Update download caches |
| Application uninstaller & file leftovers | Supported | N/A | P1 | Win32, MSI/UserData, Microsoft Store/AppX, Force Removal, and scoped preview-first per-app registry leftover removal |
| Windows standby-list operation | Supported | N/A | P2 | Full WinMemoryCleaner parity: Modified, Standby, Low-Priority Standby, System Cache, Combined List, Registry Cache, Modified File Cache |
| Windows working-set trim | Supported | N/A | P2 | Enabled by default (`MemoryEmptyWorkingSets` when exclusions empty; per-process `EmptyWorkingSet` when exclusions set) |
| Linux drop-caches operation | N/A | Unsupported | P2 | Explicitly unsupported; do not discard kernel caches automatically |
| Network overview & Wi-Fi radio inspector | Supported | Supported | P1 | Adapter IPv4/IPv6, gateway, DHCP, DNS, MAC/OUI vendor, Wi-Fi SSID/RSSI/channel/PHY/security, opt-in public IP trace |
| Multi-stream HTTPS speed & bufferbloat test | Supported | Supported | P1 | Parallel download/upload throughput, idle ping & jitter, loaded latency (A+–D bufferbloat), cooperative cancel |
| Ping, traceroute & DNS benchmark | Supported | Supported | P1 | Unprivileged ICMP ping/traceroute hops + System/1.1.1.1/8.8.8.8/9.9.9.9/OpenDNS UDP latency comparison |
| LAN device discovery, local port audit & sockets | Supported | Supported | P1 | Bounded `/24` ARP+ICMP LAN sweep, strict RFC1918/loopback TCP service inspector, live TCP/UDP PID sockets |
| Startup app management | Research | Research | P2 | No automatic disabling |
| Service management | Research | Research | P2 | High risk; defer |
| Scheduled cleanup | Yes | Yes | P2 | User-configured and opt-in |
| Tray integration | Yes | Yes | P2 | Must be low overhead |
| CLI/headless mode | Yes | Yes | P2 | Reuse same application services |

## Release gates
A feature may be marked "Supported" only after:
- implementation exists for the named OS/version/architecture;
- positive and negative tests pass;
- permission and unsupported cases are tested;
- operation is documented;
- user-facing description is accurate;
- packaged build is verified.
