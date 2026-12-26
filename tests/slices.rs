//! Slices `ref [T]` / `mut ref [T]` (docs/slices_design.md, stage 1),
//! on both tree backends, including the cases that must trap or be
//! rejected.

use std::process::Command;
use vani::compile;

fn run(src: &str, backend_c: bool) -> (i32, String, String) {
    let dir = std::env::temp_dir().join(format!(
        "vani-slices-{}-{}",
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
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn expect_output(src: &str, expected: &str) {
    for c in [false, true] {
        let (code, out, err) = run(src, c);
        assert_eq!(code, 0, "backend_c={} stderr:\n{}", c, err);
        assert_eq!(out.trim(), expected.trim(), "backend_c={}", c);
    }
}

fn expect_trap(src: &str) {
    for c in [false, true] {
        let (code, out, err) = run(src, c);
        assert_ne!(code, 0, "backend_c={} must trap; out={:?} err={:?}", c, out, err);
        assert!(err.contains("out of bounds"), "backend_c={} stderr:\n{}", c, err);
    }
}

fn errors(src: &str) -> Vec<String> {
    match compile(src) {
        Ok(_) => Vec::new(),
        Err(d) => d.into_iter().filter(|d| d.is_error()).map(|d| d.message).collect(),
    }
}

const HELPERS: &str = r#"
fn total(xs: ref [i64]) -> i64 {
  let s: i64 = 0;
  let i: u64 = 0;
  while i < len(xs) { s = s + xs[i]; i = i + 1; }
  return s;
}
fn fill(dst: mut ref [u8], v: u8) -> i64 {
  let i: u64 = 0;
  while i < len(dst) { dst[i] = v; i = i + 1; }
  return 0;
}
fn at(xs: ref [i64], i: u64) -> i64 { return xs[i]; }
"#;

#[test]
fn arrays_vecs_and_subslices_coerce_and_run() {
    let src = format!(
        "{}{}",
        HELPERS,
        r#"
fn main() -> i64 {
  let a: [i64; 6] = [1, 2, 3, 4, 5, 6];
  let v: Vec<i64> = vec(10, 20, 30);
  print total(ref a);
  print total(ref v);
  print total(slice(ref a, 1, 4));
  print total(slice(slice(ref a, 1, 5), 2, 4));
  print total(slice(ref v, 3, 3));
  let b: [u8; 6] = [0; 6];
  let _ = fill(slice(mut ref b, 2, 5), 9);
  print b[1] as i64;
  print b[2] as i64;
  print b[4] as i64;
  print b[5] as i64;
  return 0;
}
"#
    );
    expect_output(&src, "21\n60\n9\n9\n0\n0\n9\n9\n0");
}

#[test]
fn index_equal_to_len_traps() {
    let src = format!("{}{}", HELPERS, "fn main() -> i64 { let a: [i64; 4] = [1, 2, 3, 4]; print at(slice(ref a, 1, 3), 2); return 0; }\n");
    expect_trap(&src);
}

#[test]
fn write_past_the_end_traps() {
    let src = r#"
fn poke(d: mut ref [u8], i: u64) -> i64 { d[i] = 1; return 0; }
fn main() -> i64 { let b: [u8; 8] = [0; 8]; let _ = poke(slice(mut ref b, 0, 4), 4); print b[4] as i64; return 0; }
"#;
    expect_trap(src);
}

#[test]
fn bad_slice_bounds_trap() {
    let lo_gt_hi = format!("{}{}", HELPERS, "fn main() -> i64 { let a: [i64; 4] = [1, 2, 3, 4]; print total(slice(ref a, 3, 2)); return 0; }\n");
    expect_trap(&lo_gt_hi);
    let hi_gt_len = format!("{}{}", HELPERS, "fn main() -> i64 { let a: [i64; 4] = [1, 2, 3, 4]; print total(slice(ref a, 1, 5)); return 0; }\n");
    expect_trap(&hi_gt_len);
}

#[test]
fn shared_slices_are_read_only() {
    let e = errors("fn w(d: ref [u8]) -> i64 { d[0] = 1; return 0; }\nfn main() -> i64 { return 0; }\n");
    assert!(!e.is_empty(), "writing through `ref [u8]` must be rejected");
    let e = errors(&format!("{}{}", HELPERS, "fn main() -> i64 { let b: [u8; 4] = [0; 4]; let _ = fill(ref b, 1); return 0; }\n"));
    assert!(!e.is_empty(), "`ref` cannot become `mut ref [u8]`");
}

#[test]
fn two_mutable_slices_of_one_buffer_are_rejected() {
    let src = r#"
fn cp(d: mut ref [u8], s: mut ref [u8]) -> i64 { d[0] = s[0]; return 0; }
fn main() -> i64 { let b: [u8; 8] = [0; 8]; let _ = cp(mut ref b, mut ref b); return 0; }
"#;
    assert!(errors(src).iter().any(|m| m.contains("argument list aliases")), "{:?}", errors(src));
}

#[test]
fn element_type_must_match() {
    let e = errors(&format!("{}{}", HELPERS, "fn main() -> i64 { let a: [i32; 4] = [1, 2, 3, 4]; print total(ref a); return 0; }\n"));
    assert!(!e.is_empty(), "[i32; 4] must not become [i64]");
}

#[test]
fn disjoint_constant_subslices_of_one_buffer_may_be_passed_together() {
    let pre = "const K: i64 = 4;\nfn cp(d: mut ref [u8], s: ref [u8]) -> i64 { d[0] = s[0]; return 0; }\n";
    let ok = |call: &str| {
        let src = format!("{}fn main() -> i64 {{ let b: [u8; 8] = [0; 8]; let _ = {}; return 0; }}\n", pre, call);
        errors(&src).iter().all(|m| !m.contains("argument list aliases"))
    };
    assert!(ok("cp(slice(mut ref b, 0, 4), slice(ref b, 4, 8))"));
    assert!(ok("cp(slice(mut ref b, K, K + 4), slice(ref b, 0, K))"));
    assert!(ok("cp(slice(slice(mut ref b, 4, 8), 0, 4), slice(ref b, 0, 4))"));
    // Overlapping, nested-overlapping, whole-buffer, or unknown ranges are rejected.
    assert!(!ok("cp(slice(mut ref b, 0, 5), slice(ref b, 4, 8))"));
    assert!(!ok("cp(slice(slice(mut ref b, 0, 8), 0, 4), slice(ref b, 2, 3))"));
    assert!(!ok("cp(mut ref b, slice(ref b, 4, 8))"));
    let unknown = format!(
        "{}fn g(b: mut ref [u8], n: u64) -> i64 {{ return cp(slice(mut ref b, n, n + 1), slice(ref b, 0, 1)); }}\nfn main() -> i64 {{ return 0; }}\n",
        pre
    );
    assert!(errors(&unknown).iter().any(|m| m.contains("argument list aliases")));
}

#[test]
fn addr_slice_views_a_static_with_checked_length() {
    let src = r#"
static BUF: [u8; 16];
fn fill(dst: mut ref [u8], v: u8) -> i64 {
  let i: u64 = 0;
  while i < len(dst) { dst[i] = v; i = i + 1; }
  return 0;
}
fn main() -> i64 {
  let s: mut ref [u8] = addr_slice(BUF, 16);
  let _ = fill(slice(s, 4, 8), 7);
  let r: ref [u8] = addr_slice(BUF, 16);
  print r[3] as i64;
  print r[4] as i64;
  print r[7] as i64;
  print len(r) as i64;
  return 0;
}
"#;
    expect_output(src, "0\n7\n7\n16");
    let oob = r#"
static BUF: [u8; 16];
fn main() -> i64 { let s: ref [u8] = addr_slice(BUF, 8); print s[8] as i64; return 0; }
"#;
    expect_trap(oob);
}

#[test]
fn ref_addr_of_a_slice_is_its_data_address() {
    let src = r#"
static BUF: [u8; 16];
fn main() -> i64 {
  let s: ref [u8] = slice(addr_slice(BUF, 16), 4, 8);
  print ref_addr(s) - BUF;
  return 0;
}
"#;
    expect_output(src, "4");
}

#[test]
fn for_in_over_a_slice_visits_each_element() {
    let src = r#"
fn total(xs: ref [i64]) -> i64 {
  let s: i64 = 0;
  for x in xs { if x == 3 { continue; } s = s + x; }
  for x in ref xs { if x > 100 { break; } }
  return s;
}
fn count_nz(b: mut ref [u8]) -> i64 {
  let n: i64 = 0;
  for c in b { if c != 0 { n = n + 1; } }
  return n;
}
fn main() -> i64 {
  let a: [i64; 4] = [1, 2, 3, 4];
  print total(ref a);
  print total(slice(ref a, 1, 3));
  print total(slice(ref a, 2, 2));
  let b: [u8; 5] = [0 as u8, 1, 0, 2, 3];
  print count_nz(mut ref b);
  return 0;
}
"#;
    expect_output(src, "7\n2\n0\n3");
}

#[test]
fn shared_slice_of_a_mut_ref_parameter() {
    let src = r#"
fn sum(xs: ref [u8]) -> i64 { let s: i64 = 0; for x in xs { s = s + x as i64; } return s; }
fn h(b: mut ref [u8; 6]) -> i64 { b[5] = 9; return sum(slice(ref b, 3, 6)); }
fn main() -> i64 { let a: [u8; 6] = [1 as u8, 2, 3, 4, 5, 6]; print h(mut ref a); return 0; }
"#;
    expect_output(src, "18");
    // The reborrow is read-only.
    let bad = "fn w(d: mut ref [u8]) -> i64 { d[0] = 1; return 0; }\nfn h(b: mut ref [u8; 6]) -> i64 { return w(slice(ref b, 0, 2)); }\nfn main() -> i64 { return 0; }\n";
    assert!(!errors(bad).is_empty());
}

#[test]
fn copy_within_moves_overlapping_ranges_and_checks_bounds() {
    let src = r#"
fn show(b: ref [u8]) -> i64 { let v: i64 = 0; for x in b { v = v * 10 + x as i64; } print v; return 0; }
fn main() -> i64 {
  let a: [u8; 6] = [1 as u8, 2, 3, 4, 5, 6];
  let _ = copy_within(mut ref a, 0, 2, 4);
  let _ = show(ref a);
  let _ = copy_within(mut ref a, 2, 0, 4);
  let _ = show(ref a);
  let v: Vec<i64> = vec(7, 8, 9);
  let _ = copy_within(mut ref v, 1, 0, 0);
  let _ = copy_within(slice(mut ref a, 1, 5), 3, 0, 1);
  let _ = show(ref a);
  return 0;
}
"#;
    expect_output(src, "121234\n123434\n133434");
    expect_trap("fn main() -> i64 { let a: [u8; 4] = [0; 4]; let _ = copy_within(mut ref a, 1, 0, 4); return 0; }\n");
    expect_trap("fn main() -> i64 { let a: [u8; 4] = [0; 4]; let _ = copy_within(mut ref a, 0, 3, 2); return 0; }\n");
    expect_trap("fn main() -> i64 { let a: [u8; 4] = [0; 4]; let _ = copy_within(mut ref a, 9, 0, 0); return 0; }\n");
    assert!(!errors("fn f(b: ref [u8]) -> i64 { return copy_within(b, 0, 1, 1); }\nfn main() -> i64 { return 0; }\n").is_empty());
}

#[test]
fn slice_programs_take_the_ssa_path_on_both_backends() {
    // 2026-12-25: slices are lowered by the SSA backends (Vec sources;
    // programs with arrays stay on the tree backends), index, store, len,
    // slice(), copy_within.
    let src = r#"
fn total(xs: ref [i64]) -> i64 { let s: i64 = 0; for x in xs { s = s + x; } return s; }
fn bump(d: mut ref [i64]) -> i64 { d[0] = d[0] + 100; return 0; }
fn main() -> i64 {
  let a: Vec<i64> = vec(1, 2, 3, 4, 5, 6);
  let v: Vec<i64> = vec(7, 8, 9);
  print total(ref a);
  print total(slice(slice(ref a, 1, 5), 2, 4));
  let _ = bump(slice(mut ref a, 2, 4));
  let _ = copy_within(mut ref a, 0, 3, 3);
  print total(ref a);
  print total(ref v);
  print len(slice(ref v, 1, 3)) as i64;
  return 0;
}
"#;
    let dir = std::env::temp_dir().join(format!("vani-slices-ssa-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.vani");
    std::fs::write(&path, src).unwrap();
    for (c, tag) in [(false, "[ssa] llvm: SSA path"), (true, "[ssa] c: SSA path")] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vanic"));
        cmd.arg("run").arg(&path).env("VANIC_SSA_TRACE", "1");
        if c { cmd.arg("--backend=c"); }
        let out = cmd.output().expect("run vanic");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "backend_c={} {}", c, err);
        assert!(err.contains(tag), "backend_c={} did not take the SSA path:\n{}", c, err);
        // a = [1,2,103,4,5,6] -> copy_within(0->3, 3) -> [1,2,103,1,2,103]
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "21\n9\n212\n24\n2", "backend_c={}", c);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn array_copies_are_independent_on_every_path() {
    // 2026-12-25: with arrays briefly on the SSA path, `let b = a;` and a
    // by-value array parameter aliased the source.
    expect_output(
        "fn f(x: [i64; 3]) -> i64 { x[0] = 50; return x[0]; }\nfn main() -> i64 { let a: [i64; 3] = [1, 2, 3]; let b: [i64; 3] = a; b[0] = 9; print a[0]; print b[0]; print f(a); print a[0]; return 0; }\n",
        "1\n9\n50\n1",
    );
}

// `let _ = f(...)` where `f` returns an array and takes a mutable
// slice: the C backend used to memcpy from the returned struct
// wrapper (a C type error), so the discarded call never compiled.
#[test]
fn discarding_an_array_returning_call_compiles_and_runs_its_effects() {
    expect_output(
        r#"
fn stamp(buf: mut ref [u8]) -> [u8; 4] {
  buf[0] = 9 as u8;
  return [1 as u8, 2 as u8, 3 as u8, 4 as u8];
}
fn main() -> i64 {
  let b: [u8; 8] = [0 as u8; 8];
  let _ = stamp(mut ref b);
  let _ = if b[0] == 9 as u8 { stamp(slice(mut ref b, 0, 2)) } else { [0 as u8; 4] };
  print b[0] as i64;
  return 0;
}
"#,
        "9\n",
    );
}

// An array-typed `if` with a call in one branch and a literal or
// array local in the other was a C "type mismatch in conditional
// expression" (struct wrapper vs raw array), in let, return and
// discard position.
#[test]
fn array_if_expression_mixing_calls_and_literals_runs_on_both_backends() {
    expect_output(
        r#"
fn mk(v: u8) -> [u8; 4] { return [v, v, v, v]; }
fn pass(v: u8) -> [u8; 4] { return mk(v); }
fn pick(c: i64) -> [u8; 4] { return if c == 1 { mk(5 as u8) } else { [7 as u8; 4] }; }
fn pick2(c: i64) -> [u8; 4] {
  let a: [u8; 4] = [8 as u8; 4];
  return if c == 1 { a } else { mk(6 as u8) };
}
fn main() -> i64 {
  let c: i64 = 1;
  let x: [u8; 4] = if c == 1 { mk(5 as u8) } else { [0 as u8; 4] };
  let y: [u8; 4] = pick(0);
  let z: [u8; 4] = pick2(1);
  let w: [u8; 4] = pick2(0);
  let p: [u8; 4] = pass(3 as u8);
  let _ = if c == 2 { mk(1 as u8) } else { x };
  print x[2] as i64, y[1] as i64, z[0] as i64, w[3] as i64, p[0] as i64;
  return 0;
}
"#,
        "5 7 8 6 3\n",
    );
}
