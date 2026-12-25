//! `vanic publish --dry-run` runs every gate (audit-safety, the package's
//! tests on both backends) without uploading, and `--skip-tests` records a
//! reason (2026-12-25).

use std::process::Command;

fn pkg(test_body: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "vani-publish-dry-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("test")).unwrap();
    std::fs::write(dir.join("vani.toml"), "[package]\nname = \"drytest\"\nversion = \"0.1.0\"\nentry = \"src/lib.vani\"\n").unwrap();
    std::fs::write(dir.join("src/lib.vani"), "#[bounded_stack(bytes = 40)]\n#[wcet(cycles = 6)]\nfn two() -> i64 { return 2; }\n").unwrap();
    std::fs::write(dir.join("test/host_test.vani"), test_body).unwrap();
    dir
}

fn publish(dir: &std::path::Path, extra: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_vanic"))
        .current_dir(dir)
        .arg("publish")
        .args(extra)
        .output()
        .expect("run vanic");
    (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn dry_run_runs_the_tests_and_uploads_nothing() {
    let ok = pkg("use \"../src/lib.vani\";\nfn main() -> i64 { assert two() == 2; return 0; }\n");
    let (pass, err) = publish(&ok, &["--dry-run"]);
    assert!(pass, "{}", err);
    assert!(err.contains("| `test/host_test.vani` | pass | pass |"), "{}", err);
    assert!(err.contains("(dry run)"), "{}", err);

    let bad = pkg("use \"../src/lib.vani\";\nfn main() -> i64 { assert two() == 3; return 0; }\n");
    let (pass, err) = publish(&bad, &["--dry-run"]);
    assert!(!pass && err.contains("Refusing to publish: test(s) failed"), "{}", err);

    let (pass, err) = publish(&bad, &["--dry-run", "--skip-tests", "needs hardware"]);
    assert!(pass && err.contains("tests: NOT RUN (needs hardware)"), "{}", err);

    let (pass, err) = publish(&bad, &["--skip-tests"]);
    assert!(!pass && err.contains("needs a reason"), "{}", err);
    for d in [ok, bad] { let _ = std::fs::remove_dir_all(d); }
}
