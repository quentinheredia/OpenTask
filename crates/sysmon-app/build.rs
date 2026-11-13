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

    tauri_build::build();
}
