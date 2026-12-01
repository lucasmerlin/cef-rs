//! Loads libcef at run time.
//!
//! On macOS, and with the `load-library` feature on Linux and Windows, the executable doesn't
//! link to libcef. Every `cef_*` function of this crate is then a small generated Rust function.
//! It calls the real function through a table of addresses, and [`load_library`] fills that
//! table.
//!
//! CEF's C++ wrapper does the same thing on macOS, with `cef_load_library`. This crate used to
//! build the wrapper for that. `mac.rs` has Rust versions of the wrapper's functions, so code
//! that calls them still works.

use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    path::{Path, PathBuf},
    ptr,
    sync::{
        atomic::{AtomicPtr, Ordering},
        Mutex,
    },
};

/// The file name of libcef. It is in the folder that [`crate::get_cef_dir`] returns.
#[cfg(target_os = "windows")]
pub const LIBRARY_NAME: &str = "libcef.dll";

/// The file name of libcef. It is in the folder that [`crate::get_cef_dir`] returns.
#[cfg(target_os = "linux")]
pub const LIBRARY_NAME: &str = "libcef.so";

/// The path of the CEF library inside the folder that [`crate::get_cef_dir`] returns.
#[cfg(target_os = "macos")]
pub const LIBRARY_NAME: &str = crate::FRAMEWORK_PATH;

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

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod x86_64_apple_darwin;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
pub use x86_64_apple_darwin::*;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod aarch64_apple_darwin;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use aarch64_apple_darwin::*;

#[cfg(target_os = "macos")]
mod mac;
// By name, so that they win over the linked functions of the same name in the bindings.
#[cfg(target_os = "macos")]
pub use mac::{
    cef_load_library, cef_scoped_library_loader_create, cef_scoped_library_loader_free,
    cef_scoped_sandbox_destroy, cef_scoped_sandbox_initialize, cef_unload_library,
};

/// Why [`load_library`] failed.
#[derive(Debug)]
pub enum LoadError {
    /// The library at `path` could not be loaded.
    Library {
        path: PathBuf,
        source: Box<dyn Error + Send + Sync>,
    },

    /// The library has no function called `name`. It is probably not the version of CEF that
    /// this crate was built for.
    Function {
        name: &'static str,
        source: Box<dyn Error + Send + Sync>,
    },
}

impl Display for LoadError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let source = match self {
            Self::Library { path, source } => {
                write!(f, "cannot load library {}: {source}", path.display())?;
                source
            }
            Self::Function { name, source } => {
                write!(f, "the CEF library has no function {name}: {source}")?;
                source
            }
        };
        // `libloading` keeps the reason that the system gave in the error's source.
        match source.source() {
            Some(reason) => write!(f, ": {reason}"),
            None => Ok(()),
        }
    }
}

impl Error for LoadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Library { source, .. } | Self::Function { source, .. } => Some(source.as_ref()),
        }
    }
}

struct Loaded {
    functions: Functions,

    /// Keeps libcef loaded.
    _library: libloading::Library,
}

/// The loaded library, or null. [`load_library`] leaks a box into it.
///
/// It isn't a `OnceLock`, because `cef_unload_library` on macOS takes the box back.
static LOADED: AtomicPtr<Loaded> = AtomicPtr::new(ptr::null_mut());

/// Only one thread loads or unloads at a time.
static LOADING: Mutex<()> = Mutex::new(());

/// Loads libcef from `path`, for example `<cef dir>/libcef.so`. On macOS this is the binary
/// inside the framework.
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
    let _guard = LOADING.lock().unwrap_or_else(|poison| poison.into_inner());

    if LOADED.load(Ordering::Acquire).is_null() {
        let library = open(path)?;
        let functions = Functions::load(&library)?;
        let loaded = Box::new(Loaded {
            functions,
            _library: library,
        });
        LOADED.store(Box::into_raw(loaded), Ordering::Release);
    }
    Ok(())
}

/// Forgets the loaded library and returns it, so that the caller can unload it. `None` if no
/// library is loaded.
///
/// # Safety
/// No thread may be inside a function of CEF, and nothing that came from CEF may be used
/// afterwards.
#[cfg(target_os = "macos")]
unsafe fn take_library() -> Option<libloading::Library> {
    let _guard = LOADING.lock().unwrap_or_else(|poison| poison.into_inner());

    let loaded = LOADED.swap(ptr::null_mut(), Ordering::AcqRel);
    if loaded.is_null() {
        return None;
    }
    let Loaded { _library, .. } = *Box::from_raw(loaded);
    Some(_library)
}

/// Did [`load_library`] load libcef, and is it still loaded?
pub fn is_library_loaded() -> bool {
    !LOADED.load(Ordering::Acquire).is_null()
}

unsafe fn open(path: &Path) -> Result<libloading::Library, LoadError> {
    let library = cfg_select! {
        target_os = "windows" => {{
            use libloading::os::windows::{Library, LOAD_WITH_ALTERED_SEARCH_PATH};

            // libcef.dll needs other DLLs from its own folder. With this flag Windows looks
            // there first. The flag only works with an absolute path.
            let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
            Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH)
        }}
        target_os = "macos" => {{
            use libloading::os::unix::{Library, RTLD_LAZY, RTLD_LOCAL};

            // Look up names in this library only, and not in the ones that it loads.
            const RTLD_FIRST: std::os::raw::c_int = 0x100;

            // These are the flags of `cef_load_library` in CEF's C++ wrapper.
            Library::open(Some(path), RTLD_LAZY | RTLD_LOCAL | RTLD_FIRST)
        }}
        _ => {{
            use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

            // `RTLD_LOCAL` is what CEF's own loader uses on macOS. It keeps the names in
            // libcef out of the way of other libraries.
            Library::open(Some(path), RTLD_NOW | RTLD_LOCAL)
        }}
    };

    library
        .map(libloading::Library::from)
        .map_err(|source| LoadError::Library {
            path: path.to_owned(),
            source: Box::new(source),
        })
}

/// Looks up the function `name` in `library`. `name` ends with a NUL byte, which the lookup
/// needs.
unsafe fn function<T: Copy>(
    library: &libloading::Library,
    name: &'static str,
) -> Result<T, LoadError> {
    match library.get::<T>(name.as_bytes()) {
        Ok(function) => Ok(*function),
        Err(source) => Err(LoadError::Function {
            name: name.trim_end_matches('\0'),
            source: Box::new(source),
        }),
    }
}

#[inline]
fn functions() -> &'static Functions {
    let loaded = LOADED.load(Ordering::Acquire);
    if loaded.is_null() {
        not_loaded();
    }
    // Only `cef_unload_library` on macOS frees this, and nothing may call into CEF once it runs.
    unsafe { &(*loaded).functions }
}

/// The callers are `extern "C"`, so this panic aborts the process after it printed the message.
#[cold]
#[inline(never)]
fn not_loaded() -> ! {
    panic!("A CEF function was called before libcef was loaded. Call `load_library` first.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_missing_library() {
        let path = Path::new("no-such-folder").join(LIBRARY_NAME);
        let error = unsafe { open(&path) }.expect_err("loaded a library that isn't there");
        assert!(matches!(error, LoadError::Library { .. }));
        // The message names the file, and gives the system's reason after libloading's own.
        let message = error.to_string();
        assert!(message.contains("no-such-folder"), "{message}");
        assert!(message.matches(": ").count() >= 2, "{message}");
    }
}
