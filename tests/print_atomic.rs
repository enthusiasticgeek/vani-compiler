//! `print` is line-atomic across tasks (2026-12-25): each line is written
//! under a recursive lock, so concurrent tasks never interleave pieces of
//! their lines, and a print whose item itself prints does not deadlock.

use std::process::Command;

const SRC: &str = r#"
fn inner(k: i64) -> i64 { print "inner", k; return k; }
fn worker(n: i64) -> i64 {
  let i: i64 = 0;
  while i < 3000 { print "w", n, "aaaa", i, "bbbb", n, "cccc"; i = i + 1; }
  print "nested", inner(n);
  return n;
}
fn main() -> i64 {
  let a: Task<i64> = task worker(1);
  let b: Task<i64> = task worker(2);
  let c: Task<i64> = task worker(3);
  let ra: i64 = join a;
  let rb: i64 = join b;
  let rc: i64 = join c;
  print "done", ra + rb + rc;
  return 0;
}
"#;

#[test]
fn concurrent_prints_never_interleave_within_a_line() {
    let dir = std::env::temp_dir().join(format!("vani-print-atomic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.vani");
    std::fs::write(&path, SRC).unwrap();
    for c in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vanic"));
        cmd.arg("run").arg(&path);
        if c { cmd.arg("--backend=c"); }
        let out = cmd.output().expect("run vanic");
        assert_eq!(out.status.code(), Some(0), "backend_c={} {}", c, String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8_lossy(&out.stdout);
        let mut n = 0;
        for line in text.lines() {
            let w: Vec<&str> = line.split(' ').collect();
            let ok = match w.as_slice() {
                ["w", a, "aaaa", i, "bbbb", b, "cccc"] => a == b && i.parse::<u32>().is_ok(),
                // the nested call's own line comes first, then "nested" + "inner k"
                // finishes after it on the same task: "nested inner k" then "k"
                ["nested", "inner", _] | ["done", "6"] => true,
                [k] => k.parse::<u32>().is_ok(),
                _ => false,
            };
            assert!(ok, "backend_c={} interleaved line: {:?}", c, line);
            n += 1;
        }
        assert_eq!(n, 9007, "backend_c={}", c);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
