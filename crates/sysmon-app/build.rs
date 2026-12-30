use std::env;
use std::fs;
use std::path::Path;

fn main() {
    // Ensure `frontendDist` exists on clean clones (where `**/dist/` is gitignored)
    // so `tauri::generate_context!()` compiles even before Vite builds the UI bundle.
    let dist_dir = Path::new("ui/dist");
    if !dist_dir.exists() {
        let _ = fs::create_dir_all(dist_dir);
        let _ = fs::write(
            dist_dir.join("index.html"),
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>sysmon</title></head><body style=\"background:#090A0F;color:#F0F4F8\">sysmon</body></html>\n",
        );
    }

    embed_windows_test_manifest();
    tauri_build::build();
}

/// Tauri needs version 6 of the Windows common controls, which a program asks
/// for in its manifest. `tauri_build` embeds one in the app but not in the
/// integration tests, which then fail to start (STATUS_ENTRYPOINT_NOT_FOUND).
fn embed_windows_test_manifest() {
    const MANIFEST: &str = "tests/windows-test.manifest";
    println!("cargo:rerun-if-changed={MANIFEST}");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let root = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let manifest = Path::new(&root).join(MANIFEST);
    println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-tests=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
