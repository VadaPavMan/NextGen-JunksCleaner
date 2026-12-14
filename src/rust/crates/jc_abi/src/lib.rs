//! Binary C ABI definitions, fixed-width contracts, and safe FFI marshaling helpers
//! matching `src/native/include/junkscleaner/{jc_types.h,jc_version.h,jc_api.h}`.

pub mod disk_model;
pub mod ffi;
pub mod network_model;
pub mod status;
pub mod types;

pub use ffi::{
    alloc_c_array, cancel_requested, copy_cstr, cstr_to_str, ffi_guard, free_c_array, free_c_boxed,
    into_raw_box, with_in_struct, with_out_struct, with_out_struct_versioned,
};
pub use network_model::*;
pub use status::jc_status_to_cstr;
pub use types::*;
