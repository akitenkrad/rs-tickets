use std::process::Command;

use tempfile::TempDir;

#[test]
fn version_starts_with_package_version_and_hash() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("unused.db");

    let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(path)
        .arg("--version")
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let expected = format!("rs-tickets v{} (", env!("CARGO_PKG_VERSION"));
    assert!(String::from_utf8(output.stdout).unwrap().starts_with(&expected));
}
