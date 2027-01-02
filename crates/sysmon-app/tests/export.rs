use std::fs;
use sysmon_app::export::write_new;

#[test]
fn an_export_never_replaces_a_file() {
    let folder = std::env::temp_dir().join(format!("sysmon-export-{}", std::process::id()));
    let first = write_new(&folder, "sysmon-report.csv", "one").unwrap();
    let second = write_new(&folder, "sysmon-report.csv", "two").unwrap();

    assert_eq!(first, folder.join("sysmon-report.csv"));
    assert_eq!(second, folder.join("sysmon-report-1.csv"));
    assert_eq!(fs::read_to_string(&first).unwrap(), "one");
    assert_eq!(fs::read_to_string(&second).unwrap(), "two");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_export_stays_in_its_folder_and_is_a_known_kind() {
    let folder = std::env::temp_dir().join("sysmon-export-refused");
    for name in [
        "../up.csv",
        "/etc/x.csv",
        "a\\b.csv",
        "run.sh",
        ".csv",
        "csv",
        "a.b.csv",
    ] {
        assert!(write_new(&folder, name, "").is_err(), "{name}");
    }
    assert!(!folder.exists());
}
