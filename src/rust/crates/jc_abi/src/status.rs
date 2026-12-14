//! Static human-readable status message lookup matching `src/native/core/status.cpp`.

use core::ffi::CStr;

use crate::types::{
    JC_ERROR_ABI_MISMATCH, JC_ERROR_BUFFER_TOO_SMALL, JC_ERROR_CANCELLED, JC_ERROR_INTERNAL,
    JC_ERROR_INVALID_ARGUMENT, JC_ERROR_IO_ERROR, JC_ERROR_PARTIAL_SUCCESS,
    JC_ERROR_PERMISSION_DENIED, JC_ERROR_UNSUPPORTED, JC_OK, JcStatus,
};

/// Return a static, null-terminated C string description matching `jc_status_to_string`.
pub const fn jc_status_to_cstr(status: JcStatus) -> &'static CStr {
    match status {
        JC_OK => c"Success",
        JC_ERROR_INVALID_ARGUMENT => c"Invalid argument or null pointer",
        JC_ERROR_UNSUPPORTED => c"Operation unsupported on this platform or configuration",
        JC_ERROR_PERMISSION_DENIED => c"Access or permission denied",
        JC_ERROR_CANCELLED => c"Operation was cancelled by user or timeout",
        JC_ERROR_PARTIAL_SUCCESS => c"Operation completed with partial failures",
        JC_ERROR_IO_ERROR => c"Input/output error",
        JC_ERROR_INTERNAL => c"Internal native core error",
        JC_ERROR_ABI_MISMATCH => c"ABI version mismatch between caller and native library",
        JC_ERROR_BUFFER_TOO_SMALL => c"Provided buffer size is too small",
        _ => c"Unknown status code",
    }
}
