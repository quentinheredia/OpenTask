//! Saves CSV files and reports to the Downloads folder. The system webviews do
//! not all save a download that a page starts.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, Runtime};

const EXTENSIONS: [&str; 2] = ["csv", "md"];
const MAX_COPIES: u32 = 1000;

/// Writes a new file to Downloads and answers with its path.
#[tauri::command]
pub async fn save_export<R: Runtime>(
    app: AppHandle<R>,
    file_name: String,
    contents: String,
) -> Result<String, String> {
    let folder = app.path().download_dir().map_err(|err| err.to_string())?;
    tauri::async_runtime::spawn_blocking(move || write_new(&folder, &file_name, &contents))
        .await
        .map_err(|err| err.to_string())?
        .map(|path| path.display().to_string())
}

/// Writes `contents` to `folder`. An existing file is never replaced: the new
/// one is numbered instead.
pub fn write_new(folder: &Path, file_name: &str, contents: &str) -> Result<PathBuf, String> {
    let (stem, extension) = split_name(file_name)?;
    fs::create_dir_all(folder).map_err(|err| err.to_string())?;
    for copy in 0..MAX_COPIES {
        let name = match copy {
            0 => file_name.to_owned(),
            _ => format!("{stem}-{copy}.{extension}"),
        };
        let path = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                return file
                    .write_all(contents.as_bytes())
                    .map(|()| path)
                    .map_err(|err| err.to_string());
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
    Err(format!(
        "{} holds too many copies of {file_name}",
        folder.display()
    ))
}

/// Accepts a plain `name.csv` or `name.md`, so that nothing is written outside
/// the folder.
fn split_name(file_name: &str) -> Result<(&str, &str), String> {
    file_name
        .rsplit_once('.')
        .filter(|(stem, extension)| {
            !stem.is_empty()
                && stem
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
                && EXTENSIONS.contains(extension)
        })
        .ok_or_else(|| format!("not a name for an export: {file_name}"))
}
