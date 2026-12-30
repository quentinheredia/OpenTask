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
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../Windows/packaging/sysmon.manifest"
    )));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("tauri_build failed");
}

/// `tauri_build` embeds the manifest in the app but not in the integration
/// tests, which fail to start without version 6 of the Windows common
/// controls (STATUS_ENTRYPOINT_NOT_FOUND).
fn embed_windows_test_manifest() {
    const MANIFEST: &str = "../../Windows/packaging/sysmon.manifest";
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
