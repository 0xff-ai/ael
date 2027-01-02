use std::path::PathBuf;

use ael_wasm::{GitMetadata, build_workbench_bundle};

// SAFETY: KCL's `wasm32-wasip1` runtime expects this exact C-ABI symbol for plugin dispatch
// (which AEL disables); no other crate in the WASI binary exports `kcl_plugin_invoke_json_wasm`,
// and the returned pointer refers to a `'static` NUL-terminated C string literal.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
#[unsafe(no_mangle)]
pub extern "C" fn kcl_plugin_invoke_json_wasm(
    _method: *const std::ffi::c_char,
    _args: *const std::ffi::c_char,
    _kwargs: *const std::ffi::c_char,
) -> *const std::ffi::c_char {
    c"{\"__kcl_PanicInfo__\":\"KCL plugins are disabled in AEL\"}".as_ptr()
}

fn main() {
    let mut root = PathBuf::from("/workspace");
    let mut git = GitMetadata::default();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--branch" => git.branch = args.next().filter(|value| !value.is_empty()),
            "--sha" => git.head = args.next().filter(|value| !value.is_empty()),
            other => root = PathBuf::from(other),
        }
    }

    match build_workbench_bundle(&root, git) {
        Ok(bundle) => {
            if let Err(err) = serde_json::to_writer(std::io::stdout(), &bundle) {
                eprintln!("error: failed to serialize workbench bundle: {err:#}");
                std::process::exit(1);
            }
        }
        Err(err) => {
            eprintln!("error: {err:#}");
            std::process::exit(1);
        }
    }
}
