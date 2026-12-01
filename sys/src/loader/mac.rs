//! Rust versions of the functions that CEF's C++ wrapper has on macOS. This crate doesn't build
//! the wrapper, so these take its place, and code that calls them doesn't have to change.
//!
//! They follow `libcef_dll_dylib.cc`, `cef_scoped_library_loader_mac.mm` and
//! `cef_scoped_sandbox_context_mac.mm` in CEF's `libcef_dll/wrapper`.

use std::{
    ffi::{CStr, OsStr},
    os::{
        raw::{c_char, c_int, c_void},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    ptr,
};

use super::{is_library_loaded, load_library, open, take_library};

/// Where the framework is in an app bundle, from the folder of the main executable.
const PATH_FROM_MAIN_EXE: &str = "../Frameworks";

/// Where the framework is in an app bundle, from the folder of a helper's executable.
const PATH_FROM_HELPER_EXE: &str = "../../..";

/// The sandbox library, as a path inside the framework.
const SANDBOX_LIBRARY: &str =
    "Chromium Embedded Framework.framework/Libraries/libcef_sandbox.dylib";

/// Loads the CEF framework from `path`, which is the binary inside the framework. Returns 1 if
/// that worked, and 0 if not, or if it is already loaded.
///
/// # Safety
/// `path` must be null or a C string. See also [`load_library`].
pub unsafe extern "C" fn cef_load_library(path: *const c_char) -> c_int {
    if is_library_loaded() {
        return 0;
    }
    if path.is_null() {
        eprintln!("cef_load_library: Invalid path argument");
        return 0;
    }
    let path = OsStr::from_bytes(CStr::from_ptr(path).to_bytes());
    match load_library(Path::new(path)) {
        Ok(()) => 1,
        Err(err) => {
            eprintln!("cef_load_library: {err}");
            0
        }
    }
}

/// Unloads the CEF framework. Returns 1 if that worked, and 0 if not, or if it isn't loaded.
///
/// Call it right before the process exits, after `cef_shutdown`.
///
/// # Safety
/// No thread may be inside a function of CEF, and nothing that came from CEF may be used
/// afterwards.
pub unsafe extern "C" fn cef_unload_library() -> c_int {
    let Some(library) = take_library() else {
        return 0;
    };
    match library.close() {
        Ok(()) => 1,
        Err(err) => {
            eprintln!("cef_unload_library: {err}");
            0
        }
    }
}

/// The folder of this executable.
fn exe_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_owned())
}

/// The framework's binary in the app bundle of the executable in `exe_dir`.
fn framework_path(exe_dir: &Path, helper: bool) -> PathBuf {
    let from_exe = if helper {
        PATH_FROM_HELPER_EXE
    } else {
        PATH_FROM_MAIN_EXE
    };
    exe_dir.join(from_exe).join(crate::FRAMEWORK_PATH)
}

/// Loads the CEF framework from its place in the app bundle of this executable. Pass 1 as
/// `helper` in a helper process, and 0 in the main process.
///
/// Returns a handle, or null if it failed. Pass the handle to
/// [`cef_scoped_library_loader_free`] right before the process exits.
///
/// # Safety
/// See [`load_library`].
pub unsafe extern "C" fn cef_scoped_library_loader_create(helper: c_int) -> *mut c_void {
    let Some(exe_dir) = exe_dir() else {
        eprintln!("App does not have the expected bundle structure.");
        return ptr::null_mut();
    };
    if is_library_loaded() {
        eprintln!("Failed to load the CEF framework.");
        return ptr::null_mut();
    }
    if let Err(err) = load_library(&framework_path(&exe_dir, helper != 0)) {
        eprintln!("Failed to load the CEF framework: {err}");
        return ptr::null_mut();
    }
    // There is one CEF library per process, so the handle has nothing to carry. It only has to
    // be something other than null.
    ptr::NonNull::<c_void>::dangling().as_ptr()
}

/// Unloads the framework that [`cef_scoped_library_loader_create`] loaded.
///
/// # Safety
/// `loader` must be null or a handle from [`cef_scoped_library_loader_create`]. See also
/// [`cef_unload_library`].
pub unsafe extern "C" fn cef_scoped_library_loader_free(loader: *mut c_void) {
    if !loader.is_null() {
        cef_unload_library();
    }
}

/// What [`cef_scoped_sandbox_initialize`] returns a pointer to.
struct ScopedSandbox {
    library: libloading::Library,

    /// What `cef_sandbox_initialize` in the sandbox library returned.
    context: *mut c_void,
}

/// Starts the sandbox for this process, which must be a helper in an app bundle. It loads
/// `libcef_sandbox.dylib` from the framework for that. `argc` and `argv` are the arguments of
/// `main`.
///
/// Returns a handle, or null if it failed. Pass the handle to [`cef_scoped_sandbox_destroy`]
/// right before the process exits.
///
/// # Safety
/// `argv` must point to `argc` C strings.
pub unsafe extern "C" fn cef_scoped_sandbox_initialize(
    argc: c_int,
    argv: *mut *mut c_char,
) -> *mut c_void {
    let Some(exe_dir) = exe_dir() else {
        eprintln!("App does not have the expected bundle structure.");
        return ptr::null_mut();
    };
    let path = exe_dir.join(PATH_FROM_HELPER_EXE).join(SANDBOX_LIBRARY);
    let library = match open(&path) {
        Ok(library) => library,
        Err(err) => {
            eprintln!("{err}");
            return ptr::null_mut();
        }
    };
    type Initialize = unsafe extern "C" fn(c_int, *mut *mut c_char) -> *mut c_void;
    let context = match library.get::<Initialize>(b"cef_sandbox_initialize\0") {
        Ok(initialize) => initialize(argc, argv),
        Err(err) => {
            eprintln!("{err}");
            return ptr::null_mut();
        }
    };
    if context.is_null() {
        return ptr::null_mut();
    }
    Box::into_raw(Box::new(ScopedSandbox { library, context })).cast()
}

/// Ends the sandbox that [`cef_scoped_sandbox_initialize`] started, and unloads the sandbox
/// library.
///
/// # Safety
/// `sandbox_context` must be null or a handle from [`cef_scoped_sandbox_initialize`], and must
/// not be used again.
pub unsafe extern "C" fn cef_scoped_sandbox_destroy(sandbox_context: *mut c_void) {
    if sandbox_context.is_null() {
        return;
    }
    let sandbox = Box::from_raw(sandbox_context.cast::<ScopedSandbox>());
    type Destroy = unsafe extern "C" fn(*mut c_void);
    match sandbox.library.get::<Destroy>(b"cef_sandbox_destroy\0") {
        Ok(destroy) => destroy(sandbox.context),
        Err(err) => eprintln!("{err}"),
    }
    // Dropping `sandbox` unloads the library.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths_in_the_bundle() {
        let main = Path::new("/Applications/App.app/Contents/MacOS");
        assert_eq!(
            framework_path(main, false),
            Path::new("/Applications/App.app/Contents/MacOS/../Frameworks")
                .join(crate::FRAMEWORK_PATH)
        );
        let helper =
            Path::new("/Applications/App.app/Contents/Frameworks/App Helper.app/Contents/MacOS");
        assert_eq!(
            framework_path(helper, true),
            helper.join("../../..").join(crate::FRAMEWORK_PATH)
        );
    }

    /// The sandbox library is where we look for it, and has the two functions that we call.
    #[test]
    fn test_sandbox_library() {
        let cef_dir = crate::get_cef_dir().expect("CEF not found");
        unsafe {
            let library = open(&cef_dir.join(SANDBOX_LIBRARY)).expect("no sandbox library");
            library
                .get::<unsafe extern "C" fn()>(b"cef_sandbox_initialize\0")
                .expect("no cef_sandbox_initialize");
            library
                .get::<unsafe extern "C" fn()>(b"cef_sandbox_destroy\0")
                .expect("no cef_sandbox_destroy");
        }
    }
}
