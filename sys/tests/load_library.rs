#![cfg(all(feature = "load-library", not(target_os = "macos")))]

use cef_dll_sys::*;

/// This is the only test in this file, because the loaded library is one per process.
#[test]
fn test_load_unload() {
    let library = get_cef_dir().expect("CEF not found").join(LIBRARY_NAME);

    unsafe {
        assert!(!is_library_loaded());
        unload_library().expect("unloading nothing failed");

        load_library(&library).expect("failed to load libcef");
        assert!(is_library_loaded());
        assert!(!cef_api_hash(CEF_API_VERSION_LAST, 0).is_null());
        assert_eq!(cef_api_version(), CEF_API_VERSION_LAST);

        unload_library().expect("failed to unload libcef");
        assert!(!is_library_loaded());

        // A library that was really unloaded starts over, so the API version is set again.
        load_library(&library).expect("failed to load libcef again");
        assert!(!cef_api_hash(CEF_API_VERSION_LAST, 0).is_null());
        assert_eq!(cef_api_version(), CEF_API_VERSION_LAST);
        unload_library().expect("failed to unload libcef again");
    }
}
