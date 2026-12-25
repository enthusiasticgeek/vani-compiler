//! A `let` name reused in sibling scopes gets distinct LLVM slots
//! (arrays and Vecs used fixed `%<name>.addr` names, 2026-12-24).
use std::process::Command;

#[test]
fn sibling_block_array_and_vec_lets_run_on_both_backends() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/edge_cases/mix_sibling_block_array_lets.vani");
    for c in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vanic"));
        cmd.arg("run").arg(path);
        if c {
            cmd.arg("--backend=c");
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "backend_c={} {}", c, String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "13", "backend_c={}", c);
    }
}
