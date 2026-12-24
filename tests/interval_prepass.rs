//! Interval pre-pass (src/interval.rs, 2026-12-24): obligations it proves
//! skip z3; it must never prove one that is false under the wrapping
//! bit-vector semantics. The adversarial cases below must keep their
//! runtime check and trap, on both backends.

use std::process::Command;

fn run(src: &str, backend_c: bool) -> (i32, String) {
    let dir = std::env::temp_dir().join(format!(
        "vani-interval-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.vani");
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vanic"));
    cmd.arg("run").arg(&path);
    if backend_c {
        cmd.arg("--backend=c");
    }
    let out = cmd.output().expect("run vanic");
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned())
}

fn both(src: &str) -> Vec<(i32, String)> {
    vec![run(src, false), run(src, true)]
}

#[test]
fn provable_linear_bounds_run_correctly() {
    let src = r#"
fn f(a: ref [i64; 32], k: i64) -> i64 {
  let s: i64 = 0;
  for i from 0 to 16 { s = s + a[i] + a[i + 2]; }
  if k >= 0 && k < 30 { s = s + a[k + 1]; }
  return s;
}
fn main() -> i64 {
  let a: [i64; 32] = [1; 32];
  print f(ref a, 29);
  return 0;
}
"#;
    for (code, out) in both(src) {
        assert_eq!(code, 0, "{}", out);
        assert_eq!(out.trim(), "33");
    }
}

#[test]
fn narrow_type_wraparound_is_not_assumed_away() {
    // i + 10 in u8 wraps for i >= 246: the pre-pass must not treat it as
    // the integer i + 10. Index 4 (= 250 + 10 - 256) is in range, so the
    // only correct outcome is a value, computed with wrapping semantics
    // decided by the existing rules -- or a trap. It must not read a[260].
    let src = r#"
fn g(a: ref [i64; 8], i: u8) -> i64 {
  if i >= 250 { return a[(i + 10) as u64]; }
  return 0;
}
fn main() -> i64 {
  let a: [i64; 8] = [7; 8];
  print g(ref a, 250);
  return 0;
}
"#;
    let results = both(src);
    // u8 overflow on `i + 10` is a checked trap in vani: both backends
    // must agree, and must not succeed silently.
    assert_eq!(results[0].0, results[1].0, "{:?}", results);
    assert_ne!(results[0].0, 0, "u8 overflow must trap: {:?}", results);
}

#[test]
fn out_of_range_index_still_traps() {
    let src = r#"
fn h(a: ref [i64; 4], i: u8) -> i64 {
  if i < 255 { return a[i + 1]; }
  return 0;
}
fn main() -> i64 {
  let a: [i64; 4] = [3; 4];
  print h(ref a, 10);
  return 0;
}
"#;
    for (code, out) in both(src) {
        assert_ne!(code, 0, "index 11 of [i64; 4] must trap, got output {:?}", out);
    }
}

#[test]
fn negative_value_cast_to_unsigned_is_not_assumed_in_range() {
    let src = r#"
fn h(a: ref [i64; 4], k: i64) -> i64 {
  if k > -5 && k < 3 { return a[k as u64]; }
  return 0;
}
fn main() -> i64 {
  let a: [i64; 4] = [3; 4];
  print h(ref a, -1);
  return 0;
}
"#;
    for (code, out) in both(src) {
        assert_ne!(code, 0, "(-1 as u64) is out of range and must trap, got {:?}", out);
    }
}
