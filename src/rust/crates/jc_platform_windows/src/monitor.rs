//! Windows system snapshot, hardware inventory, and dynamic PDH device telemetry.

use core::ffi::c_char;
use core::mem::{size_of, transmute};
use core::ptr;
use jc_abi::copy_cstr;
use jc_abi::types::*;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, FILETIME, HMODULE};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW, EnumDisplayDevicesW,
};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Performance::{
    PDH_FMT, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
    PDH_HQUERY, PDH_MORE_DATA,
};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::System::SystemInformation::{
    ComputerNameDnsHostname, GetComputerNameExW, GetLogicalProcessorInformationEx, GetSystemInfo,
    GlobalMemoryStatusEx, LOGICAL_PROCESSOR_RELATIONSHIP, MEMORYSTATUSEX,
    PROCESSOR_ARCHITECTURE_AMD64, PROCESSOR_ARCHITECTURE_ARM64, RelationProcessorCore, SYSTEM_INFO,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{PCSTR, PCWSTR, PWSTR};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

struct CpuSampleState {
    has_prev: bool,
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
}

static CPU_STATE: Mutex<CpuSampleState> = Mutex::new(CpuSampleState {
    has_prev: false,
    prev_idle: 0,
    prev_kernel: 0,
    prev_user: 0,
});

#[inline]
fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn wide_slice_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

unsafe fn wide_ptr_slice<'a>(ptr: *const u16) -> &'a [u16] {
    if ptr.is_null() {
        return &[];
    }
    let mut len = 0usize;
    // SAFETY: Caller provides null-terminated UTF-16 string pointer within PDH buffer.
    unsafe {
        while len < 512 && *ptr.add(len) != 0 {
            len += 1;
        }
        core::slice::from_raw_parts(ptr, len)
    }
}

#[inline]
fn wide_contains_ascii_ci(wide: &[u16], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || wide.len() < needle_lower.len() {
        return false;
    }
    wide.windows(needle_lower.len()).any(|w| {
        w.iter()
            .zip(needle_lower.iter())
            .all(|(&u, &b)| u <= 0x7F && (u as u8).to_ascii_lowercase() == b)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NetAdapterKind {
    Generic,
    Wifi,
    Ethernet,
}

fn classify_wide_nic(wide: &[u16]) -> NetAdapterKind {
    if wide_contains_ascii_ci(wide, b"wi-fi")
        || wide_contains_ascii_ci(wide, b"wifi")
        || wide_contains_ascii_ci(wide, b"wireless")
        || wide_contains_ascii_ci(wide, b"wlan")
    {
        NetAdapterKind::Wifi
    } else if wide_contains_ascii_ci(wide, b"ethernet")
        || wide_contains_ascii_ci(wide, b"gbe")
        || wide_contains_ascii_ci(wide, b"lan")
    {
        NetAdapterKind::Ethernet
    } else {
        NetAdapterKind::Generic
    }
}

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn read_hklm_string(subkey: &str, value_name: &str) -> String {
    let sub_w = to_wide_z(subkey);
    let val_w = to_wide_z(value_name);
    let mut hkey = HKEY::default();
    // SAFETY: Valid null-terminated registry path strings and KEY_READ | KEY_WOW64_64KEY view.
    let st = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub_w.as_ptr()),
            Some(0),
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if st != ERROR_SUCCESS {
        return String::new();
    }
    let mut buf = [0u16; 256];
    let mut bytes = (size_of::<[u16; 256]>()) as u32;
    let mut reg_type = REG_VALUE_TYPE::default();
    // SAFETY: Buffer fits up to 256 wide chars cleanly and handle is closed right after.
    let qst = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(val_w.as_ptr()),
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr().cast::<u8>()),
            Some(&mut bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if qst == ERROR_SUCCESS && (reg_type == REG_SZ || reg_type == REG_EXPAND_SZ) {
        buf[255] = 0;
        return wide_slice_to_string(&buf);
    }
    String::new()
}

fn detect_physical_cores() -> u32 {
    let mut len: u32 = 0;
    // SAFETY: Standard Win32 two-call pattern querying required byte size.
    match unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len) } {
        Ok(()) => return 0,
        Err(e) => {
            if len == 0 || (e.code().0 as u32 & 0xFFFF) != ERROR_INSUFFICIENT_BUFFER.0 {
                return 0;
            }
        }
    }

    let mut buf = vec![0u8; len as usize];
    let ptr = buf
        .as_mut_ptr()
        .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: `buf` is at least `len` bytes.
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(ptr), &mut len) }
        .is_err()
    {
        return 0;
    }

    let header_size = core::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
    let size_offset = core::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size);
    let mut cores: u32 = 0;
    let mut offset: usize = 0;
    while offset + header_size <= len as usize {
        // SAFETY: `offset + header_size <= len` guarantees `Relationship` and `Size` lie inside `buf`.
        let (rel, entry_size) = unsafe {
            let base = buf.as_ptr().add(offset);
            (
                ptr::read_unaligned(base.cast::<LOGICAL_PROCESSOR_RELATIONSHIP>()),
                ptr::read_unaligned(base.add(size_offset).cast::<u32>()) as usize,
            )
        };
        if entry_size < header_size || offset + entry_size > len as usize {
            break;
        }
        if rel == RelationProcessorCore {
            cores += 1;
        }
        offset += entry_size;
    }
    cores
}

fn cached_cpu_topology() -> (u32, u32) {
    static TOPO: OnceLock<(u32, u32)> = OnceLock::new();
    *TOPO.get_or_init(|| {
        let mut sys_info = SYSTEM_INFO::default();
        // SAFETY: Standard GetSystemInfo call into initialized struct.
        unsafe { GetSystemInfo(&mut sys_info) };
        (sys_info.dwNumberOfProcessors, detect_physical_cores())
    })
}

fn sample_cpu(out: &mut jc_system_snapshot_t, flags: &mut u64) {
    let (logical, physical) = cached_cpu_topology();
    out.logical_cpu_cores = logical;
    out.physical_cpu_cores = physical;
    *flags |= JC_SNAPSHOT_VALID_CPU_CORES;

    let (mut idle_ft, mut kernel_ft, mut user_ft) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: Output FILETIME pointers initialized cleanly.
    if unsafe { GetSystemTimes(Some(&mut idle_ft), Some(&mut kernel_ft), Some(&mut user_ft)) }
        .is_err()
    {
        return;
    }

    let mut curr_idle = filetime_to_u64(idle_ft);
    let mut curr_kernel = filetime_to_u64(kernel_ft);
    let mut curr_user = filetime_to_u64(user_ft);

    let Ok(mut state) = CPU_STATE.lock() else {
        return;
    };
    if !state.has_prev {
        state.prev_idle = curr_idle;
        state.prev_kernel = curr_kernel;
        state.prev_user = curr_user;
        state.has_prev = true;
        drop(state);
        std::thread::sleep(Duration::from_millis(25));
        if unsafe { GetSystemTimes(Some(&mut idle_ft), Some(&mut kernel_ft), Some(&mut user_ft)) }
            .is_err()
        {
            return;
        }
        curr_idle = filetime_to_u64(idle_ft);
        curr_kernel = filetime_to_u64(kernel_ft);
        curr_user = filetime_to_u64(user_ft);
        state = match CPU_STATE.lock() {
            Ok(s) => s,
            Err(_) => return,
        };
    }

    let delta_idle = curr_idle.saturating_sub(state.prev_idle);
    let delta_kernel = curr_kernel.saturating_sub(state.prev_kernel);
    let delta_user = curr_user.saturating_sub(state.prev_user);

    state.prev_idle = curr_idle;
    state.prev_kernel = curr_kernel;
    state.prev_user = curr_user;

    let total_sys = delta_kernel.saturating_add(delta_user);
    if total_sys > 0 && delta_idle <= total_sys {
        let busy = (total_sys - delta_idle) as f64;
        let usage = (busy * 100.0) / (total_sys as f64);
        out.cpu_usage_percent = usage.clamp(0.0, 100.0);
        *flags |= JC_SNAPSHOT_VALID_CPU_USAGE;
    }
}

fn sample_memory(out: &mut jc_system_snapshot_t, flags: &mut u64) {
    let mut mem_status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` initialized to exact struct size.
    if unsafe { GlobalMemoryStatusEx(&mut mem_status) }.is_ok() {
        out.memory_total_bytes = mem_status.ullTotalPhys;
        out.memory_available_bytes = mem_status.ullAvailPhys;
        out.memory_used_bytes = mem_status
            .ullTotalPhys
            .saturating_sub(mem_status.ullAvailPhys);
        *flags |= JC_SNAPSHOT_VALID_MEM_TOTAL
            | JC_SNAPSHOT_VALID_MEM_AVAILABLE
            | JC_SNAPSHOT_VALID_MEM_USED;

        if mem_status.ullTotalPageFile > mem_status.ullTotalPhys {
            out.swap_total_bytes = mem_status.ullTotalPageFile - mem_status.ullTotalPhys;
            let avail_swap = mem_status
                .ullAvailPageFile
                .saturating_sub(mem_status.ullAvailPhys);
            if out.swap_total_bytes >= avail_swap {
                out.swap_used_bytes = out.swap_total_bytes - avail_swap;
                *flags |= JC_SNAPSHOT_VALID_SWAP_TOTAL | JC_SNAPSHOT_VALID_SWAP_USED;
            }
        }
    }

    let mut perf_info = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    // SAFETY: `cb` initialized to exact struct size.
    if unsafe { GetPerformanceInfo(&mut perf_info, size_of::<PERFORMANCE_INFORMATION>() as u32) }
        .is_ok()
    {
        let page_size = perf_info.PageSize as u64;
        out.memory_cached_bytes = (perf_info.SystemCache as u64).saturating_mul(page_size);
        out.memory_committed_bytes = (perf_info.CommitTotal as u64).saturating_mul(page_size);
        out.memory_commit_limit_bytes = (perf_info.CommitLimit as u64).saturating_mul(page_size);
        out.process_count = perf_info.ProcessCount;
        out.thread_count = perf_info.ThreadCount;
        *flags |= JC_SNAPSHOT_VALID_MEM_CACHED
            | JC_SNAPSHOT_VALID_MEM_COMMITTED
            | JC_SNAPSHOT_VALID_MEM_COMMIT_LIMIT
            | JC_SNAPSHOT_VALID_PROCESS_COUNT
            | JC_SNAPSHOT_VALID_THREAD_COUNT;
    }
}

fn sample_disks(out: &mut jc_system_snapshot_t, flags: &mut u64) {
    let mut drive_buf = [0u16; 260];
    // SAFETY: Double-null-terminated multi-string populated cleanly within buffer.
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut drive_buf)) } as usize;
    let mut disk_idx = 0usize;

    if len > 0 && len < drive_buf.len() {
        let mut offset = 0usize;
        while offset < len && drive_buf[offset] != 0 && disk_idx < JC_MAX_SNAPSHOT_DISKS {
            let mut end = offset;
            while end < len && drive_buf[end] != 0 {
                end += 1;
            }
            let drive_ptr = PCWSTR(drive_buf[offset..].as_ptr());
            let dtype = unsafe { GetDriveTypeW(drive_ptr) };
            if dtype == DRIVE_FIXED || dtype == DRIVE_REMOVABLE {
                let (mut avail, mut total, mut free_total) = (0u64, 0u64, 0u64);
                // SAFETY: Valid drive root path pointer and aligned output integers.
                if unsafe {
                    GetDiskFreeSpaceExW(
                        drive_ptr,
                        Some(&mut avail),
                        Some(&mut total),
                        Some(&mut free_total),
                    )
                }
                .is_ok()
                {
                    let slice = &drive_buf[offset..end];
                    let mut mount_ascii = [0u8; 32];
                    let mut mlen = 0usize;
                    let mut all_ascii = true;
                    for &u in slice {
                        if u > 0x7F || mlen >= mount_ascii.len() {
                            all_ascii = false;
                            break;
                        }
                        mount_ascii[mlen] = u as u8;
                        mlen += 1;
                    }
                    out.disks[disk_idx] = jc_disk_info_t {
                        mount_point: [0; 32],
                        total_bytes: total,
                        free_bytes: free_total,
                        available_bytes: avail,
                    };
                    if all_ascii {
                        let mount_str = core::str::from_utf8(&mount_ascii[..mlen]).unwrap_or("");
                        copy_cstr(&mut out.disks[disk_idx].mount_point, mount_str);
                    } else {
                        let mount = String::from_utf16_lossy(slice);
                        copy_cstr(&mut out.disks[disk_idx].mount_point, &mount);
                    }
                    disk_idx += 1;
                }
            }
            offset = end + 1;
        }
    }

    out.disk_count = disk_idx as u32;
    if disk_idx > 0 {
        *flags |= JC_SNAPSHOT_VALID_PRIMARY_DISK;
    }
}

type PdhOpenQueryWFn = unsafe extern "system" fn(PCWSTR, usize, *mut PDH_HQUERY) -> u32;
type PdhAddEnglishCounterWFn =
    unsafe extern "system" fn(PDH_HQUERY, PCWSTR, usize, *mut PDH_HCOUNTER) -> u32;
type PdhCollectQueryDataFn = unsafe extern "system" fn(PDH_HQUERY) -> u32;
type PdhGetFormattedCounterValueFn =
    unsafe extern "system" fn(PDH_HCOUNTER, PDH_FMT, *mut u32, *mut PDH_FMT_COUNTERVALUE) -> u32;
type PdhGetFormattedCounterArrayWFn = unsafe extern "system" fn(
    PDH_HCOUNTER,
    PDH_FMT,
    *mut u32,
    *mut u32,
    *mut PDH_FMT_COUNTERVALUE_ITEM_W,
) -> u32;

struct PdhTelemetryState {
    initialized: bool,
    ready: bool,
    _module: Option<HMODULE>,
    open_query: Option<PdhOpenQueryWFn>,
    add_counter: Option<PdhAddEnglishCounterWFn>,
    collect: Option<PdhCollectQueryDataFn>,
    get_val: Option<PdhGetFormattedCounterValueFn>,
    get_arr: Option<PdhGetFormattedCounterArrayWFn>,
    query: PDH_HQUERY,
    disk_read: PDH_HCOUNTER,
    disk_write: PDH_HCOUNTER,
    net_sent: PDH_HCOUNTER,
    net_recv: PDH_HCOUNTER,
    gpu_3d: PDH_HCOUNTER,
    thermal_temp: PDH_HCOUNTER,
    scratch_items: Vec<PDH_FMT_COUNTERVALUE_ITEM_W>,
}

// SAFETY: Access is serialized inside Mutex<PdhTelemetryState>; PDH handles can be used from
// any thread when protected by a lock.
unsafe impl Send for PdhTelemetryState {}

impl PdhTelemetryState {
    fn new() -> Self {
        Self {
            initialized: false,
            ready: false,
            _module: None,
            open_query: None,
            add_counter: None,
            collect: None,
            get_val: None,
            get_arr: None,
            query: PDH_HQUERY::default(),
            disk_read: PDH_HCOUNTER::default(),
            disk_write: PDH_HCOUNTER::default(),
            net_sent: PDH_HCOUNTER::default(),
            net_recv: PDH_HCOUNTER::default(),
            gpu_3d: PDH_HCOUNTER::default(),
            thermal_temp: PDH_HCOUNTER::default(),
            scratch_items: vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); 64],
        }
    }

    fn ensure_init(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        let mod_w = to_wide_z("pdh.dll");
        // SAFETY: Null-terminated UTF-16 DLL name; loaded once for process telemetry session.
        let Ok(module) = (unsafe { LoadLibraryW(PCWSTR(mod_w.as_ptr())) }) else {
            return;
        };
        self._module = Some(module);

        unsafe {
            self.open_query = GetProcAddress(module, PCSTR(c"PdhOpenQueryW".as_ptr().cast::<u8>()))
                .map(|p| transmute::<unsafe extern "system" fn() -> isize, PdhOpenQueryWFn>(p));
            self.add_counter = GetProcAddress(
                module,
                PCSTR(c"PdhAddEnglishCounterW".as_ptr().cast::<u8>()),
            )
            .map(|p| transmute(p));
            self.collect =
                GetProcAddress(module, PCSTR(c"PdhCollectQueryData".as_ptr().cast::<u8>()))
                    .map(|p| transmute(p));
            self.get_val = GetProcAddress(
                module,
                PCSTR(c"PdhGetFormattedCounterValue".as_ptr().cast::<u8>()),
            )
            .map(|p| transmute(p));
            self.get_arr = GetProcAddress(
                module,
                PCSTR(c"PdhGetFormattedCounterArrayW".as_ptr().cast::<u8>()),
            )
            .map(|p| transmute(p));
        }

        let (Some(open_q), Some(add_c), Some(collect)) =
            (self.open_query, self.add_counter, self.collect)
        else {
            return;
        };
        if self.get_val.is_none() || self.get_arr.is_none() {
            return;
        }
        if unsafe { open_q(PCWSTR::null(), 0, &mut self.query) } != ERROR_SUCCESS.0 {
            return;
        }

        unsafe {
            let add = |path: &str, dst: &mut PDH_HCOUNTER| {
                let pw = to_wide_z(path);
                let _ = add_c(self.query, PCWSTR(pw.as_ptr()), 0, dst);
            };
            add(
                r"\PhysicalDisk(_Total)\Disk Read Bytes/sec",
                &mut self.disk_read,
            );
            add(
                r"\PhysicalDisk(_Total)\Disk Write Bytes/sec",
                &mut self.disk_write,
            );
            add(r"\Network Interface(*)\Bytes Sent/sec", &mut self.net_sent);
            add(
                r"\Network Interface(*)\Bytes Received/sec",
                &mut self.net_recv,
            );
            add(
                r"\GPU Engine(*engtype_3D)\Utilization Percentage",
                &mut self.gpu_3d,
            );
            add(
                r"\Thermal Zone Information(*)\Temperature",
                &mut self.thermal_temp,
            );
            let _ = collect(self.query);
        }
        std::thread::sleep(Duration::from_millis(25));
        self.ready = true;
    }

    fn read_scalar_double(&self, c: PDH_HCOUNTER) -> Option<f64> {
        let get_val = self.get_val?;
        if c.0.is_null() {
            return None;
        }
        let mut v = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: Valid counter handle and initialized PDH_FMT_COUNTERVALUE struct.
        let st = unsafe { get_val(c, PDH_FMT_DOUBLE, ptr::null_mut(), &mut v) };
        if st == ERROR_SUCCESS.0 && v.CStatus == ERROR_SUCCESS.0 {
            Some(unsafe { v.Anonymous.doubleValue })
        } else {
            None
        }
    }

    fn with_array_items<F>(&mut self, c: PDH_HCOUNTER, mut f: F)
    where
        F: FnMut(&[PDH_FMT_COUNTERVALUE_ITEM_W]),
    {
        let Some(get_arr) = self.get_arr else {
            return;
        };
        if c.0.is_null() {
            return;
        }
        let elem_sz = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if self.scratch_items.len() < 64 {
            self.scratch_items
                .resize(64, PDH_FMT_COUNTERVALUE_ITEM_W::default());
        }

        let mut item_cnt: u32 = 0;
        let mut buf_sz = (self.scratch_items.len() * elem_sz) as u32;
        // Fast path: reuse persistent `scratch_items` capacity in one PDH call whenever it fits.
        let mut st = unsafe {
            get_arr(
                c,
                PDH_FMT_DOUBLE,
                &mut buf_sz,
                &mut item_cnt,
                self.scratch_items.as_mut_ptr(),
            )
        };

        if st == PDH_MORE_DATA && buf_sz > 0 {
            let cap = (buf_sz as usize)
                .div_ceil(elem_sz)
                .max(self.scratch_items.len());
            self.scratch_items
                .resize(cap, PDH_FMT_COUNTERVALUE_ITEM_W::default());
            item_cnt = 0;
            buf_sz = (self.scratch_items.len() * elem_sz) as u32;
            st = unsafe {
                get_arr(
                    c,
                    PDH_FMT_DOUBLE,
                    &mut buf_sz,
                    &mut item_cnt,
                    self.scratch_items.as_mut_ptr(),
                )
            };
        }

        if st != ERROR_SUCCESS.0 || item_cnt == 0 {
            return;
        }
        let n = (item_cnt as usize).min(self.scratch_items.len());
        f(&self.scratch_items[..n]);
    }

    fn sum_network_counter(&mut self, c: PDH_HCOUNTER) -> Option<(f64, NetAdapterKind)> {
        let mut total = 0.0f64;
        let mut top_val = -1.0f64;
        let mut top_kind = NetAdapterKind::Generic;
        let mut any = false;

        self.with_array_items(c, |items| {
            for item in items {
                if item.FmtValue.CStatus != ERROR_SUCCESS.0 {
                    continue;
                }
                let name_w = unsafe { wide_ptr_slice(item.szName.0) };
                if wide_contains_ascii_ci(name_w, b"loopback") {
                    continue;
                }
                let clamped = unsafe { item.FmtValue.Anonymous.doubleValue }.max(0.0);
                total += clamped;
                any = true;
                if clamped > top_val {
                    top_val = clamped;
                    top_kind = classify_wide_nic(name_w);
                }
            }
        });
        if any { Some((total, top_kind)) } else { None }
    }

    fn sum_array_values(&mut self, c: PDH_HCOUNTER) -> Option<f64> {
        let mut total = 0.0f64;
        let mut any = false;
        self.with_array_items(c, |items| {
            for item in items {
                if item.FmtValue.CStatus != ERROR_SUCCESS.0 {
                    continue;
                }
                total += unsafe { item.FmtValue.Anonymous.doubleValue }.max(0.0);
                any = true;
            }
        });
        if any { Some(total) } else { None }
    }
}

static PDH_STATE: OnceLock<Mutex<PdhTelemetryState>> = OnceLock::new();

fn pdh_mutex() -> &'static Mutex<PdhTelemetryState> {
    PDH_STATE.get_or_init(|| Mutex::new(PdhTelemetryState::new()))
}

/// Capture real-time CPU, RAM, commit/pagefile, process/thread, and disk usage snapshot.
pub fn capture_system_snapshot(out: &mut jc_system_snapshot_t) -> bool {
    out.timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let mut flags = JC_SNAPSHOT_VALID_NONE;
    sample_cpu(out, &mut flags);
    sample_memory(out, &mut flags);
    sample_disks(out, &mut flags);
    out.validity_flags = flags;
    true
}

struct StaticHardwareCache {
    cpu_physical_cores: u32,
    cpu_logical_threads: u32,
    device_name: [c_char; 128],
    cpu_name: [c_char; 128],
    gpu_name: [c_char; 128],
    os_display: [c_char; 128],
}

static STATIC_HARDWARE_CACHE: OnceLock<StaticHardwareCache> = OnceLock::new();

fn build_static_hardware_cache() -> StaticHardwareCache {
    let mut cache = StaticHardwareCache {
        cpu_physical_cores: 0,
        cpu_logical_threads: 0,
        device_name: [0; 128],
        cpu_name: [0; 128],
        gpu_name: [0; 128],
        os_display: [0; 128],
    };

    let (logical_cores, _) = cached_cpu_topology();
    cache.cpu_logical_threads = logical_cores;
    cache.cpu_physical_cores = cached_cpu_topology().1;

    let mut host_buf = [0u16; 128];
    let mut host_len = host_buf.len() as u32;
    let host = if unsafe {
        GetComputerNameExW(
            ComputerNameDnsHostname,
            Some(PWSTR(host_buf.as_mut_ptr())),
            &mut host_len,
        )
    }
    .is_ok()
    {
        let h = wide_slice_to_string(&host_buf);
        if h.is_empty() {
            "Windows-PC".to_string()
        } else {
            h
        }
    } else {
        "Windows-PC".to_string()
    };

    let mut model = read_hklm_string(r"HARDWARE\DESCRIPTION\System\BIOS", "SystemProductName");
    if model.is_empty() || model == "System Product Name" || model == "To Be Filled By O.E.M." {
        model = read_hklm_string(r"HARDWARE\DESCRIPTION\System\BIOS", "SystemFamily");
    }
    let dev_display = if model.is_empty() {
        host
    } else {
        format!("{host} \u{00B7} {model}")
    };
    copy_cstr(&mut cache.device_name, &dev_display);

    let cpu_brand = read_hklm_string(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    );
    copy_cstr(
        &mut cache.cpu_name,
        if cpu_brand.is_empty() {
            "x64 Processor"
        } else {
            &cpu_brand
        },
    );

    let mut gpu = String::new();
    let mut i = 0u32;
    loop {
        let mut dd = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0) }.as_bool() {
            break;
        }
        i += 1;
        if (dd.StateFlags.0 & DISPLAY_DEVICE_MIRRORING_DRIVER.0) != 0 {
            continue;
        }
        let name = wide_slice_to_string(&dd.DeviceString);
        if !name.is_empty() && !name.contains("Microsoft Basic Render") {
            gpu = format!("GPU0 \u{00B7} {name}");
            break;
        }
    }
    copy_cstr(&mut cache.gpu_name, &gpu);

    let mut prod = read_hklm_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    );
    let build_s = read_hklm_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    );
    if let Ok(build_num) = build_s.parse::<u32>()
        && build_num >= 22000
        && prod.contains("Windows 10")
    {
        prod = prod.replacen("Windows 10", "Windows 11", 1);
    }
    if prod.is_empty() {
        prod = "Windows".to_string();
    }
    let mut sys_info = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut sys_info) };
    let arch = unsafe { sys_info.Anonymous.Anonymous.wProcessorArchitecture };
    let arch_str = if arch == PROCESSOR_ARCHITECTURE_ARM64 {
        "ARM64"
    } else if arch == PROCESSOR_ARCHITECTURE_AMD64 {
        "x64"
    } else {
        "x86"
    };
    copy_cstr(
        &mut cache.os_display,
        &format!("{prod} \u{00B7} {arch_str}"),
    );
    cache
}

/// Capture host hardware inventory (Device, CPU, RAM, GPU, OS).
pub fn capture_hardware_info(out: &mut jc_hardware_info_t) -> bool {
    let saved_size = out.struct_size;
    let saved_abi = out.abi_version;
    // SAFETY: Plain #[repr(C)] zeroable struct; preserving caller header fields immediately.
    *out = unsafe { core::mem::zeroed() };
    out.struct_size = saved_size;
    out.abi_version = saved_abi;

    let cached = STATIC_HARDWARE_CACHE.get_or_init(build_static_hardware_cache);
    out.cpu_logical_threads = cached.cpu_logical_threads;
    out.cpu_physical_cores = cached.cpu_physical_cores;
    out.device_name = cached.device_name;
    out.cpu_name = cached.cpu_name;
    out.gpu_name = cached.gpu_name;
    out.os_display = cached.os_display;

    let mut mem_st = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem_st) }.is_ok() {
        out.total_memory_bytes = mem_st.ullTotalPhys;
    }
    true
}

/// Capture GPU usage, ACPI thermal temperature, and Disk/Network I/O rates via PDH.
pub fn capture_device_telemetry(out: &mut jc_device_telemetry_t) -> bool {
    let saved_size = out.struct_size;
    let saved_abi = out.abi_version;
    // SAFETY: Plain #[repr(C)] zeroable struct; restoring header sizes immediately.
    *out = unsafe { core::mem::zeroed() };
    out.struct_size = saved_size;
    out.abi_version = saved_abi;
    copy_cstr(&mut out.net_adapter_label, "Network");

    let Ok(mut pdh) = pdh_mutex().lock() else {
        return true;
    };
    pdh.ensure_init();
    let Some(collect) = pdh.collect else {
        return true;
    };
    if !pdh.ready || unsafe { collect(pdh.query) } != ERROR_SUCCESS.0 {
        return true;
    }

    let mut flags = JC_TELEM_VALID_NONE;

    if let (Some(read_bps), Some(write_bps)) = (
        pdh.read_scalar_double(pdh.disk_read),
        pdh.read_scalar_double(pdh.disk_write),
    ) {
        out.disk_read_bps = read_bps.max(0.0) as u64;
        out.disk_write_bps = write_bps.max(0.0) as u64;
        flags |= JC_TELEM_VALID_DISK_IO;
    }

    let (net_sent_h, net_recv_h, gpu_3d_h, thermal_h) =
        (pdh.net_sent, pdh.net_recv, pdh.gpu_3d, pdh.thermal_temp);
    let mut net_kind = NetAdapterKind::Generic;
    let up = pdh.sum_network_counter(net_sent_h);
    let down = pdh.sum_network_counter(net_recv_h);
    if up.is_some() || down.is_some() {
        if let Some((v, kind)) = up {
            out.net_upload_bps = v.max(0.0) as u64;
            net_kind = kind;
        }
        if let Some((v, kind)) = down {
            out.net_download_bps = v.max(0.0) as u64;
            net_kind = kind;
        }
        flags |= JC_TELEM_VALID_NET_IO;
        match net_kind {
            NetAdapterKind::Wifi => copy_cstr(&mut out.net_adapter_label, "Wi-Fi"),
            NetAdapterKind::Ethernet => copy_cstr(&mut out.net_adapter_label, "Ethernet"),
            NetAdapterKind::Generic => {}
        }
    }

    if let Some(gpu_pct) = pdh.sum_array_values(gpu_3d_h) {
        out.gpu_usage_percent = gpu_pct.clamp(0.0, 100.0);
        flags |= JC_TELEM_VALID_GPU;
    }

    let mut max_c = -999.0f64;
    pdh.with_array_items(thermal_h, |items| {
        for item in items {
            if item.FmtValue.CStatus != ERROR_SUCCESS.0 {
                continue;
            }
            let raw_val = unsafe { item.FmtValue.Anonymous.doubleValue };
            let celsius = if raw_val > 200.0 {
                raw_val - 273.15
            } else {
                raw_val
            };
            if celsius > 1.0 && celsius < 150.0 && celsius > max_c {
                max_c = celsius;
            }
        }
    });
    if max_c > 1.0 {
        out.cpu_temp_celsius = max_c;
        flags |= JC_TELEM_VALID_CPU_TEMP;
    }

    out.validity_flags = flags;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_nic_classification_and_loopback_filter_avoid_allocations() {
        let wifi: Vec<u16> = "Intel(R) Wi-Fi 6E AX211 160MHz".encode_utf16().collect();
        let eth: Vec<u16> = "Realtek PCIe GbE Family Controller"
            .encode_utf16()
            .collect();
        let lo: Vec<u16> = "Software Loopback Interface 1".encode_utf16().collect();
        let other: Vec<u16> = "USB-C Virtual Adapter".encode_utf16().collect();

        assert!(wide_contains_ascii_ci(&lo, b"loopback"));
        assert!(!wide_contains_ascii_ci(&wifi, b"loopback"));
        assert_eq!(classify_wide_nic(&wifi) as u8, NetAdapterKind::Wifi as u8);
        assert_eq!(
            classify_wide_nic(&eth) as u8,
            NetAdapterKind::Ethernet as u8
        );
        assert_eq!(
            classify_wide_nic(&other) as u8,
            NetAdapterKind::Generic as u8
        );
    }
}
