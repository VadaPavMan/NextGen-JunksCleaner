<div align="center">
  <img src="assets/logo.png" alt="JunksCleaner Logo" width="158"/>
  <h1>JunksCleaner</h1>
  <p><strong>Lightweight, transparent, cross-platform system maintenance, memory optimization, storage analysis, uninstaller, and network diagnostics utility.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-0f172a?style=flat-square" alt="Platform: Windows & Linux" />
    <img src="https://img.shields.io/badge/GUI-Python%203.11%2B%20%2F%20PySide6-1e293b?style=flat-square" alt="GUI: Python / PySide6" />
    <img src="https://img.shields.io/badge/Core-Rust%20Native%20C%20ABI-c0392b?style=flat-square" alt="Core: Rust Native C ABI" />
    <img src="https://img.shields.io/badge/Themes-Dark%20%26%20Light-334155?style=flat-square" alt="Themes: Dark & Light" />
  </p>

  <img src="assets/banner.png" alt="JunksCleaner Banner" width="100%" />
</div>

---

## Overview

**JunksCleaner** is a desktop system-maintenance suite built for **Windows** and **Linux**. It combines a responsive **Python / PySide6** interface with a high-performance **Rust native core** (`junkscleaner_native`) communicating over a stable, panic-guarded C ABI.

Every destructive or privileged operation is preview-first, cancellable, and transparent—showing exact targets, sizes, permissions, and structured results without silent background modifications.

---

## Key Features

### 1. System Overview Dashboard
- **Live Device Telemetry:** Real-time CPU, Memory, GPU, CPU temperature, network throughput, and disk read/write speeds.
- **Hardware Inventory:** Hostname, CPU model & topology, total physical RAM, GPU, and OS build summary with one-click clipboard copy.
- **Quick Memory & Disk Space Cards:** Instant cached/standby RAM summary with **Quick Clean** and **Advanced Clean** shortcuts, plus primary volume usage and direct space analysis access.
- **Activity History Chart:** Interactive 7 / 30 / 90-day breakdown across Junk Cleanup and Memory Cleanup records.

### 2. Junk Cleaner
- Scans allow-listed temporary directories and disposable cache locations.
- Displays item counts, sizes, risk badges, and paths before any removal.
- Revalidates paths and symlink/reparse boundaries immediately prior to cleanup.

### 3. Disk Space Suite
- **Deep Cleanup:** Categorized system and application caches (temp folders, crash dumps, shader/thumbnail caches, closed-browser caches, and opt-in Recycle Bin / Trash cleanup).
- **Large File Cleanup:** Fast bounded-heap scanner locating oversized files across drives with extension/size filters, manual selection, and Recycle Bin / Trash removal by default.
- **Duplicate Cleanup:** 3-stage pipeline (size grouping -> partial hash -> full SHA-256) with hardlink safety and per-group keep/delete validation.
- **Disk Space Analysis:** Volume inventory and folder/category size breakdown skipping symlinks and mount boundaries.

### 4. Clean Memory
- **Physical RAM & List Breakdown:** Live in-use, available, standby, modified, free/zeroed, and commit metrics.
- **Granular Native Operations:** Working sets, system file cache, modified page list, standby list, low-priority standby list, combined page list, registry cache, and modified file cache.
- **Per-Step Benchmarking & Exclusions:** Built-in step benchmark, process exclusion list, opt-in interval/low-RAM triggers, global hotkey support, and scoped UAC helper (`jc_mem_helper`) fallback on Windows.

### 5. Application Uninstaller
- Enumerates Win32, MSI, and Microsoft Store (AppX) applications with extracted app icons and install sizes.
- Runs native uninstallers cleanly, tracks child installer processes, and offers preview-first leftover file and per-app registry trace cleanup.

### 6. Network Test & Local Diagnostics
- **Overview & Wi-Fi:** Active adapter telemetry (IPv4/IPv6, gateway, DHCP, DNS, MAC + OUI vendor, link speed), Wi-Fi radio metrics (SSID, BSSID, RSSI dBm, band, channel, PHY generation, security/cipher grade), opt-in Public IP / ISP edge lookup, and DNS resolver latency benchmark.
- **Speed Test:** Multi-stream HTTPS download and upload throughput test with idle ping/jitter, loaded latency, and Bufferbloat grading.
- **Ping & Traceroute:** Unprivileged ICMP ping series (Min/Avg/Max RTT, jitter, packet loss, DNS resolve time) and hop-by-hop traceroute.
- **LAN Devices & Security:** Fast parallel `/24` ARP + ICMP device discovery with OUI vendor and local hostname resolution, strictly private/loopback-scoped TCP port & service inspector, and live PC TCP/UDP socket viewer mapped to owning processes.

### 7. Activity Log & Settings
- Privacy-minimal operation history across cleanups, memory optimizations, and uninstallations.
- Dark and Light themes, configurable monitoring cadence, confirmation prompts, and responsive collapsible sidebar navigation.

---

## Screenshots

<p align="center">
  <img src="screenshots/photo1.png" alt="JunksCleaner Screenshot 1" width="100%" />
</p>

<p align="center">
  <img src="screenshots/photo2.png" alt="JunksCleaner Screenshot 2" width="100%" />
</p>

<p align="center">
  <img src="screenshots/photo3.png" alt="JunksCleaner Screenshot 3" width="100%" />
</p>

<p align="center">
  <img src="screenshots/photo4.png" alt="JunksCleaner Screenshot 4" width="100%" />
</p>

<p align="center">
  <img src="screenshots/photo5.png" alt="JunksCleaner Screenshot 5" width="100%" />
</p>

<p align="center">
  <img src="screenshots/photo6.png" alt="JunksCleaner Screenshot 6" width="100%" />
</p>

---

## Architecture

```text
app/junkscleaner/                 # Python 3.11+ / PySide6 GUI, services & QThread workers
  ├── views/                      # Dashboard, Cleaner, Disk Space, Memory, Uninstaller, Network Test, Activity, Settings
  ├── services/                   # Thread-safe orchestration & cooperative cancellation
  ├── workers/                    # Non-blocking background QThread workers
  ├── native/                     # ctypes FFI bindings & ABI version validation
  └── resources/                  # Dark/Light QSS themes, PNG & vector SVG assets

src/rust/                         # Rust Workspace (Native Core)
  ├── crates/jc_abi/              # #[repr(C)] structs, status codes & ffi_guard
  ├── crates/jc_core/             # Platform-neutral cleanup, hashing, memory & network engines
  ├── crates/jc_platform_windows/ # Win32, NT, WlanAPI, IPHelper & Toolhelp adapters
  ├── crates/jc_platform_linux/   # Linux /proc, /sys, getifaddrs & XDG Trash adapters
  ├── crates/jc_ffi/              # Shared library cdylib exports (junkscleaner_native)
  └── crates/jc_mem_helper/       # Scoped UAC elevation helper (Windows)
```

---

## Building & Running

### Prerequisites
- **Python 3.11+** with `PySide6`
- **Rust toolchain** (`cargo`, `rustc`)

### 1. Build the Rust Native Core
```bash
cargo build --manifest-path src/rust/Cargo.toml --workspace --release
```

### 2. Launch the Application
```bash
python -m venv .venv
# Windows
.venv\Scripts\pip install -e .
.venv\Scripts\python app/junkscleaner/main.py
```

### 3. Run Tests & Static Checks
```bash
# Rust checks & tests
cargo fmt --manifest-path src/rust/Cargo.toml --all -- --check
cargo clippy --manifest-path src/rust/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --manifest-path src/rust/Cargo.toml --workspace

# Python lint & test suite
.venv\Scripts\ruff.exe check app tests
.venv\Scripts\python.exe -m pytest tests/python/ -v
```

---

## Safety & Privacy
- **Preview before removal:** Destructive actions require explicit review and confirmation.
- **Path & symlink protection:** Protected OS roots and reparse points/symlinks are blocked and revalidated before deletion.
- **Opt-in external network checks:** Public IP lookup, DNS benchmarks, and HTTPS speed tests run only on explicit user action; local port inspection is strictly limited to RFC1918/loopback/link-local addresses.
