//! Loads libcef at run time on Linux and Windows. macOS has `cef_load_library` for this.
//!
//! With the `load-library` feature, the executable doesn't link to libcef. Every `cef_*`
//! function of this crate is then a small generated Rust function. It calls the real function
//! through a table of addresses, and [`load_library`] fills that table.

use std::{
    path::Path,
    sync::{Mutex, OnceLock},
};

pub use libloading::Error as LoadError;

/// The file name of libcef. It is in the folder that [`crate::get_cef_dir`] returns.
#[cfg(target_os = "windows")]
pub const LIBRARY_NAME: &str = "libcef.dll";

/// The file name of libcef. It is in the folder that [`crate::get_cef_dir`] returns.
#[cfg(not(target_os = "windows"))]
pub const LIBRARY_NAME: &str = "libcef.so";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod x86_64_unknown_linux_gnu;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use x86_64_unknown_linux_gnu::*;

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
mod aarch64_unknown_linux_gnu;
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub use aarch64_unknown_linux_gnu::*;

#[cfg(all(target_os = "linux", target_arch = "arm"))]
mod arm_unknown_linux_gnueabi;
#[cfg(all(target_os = "linux", target_arch = "arm"))]
pub use arm_unknown_linux_gnueabi::*;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod x86_64_pc_windows_msvc;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub use x86_64_pc_windows_msvc::*;

#[cfg(all(target_os = "windows", target_arch = "x86"))]
mod i686_pc_windows_msvc;
#[cfg(all(target_os = "windows", target_arch = "x86"))]
pub use i686_pc_windows_msvc::*;

#[cfg(all(target_os = "windows", target_arch = "aarch64"))]
mod aarch64_pc_windows_msvc;
#[cfg(all(target_os = "windows", target_arch = "aarch64"))]
pub use aarch64_pc_windows_msvc::*;

struct Loaded {
    functions: Functions,

    /// Keeps libcef loaded.
    _library: libloading::Library,
}

static LOADED: OnceLock<Loaded> = OnceLock::new();

/// Loads libcef from `path`, for example `<cef dir>/libcef.so`.
///
/// Call this once, before any other function of CEF. Do it in every process, so also in the
/// helper processes that CEF starts. It does nothing if libcef is already loaded.
///
/// It fails if the file can't be loaded, or if it lacks a function that the bindings know.
///
/// # Safety
/// Loading a library runs its start-up code. `path` must be a libcef of the version this crate
/// was built for.
pub unsafe fn load_library(path: &Path) -> Result<(), LoadError> {
    // Two threads must not load at the same time, and `OnceLock::get_or_try_init` isn't stable.
    static LOADING: Mutex<()> = Mutex::new(());
    let _guard = LOADING.lock().unwrap_or_else(|poison| poison.into_inner());

    if LOADED.get().is_none() {
        let library = open(path)?;
        let functions = Functions::load(&library)?;
        let _ = LOADED.set(Loaded {
            functions,
            _library: library,
        });
    }
    Ok(())
}

/// Did [`load_library`] already load libcef?
pub fn is_library_loaded() -> bool {
    LOADED.get().is_some()
}

#[cfg(target_os = "windows")]
unsafe fn open(path: &Path) -> Result<libloading::Library, LoadError> {
    use libloading::os::windows::{Library, LOAD_WITH_ALTERED_SEARCH_PATH};

    // libcef.dll needs other DLLs from its own folder. With this flag Windows looks there first.
    Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH).map(Into::into)
}

#[cfg(not(target_os = "windows"))]
unsafe fn open(path: &Path) -> Result<libloading::Library, LoadError> {
    use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

    // `RTLD_LOCAL` keeps libcef's names to itself. Chromium bundles its own copies of libraries
    // that the app may also use, and they must not get mixed up.
    Library::open(Some(path), RTLD_NOW | RTLD_LOCAL).map(Into::into)
}

#[inline]
fn functions() -> &'static Functions {
    match LOADED.get() {
        Some(loaded) => &loaded.functions,
        None => not_loaded(),
    }
}

/// The callers are `extern "C"`, so this panic aborts the process after it printed the message.
#[cold]
#[inline(never)]
fn not_loaded() -> ! {
    panic!("A CEF function was called before libcef was loaded. Call `load_library` first.")
}
