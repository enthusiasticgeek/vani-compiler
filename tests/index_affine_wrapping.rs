//! Index operands `e + c` / `e - c` (i64, literal c >= 0) are emitted as a
//! plain wrapping add/sub on the tree LLVM backend, relying on the bounds
//! check that always follows (2026-12-13, `emit_index_expr`). These tests pin
//! both halves: in-range accesses still read/write the right element, and
//! every out-of-range result -- including the ones where the addition itself
//! overflows i64 -- still traps with "index out of bounds".
//!
//! Each program declares a payloaded enum: `vanic emit/run --backend=llvm`
//! takes the SSA backend for programs it supports and falls back to the tree
//! backend (where this optimisation lives) for payloaded enums -- the path
//! the DhruvaOS kernel takes.

use std::path::PathBuf;
use std::process::Command;

fn write_tmp(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vani_idx_affine_{}_{}", name, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{name}.vani"));
    std::fs::write(&p, src).unwrap();
    p
}

const PRELUDE: &str = r#"
enum Shape { Dot(i64), Nothing }
fn shape_val(s: Shape) -> i64 { return match s { Shape.Dot(v) then v, Shape.Nothing then 0 }; }
"#;

fn run(name: &str, body: &str) -> (i32, String, String) {
    let src = write_tmp(name, &format!("{PRELUDE}\n{body}"));
    let out = Command::new(env!("CARGO_BIN_EXE_intentc"))
        .args(["run", src.to_str().unwrap(), "--backend=llvm"])
        .output()
        .expect("vanic run");
    if let Some(d) = src.parent() {
        let _ = std::fs::remove_dir_all(d);
    }
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn affine_index_in_range_reads_and_writes_the_right_elements() {
    let (code, stdout, stderr) = run(
        "inrange",
        r#"
fn fill(a: mut ref [i32; 32], b: i64) {
  a[b + 16] = 7 as i32;
  a[b - 3] = 5 as i32;
  a[2 + b] = 9 as i32;
  a[(b + 1) + 1] = 11 as i32;
}
fn main() -> i64 {
  let a: [i32; 32] = [0 as i32; 32];
  fill(mut ref a, 10);
  print a[26], a[7], a[12], a[12 + 0], shape_val(Shape.Dot(1));
  let v: Vec<i64> = vec(1, 2, 3, 4);
  let k: i64 = 1;
  print v[k + 2], v[k - 1];
  return 0;
}
"#,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("7 5 11 11 1"), "stdout: {stdout:?}");
    assert!(stdout.contains("4 1"), "stdout: {stdout:?}");
}

fn expect_trap(name: &str, body: &str) {
    let (code, stdout, stderr) = run(name, body);
    assert_ne!(code, 0, "{name}: expected a trap, stdout {stdout:?}");
    assert!(stderr.contains("index out of bounds"), "{name}: stderr {stderr:?}");
    assert!(!stdout.contains("WRONG"), "{name}: accessed an element: {stdout:?}");
}

#[test]
fn affine_index_past_the_end_traps() {
    expect_trap(
        "past_end",
        r#"
fn main() -> i64 {
  let a: [i32; 32] = [0 as i32; 32];
  let b: i64 = 20 + shape_val(Shape.Nothing);
  print a[b + 16], "WRONG";
  return 0;
}
"#,
    );
}

#[test]
fn affine_index_whose_addition_overflows_upward_still_traps() {
    // b + 16 overflows i64: wraps negative -> must fail the bounds check
    expect_trap(
        "ovf_up",
        r#"
fn main() -> i64 {
  let a: [i32; 32] = [0 as i32; 32];
  let b: i64 = 9223372036854775800 + shape_val(Shape.Nothing);
  print a[b + 16], "WRONG";
  return 0;
}
"#,
    );
}

#[test]
fn affine_index_whose_subtraction_overflows_downward_still_traps() {
    // b - 16 overflows i64 downward: wraps to ~2^63 -> must fail the check
    expect_trap(
        "ovf_down",
        r#"
fn main() -> i64 {
  let a: [i32; 32] = [0 as i32; 32];
  let b: i64 = (0 - 9223372036854775800) + shape_val(Shape.Nothing);
  a[b - 16] = 1 as i32;
  print "WRONG";
  return 0;
}
"#,
    );
}

#[test]
fn affine_index_on_a_vec_whose_addition_overflows_still_traps() {
    expect_trap(
        "ovf_vec",
        r#"
fn main() -> i64 {
  let v: Vec<i64> = vec(1, 2, 3);
  let b: i64 = 9223372036854775807 + shape_val(Shape.Nothing);
  print v[b + 2], "WRONG";
  return 0;
}
"#,
    );
}

#[test]
fn affine_index_emits_a_plain_add_not_the_checked_form() {
    let src = write_tmp(
        "emit",
        &format!(
            "{PRELUDE}\nfn get(a: ref [i32; 64], b: i64) -> i32 {{ return a[b + 16]; }}\nfn main() -> i64 {{ let a: [i32; 64] = [0 as i32; 64]; return (get(ref a, shape_val(Shape.Dot(3))) as i64); }}\n"
        ),
    );
    let out = Command::new(env!("CARGO_BIN_EXE_intentc"))
        .args(["emit", src.to_str().unwrap(), "--backend=llvm"])
        .output()
        .expect("vanic emit");
    let ll = String::from_utf8_lossy(&out.stdout);
    let f = ll.split("@fn_get(").nth(1).expect("fn_get in the IR");
    let body = &f[..f.find("\n}\n").unwrap_or(f.len())];
    assert!(body.contains(" = add i64 ") && body.contains(", 16"), "expected a plain add:\n{body}");
    assert!(!body.contains("sadd.with.overflow"), "checked add still emitted:\n{body}");
    assert!(body.contains("__intent_bounds_check"), "the bounds check must stay:\n{body}");
}

#[test]
fn unsigned_affine_index_keeps_the_checked_add() {
    // u64: a wrap would land in [0, c) -- possibly in range -- so no shortcut
    let src = write_tmp(
        "emit_u64",
        &format!(
            "{PRELUDE}\nfn get(a: ref [i32; 64], b: u64) -> i32 {{ return a[b + (16 as u64)]; }}\nfn main() -> i64 {{ let a: [i32; 64] = [0 as i32; 64]; return (get(ref a, 3 as u64) as i64) + shape_val(Shape.Nothing); }}\n"
        ),
    );
    let out = Command::new(env!("CARGO_BIN_EXE_intentc"))
        .args(["emit", src.to_str().unwrap(), "--backend=llvm"])
        .output()
        .expect("vanic emit");
    let ll = String::from_utf8_lossy(&out.stdout);
    let f = ll.split("@fn_get(").nth(1).expect("fn_get in the IR");
    let body = &f[..f.find("\n}\n").unwrap_or(f.len())];
    assert!(body.contains("ovf.u64.add"), "u64 index must keep the checked add:\n{body}");
}
