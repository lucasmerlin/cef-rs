# cef-dll-sys

Generated bindings for the prebuilt [Chromium Embedded Framework](https://github.com/chromiumembedded/cef)
C API on any supported platform.

## Loading CEF at run time

On macOS, CEF is always loaded at run time, with `cef_load_library`.

On Linux and Windows, the executable normally links to the CEF library, so it can't start without
it. Turn on the `load-library` feature to load it at run time there too:

```rust
unsafe { cef_dll_sys::load_library(&cef_dir.join(cef_dll_sys::LIBRARY_NAME))? };
```

Call it once in every process, before any other function of CEF. The `cef` crate does this with
`cef::library_loader::LibraryLoader`, the same as on macOS.
