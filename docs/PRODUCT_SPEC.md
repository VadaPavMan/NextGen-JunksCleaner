# Product Specification

## 1. Product vision
JunksCleaner is a lightweight desktop utility for Windows and Linux that gives users safe, understandable control over selected maintenance tasks and useful visibility into system resource usage.

It is not intended to be a magical one-click performance booster. The product should show what it will do, why it is safe, what permissions are required, and what changed.

## 2. Target users
- Everyday desktop and laptop users who need to inspect and remove clearly disposable temporary data.
- Technical users who want system resource monitoring and storage analysis.
- Developers and power users who value logs, predictable behaviour, and transparent native operations.

## 3. Product goals
1. Safe, accurate junk-file discovery and cleanup.
2. Low idle CPU and memory footprint.
3. Useful live CPU, memory, disk and process information.
4. Clearly explained, opt-in memory maintenance where supported.
5. A consistent GUI on Windows and Linux.
6. Modular architecture that permits new cleaners and platform adapters.
7. Robust handling of permissions, locked files, partial failures, and cancellation.

## 4. Non-goals for initial releases
- General-purpose registry cleaning or registry repair (exception: scoped, preview-first, per-application post-uninstall leftover key removal restricted strictly to verified entries created by the uninstalled application and confirmed explicitly by the user).
- Driver updates.
- Antivirus or malware removal.
- Automatic deletion of downloads, documents, photos, browser profiles, or user-created content (exception: interactive Large File Cleanup and Duplicate Cleanup where the user inspects scan results, manually selects files to delete vs keep, confirms the operation, and items move to Recycle Bin / Trash by default per ADR-0006).
- Automatic service disabling or startup optimization.
- Guaranteed FPS, battery-life, boot-time, or performance improvements.
- Kernel drivers, kernel modules, or undocumented system hooks.
- Cloud account, telemetry, or remote device management.
- Unattended aggressive RAM cleaning by default (exception: optional user-configured interval, low-free-memory threshold with cooldown, and global hotkey memory maintenance, all disabled by default).

## 5. Core user journeys
### Scan and clean
1. User opens Junk Cleaner.
2. App discovers only enabled, known cleanup targets.
3. App displays category, path, item count, estimated size, and risk.
4. User reviews individual categories and can deselect items.
5. User confirms the operation.
6. Engine revalidates paths and target policy immediately before deletion.
7. User sees per-target progress and skipped/error counts.
8. A report is recorded without storing unnecessary sensitive file contents.

### Monitor system
1. User opens dashboard.
2. App samples metrics at a modest configurable interval.
3. UI shows timestamped values and indicates unavailable metrics.
4. Monitoring stops or slows when the app is minimized, according to settings.

### Disk space analysis, Deep Cleanup, Large File & Duplicate Cleanup
1. User selects a Disk Space workflow (Deep Cleanup targets, Disk Space Analysis root/drive, Large File threshold scan, or Duplicate File hash scan).
2. Native Rust engine traverses eligible drives/directories in a background worker supporting cooperative cancellation and skips symlinks/reparse points, mount boundaries, and protected OS internals.
3. UI displays categorized results (junk categories, folder/category breakdown, large files, or SHA-256 duplicate groups) with no automatic deletion.
4. User manually selects items/copies to keep or delete and confirms explicitly.
5. Engine revalidates paths at execution time against OS-protected blocklists, symlink/TOCTOU checks, and file locks, moving user files to Recycle Bin / Trash by default (or permanent deletion when opted in) and logging only privacy-minimal summary totals.

### Memory operation
1. User selects an explicitly described operation.
2. App explains its effect, platform requirement, and possible downside.
3. User confirms.
4. The native backend performs only that operation.
5. Before/after measurements are shown without claiming that all freed cache equals improved performance.

### Network test & local diagnostics
1. User opens **Network Test** directly below **Uninstaller** to inspect local adapter and Wi-Fi radio telemetry (SSID/BSSID, RSSI, band/channel, PHY generation, WPA2/WPA3 security grade, IPv4/IPv6, gateway, DNS, MAC/OUI vendor) and live PC TCP/UDP sockets mapped to processes.
2. External probes (Public IP/ISP edge trace, DNS resolver benchmark, multi-stream HTTPS Download/Upload speed test with loaded-latency bufferbloat rating, Ping, and Traceroute) execute **only** when explicitly initiated by the user and support cooperative cancellation.
3. Local Wi-Fi/LAN discovery sweeps at most a `/24` IPv4 subnet (`<= 254` hosts), and the read-only TCP port/service inspector strictly rejects non-local/public IP addresses.

## 6. UX principles
- Clear labels; no ambiguous "Boost" button.
- Show units and timestamps.
- Distinguish used, available, cached, committed, and swap/pagefile metrics.
- Explain why a file is eligible for deletion.
- Preview is mandatory for destructive cleanup.
- Partial success must be visible.
- Permission requests must be transparent and explained (with startup UAC elevation on Windows per ADR-0005).
- Keyboard navigation, accessible labels, scalable layouts, and localization readiness.

## 7. Performance goals (initial engineering targets)
These are targets to measure, not claims:
- Idle GUI CPU use should normally remain near zero between refreshes.
- Monitoring cadence configurable; default around 2 seconds, subject to profiling.
- No unbounded history buffers.
- No full filesystem scans on the GUI thread.
- Large scans and cleanup operations must be cancellable.
- Memory footprint should be measured on a clean packaged build and recorded in release QA.

## 8. Supported platforms
Initial target: 64-bit Windows 10/11 and mainstream 64-bit Linux distributions using supported desktop environments. Exact minimum versions and distributions must be declared after CI/build verification. Unsupported operations must return `UNSUPPORTED`, not silently substitute a different operation.

## 9. Product terminology
Prefer "temporary files", "cached data", "available memory", "standby/cache", and "memory operation". Avoid "boost RAM", "free all RAM", "repair PC", and unsubstantiated speed claims.
