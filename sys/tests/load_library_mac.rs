#![cfg(target_os = "macos")]

use cef_dll_sys::*;
use std::{ffi::CString, os::unix::ffi::OsStrExt};

/// This is the only test in this file, because the loaded library is one per process.
#[test]
fn test_load_unload() {
    let library = get_cef_dir().expect("CEF not found").join(LIBRARY_NAME);
    let library = CString::new(library.as_os_str().as_bytes()).expect("invalid path");

    unsafe {
        assert!(!is_library_loaded());
        assert_eq!(cef_unload_library(), 0);

        assert_eq!(cef_load_library(library.as_ptr()), 1);
        assert!(is_library_loaded());
        assert!(!cef_api_hash(CEF_API_VERSION_LAST, 0).is_null());
        assert_eq!(cef_api_version(), CEF_API_VERSION_LAST);
        // It is already loaded.
        assert_eq!(cef_load_library(library.as_ptr()), 0);

        assert_eq!(cef_unload_library(), 1);
        assert!(!is_library_loaded());

        assert_eq!(cef_load_library(library.as_ptr()), 1);
        assert!(!cef_api_hash(CEF_API_VERSION_LAST, 0).is_null());
        assert_eq!(cef_unload_library(), 1);
    }
}
