//! advanced/14_coming_from_rust_cpp.md: every ```vani block must print the
//! ```text block that follows it, on both backends. The programs are read
//! from the chapter itself so the two cannot drift apart. Also holds the
//! regression tests for the bugs found while writing it (2026-12-28).
use std::process::Command;

fn run_both(tag: &str, src: &str, want: &str) {
    let path = std::env::temp_dir().join(format!("vani-rc-{}-{}.vani", tag, std::process::id()));
    std::fs::write(&path, src).unwrap();
    for extra in [None, Some("--backend=c")] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_intentc"));
        cmd.arg("run").arg(&path);
        if let Some(e) = extra { cmd.arg(e); }
        let o = cmd.output().expect("run");
        let stdout = String::from_utf8_lossy(&o.stdout);
        assert!(o.status.success(), "{tag} {extra:?} failed: {}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(stdout.trim_end(), want.trim_end(), "{tag} {extra:?}");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn chapter_programs_print_their_shown_output() {
    let md = include_str!("../tutorials/src/advanced/14_coming_from_rust_cpp.md");
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut lang: Option<String> = None;
    let mut cur = String::new();
    for line in md.lines() {
        if let Some(rest) = line.strip_prefix("```") {
            match lang.take() {
                None => { lang = Some(rest.trim().to_string()); cur.clear(); }
                Some(l) => blocks.push((l, std::mem::take(&mut cur))),
            }
        } else if lang.is_some() {
            cur.push_str(line);
            cur.push('\n');
        }
    }
    let mut n = 0;
    for w in blocks.windows(2) {
        if w[0].0 == "vani" && w[1].0 == "text" {
            run_both(&format!("ch{}", n), &w[0].1, &w[1].1);
            n += 1;
        }
    }
    assert_eq!(n, 13, "expected 13 program/output pairs in the chapter");
}

// A by-value `self` on a type that owns heap memory, called through a
// vtable, freed the object's fields on every call.
#[test]
fn dyn_by_value_self_on_owning_type_is_rejected() {
    let path = std::env::temp_dir().join(format!("vani-rc-byval-{}.vani", std::process::id()));
    std::fs::write(&path, r#"
interface Op { fn apply(self: Self) -> i64; }
struct Named { s: OwnedStr }
implement Op for Named { fn apply(self: Named) -> i64 { return len(self.s) as i64; } }
fn main() -> i64 { let v: Vec<dyn Op> = vec(Named { s: "ab" + "" }); for o in ref v { print o.apply(); } return 0; }
"#).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_intentc")).arg("check").arg(&path).output().expect("check");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && err.contains("takes `self` by value"), "{err}");
    let _ = std::fs::remove_file(&path);
}

// Vec<dyn> used to hold pointers to the caller's stack temporaries: a pushed
// element read dead stack, and a Vec<dyn> returned from a function dangled.
#[test]
fn vec_dyn_owns_its_elements() {
    run_both("vec_dyn_own", r#"
interface Op { fn apply(self: ref Self, x: i64) -> i64; }
struct Add { k: i64 }
struct Named { s: OwnedStr, k: i64 }
implement Op for Add { fn apply(self: ref Add, x: i64) -> i64 { return x + self.k; } }
implement Op for Named { fn apply(self: ref Named, x: i64) -> i64 { return x + self.k + (len(self.s) as i64); } }
fn build() -> Vec<dyn Op> {
  let ops: Vec<dyn Op> = vec(Add { k: 1 }, Named { s: "ab" + "", k: 100 });
  let i: i64 = 0;
  while i < 3 { push(mut ref ops, Add { k: i * 10 }); i = i + 1; }
  return ops;
}
fn main() -> i64 {
  let ops = build();
  let c = clone(ops);
  for o in ref ops { print o.apply(0); }
  for o in c { print o.apply(1); }
  return 0;
}
"#, "1\n102\n0\n10\n20\n2\n103\n1\n11\n21\n");
}

// C: the loop variable over a Vec of fn pointers was declared `void*`.
#[test]
fn for_over_ref_vec_of_fn_pointers() {
    run_both("fnptr_loop", r#"
fn add3(x: i64) -> i64 { return x + 3; }
fn dbl(x: i64) -> i64 { return x * 2; }
fn main() -> i64 {
  let fs: Vec<fn(i64) -> i64> = vec_with_capacity(0);
  push(mut ref fs, add3); push(mut ref fs, dbl); push(mut ref fs, add3);
  let acc: i64 = 1;
  for f in ref fs { acc = f(acc); }
  print acc;
  return 0;
}
"#, "11\n");
}

// LLVM: growing a Vec<bool> from 1 bit to 2 rounded the word count down to
// 0 and realloc'd to 0 bytes.
#[test]
fn vec_bool_grows_from_capacity_one() {
    run_both("vec_bool_grow", r#"
fn main() -> i64 {
  let a: Vec<bool> = vec_with_capacity(0);
  let i: i64 = 0;
  while i < 200 { push(mut ref a, i % 3 == 0); i = i + 1; }
  let n: i64 = 0;
  for b in ref a { if b { n = n + 1; } }
  print len(ref a), n;
  return 0;
}
"#, "200 67\n");
}

// vec_with_capacity(..) in a struct literal took Vec<i64> instead of the
// field's declared type; if let / match did not accept a `ref Enum`.
#[test]
fn struct_literal_capacity_and_match_through_ref() {
    run_both("struct_cap_ref_match", r#"
enum K { A, B(i64) }
struct R { ks: Vec<K>, on: Vec<bool> }
fn count_b(k: ref K) -> i64 {
  if let K.B(v) = k { return v; }
  match k { K.A then { return 0; } _ then { } }
  return 0 - 1;
}
fn main() -> i64 {
  let r = R { ks: vec_with_capacity(0), on: vec_with_capacity(4) };
  push(mut ref r.ks, K.A); push(mut ref r.ks, K.B(7)); push(mut ref r.on, true);
  let t: i64 = 0;
  for k in ref r.ks { t = t + count_b(ref k); }
  print t, len(r.on);
  return 0;
}
"#, "7 1\n");
}
