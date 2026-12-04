//! S-14 follow-up (2026-11-29): `#[inline]` reaches LLVM codegen as
//! `alwaysinline`, matching the stack analyser's frame-folding.
use vani::compile_to_llvm;

fn define_line<'a>(ll: &'a str, sym: &str) -> &'a str {
    ll.lines()
        .find(|l| l.starts_with("define") && l.contains(&format!("@fn_{}(", sym)))
        .unwrap_or_else(|| panic!("no define line for {sym} in:\n{ll}"))
}

#[test]
fn inline_fn_is_alwaysinline_others_are_not() {
    let ll = compile_to_llvm(
        r#"
#[inline]
fn rotr(x: u32, n: u32) -> u32 { return (x >> n) | (x << (32 as u32 - n)); }
fn plain(x: u32) -> u32 { return rotr(x, 7 as u32); }
fn main() -> i64 { return plain(5 as u32) as i64; }
"#,
    )
    .expect("compiles to LLVM");
    assert!(define_line(&ll, "rotr").contains("alwaysinline"), "{}", define_line(&ll, "rotr"));
    assert!(!define_line(&ll, "plain").contains("alwaysinline"), "{}", define_line(&ll, "plain"));
    assert!(!define_line(&ll, "main").contains("alwaysinline"), "{}", define_line(&ll, "main"));
}

#[test]
fn bounded_recursion_fn_is_never_alwaysinline() {
    // #[bounded(N)] keeps a real frame for its depth counter
    let ll = compile_to_llvm(
        r#"
#[inline]
#[bounded(4)]
fn down(n: i64) -> i64 { if n <= 0 { return 0; } return down(n - 1); }
fn main() -> i64 { return down(3); }
"#,
    )
    .expect("compiles to LLVM");
    assert!(!define_line(&ll, "down").contains("alwaysinline"), "{}", define_line(&ll, "down"));
}

// 2026-12-03: the SSA LLVM backend (the CLI's default `emit`/`build` path)
// and both C backends honour `#[inline]` too. Before this, only the tree
// LLVM backend did, so the stack analyser's and the WCET model's "no
// call" assumption was optimistic for programs compiled through SSA or C.
const SSA_SRC: &str = r#"
#[inline]
fn clamp(v: i64) -> i64 { if v > 9 { return 9; } return v; }
#[inline]
#[bounded(4)]
fn down(n: i64) -> i64 { if n <= 0 { return 0; } return down(n - 1); }
fn plain(v: i64) -> i64 { return clamp(v) + down(2); }
fn main() -> i64 { return plain(12); }
"#;

fn cli_emit(extra: &[&str]) -> String {
    use std::process::Command;
    let dir = std::env::temp_dir().join(format!("vani-inline-{}-{}", std::process::id(), extra.len()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("p.vani");
    let out = dir.join("p.out");
    std::fs::write(&src, SSA_SRC).unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_intentc"))
        .arg("emit").arg(&src).args(extra).arg("-o").arg(&out)
        .status().expect("run emit");
    assert!(st.success());
    std::fs::read_to_string(&out).unwrap()
}

#[test]
fn ssa_llvm_backend_marks_inline_fns_alwaysinline() {
    let ll = cli_emit(&[]);
    assert!(define_line(&ll, "clamp").contains("alwaysinline"), "{}", define_line(&ll, "clamp"));
    assert!(!define_line(&ll, "down").contains("alwaysinline"), "{}", define_line(&ll, "down"));
    assert!(!define_line(&ll, "plain").contains("alwaysinline"), "{}", define_line(&ll, "plain"));
}

#[test]
fn c_backends_mark_inline_fns_always_inline() {
    let c = cli_emit(&["--backend=c"]);
    let def = |name: &str| -> String {
        c.lines().find(|l| l.contains(&format!("fn_{}(", name)) && l.trim_end().ends_with('{'))
            .unwrap_or_else(|| panic!("no definition of {name} in:\n{c}")).to_string()
    };
    assert!(def("clamp").contains("always_inline"), "{}", def("clamp"));
    assert!(!def("down").contains("always_inline"), "{}", def("down"));
    assert!(!def("plain").contains("always_inline"), "{}", def("plain"));
    // tree C backend (library API)
    let tree = vani::compile_to_c(SSA_SRC).expect("compiles to C");
    let tdef = tree.lines().find(|l| l.contains("clamp(") && l.trim_end().ends_with('{'))
        .unwrap_or_else(|| panic!("no clamp definition in tree C:\n{tree}"));
    assert!(tdef.contains("always_inline"), "{tdef}");
}

/// 2026-12-03: a `for` inside an `if` gets its induction alloca in the entry
/// block (promotable by mem2reg), like a nested `for` and a scalar `let`.
#[test]
fn for_inside_if_has_entry_block_induction_alloca() {
    let ll = vani::compile_to_llvm(
        r#"
fn f(c: bool) -> i64 {
  let s: i64 = 0;
  if c {
    for i from 0 to 16 { s = s + i; }
  }
  return s;
}
fn main() -> i64 { return f(true); }
"#,
    )
    .expect("compiles");
    let body = ll.split("define i64 @fn_f(").nth(1).expect("fn f").split("\n}\n").next().unwrap();
    // every alloca sits before the first branch, i.e. in the entry block
    let first_br = body.find("  br ").expect("a branch");
    let last_alloca = body.rfind(" = alloca ").expect("allocas");
    assert!(last_alloca < first_br, "an alloca is emitted after the entry block:\n{body}");
}

/// 2026-12-03: a program's own `extern "C"` declaration of a C-runtime
/// symbol the prelude also declares (DharaFS's host tests: `putchar`) must
/// not produce a duplicate `declare` ("invalid redefinition" in lli/llc) --
/// on either LLVM backend.
#[test]
fn extern_c_of_a_prelude_symbol_is_declared_once() {
    let src = "extern \"C\" fn putchar(c: i32) -> i32;\nfn main() -> i64 { let _ = putchar(65); let _ = putchar(10); return 0; }\n";
    let tree = vani::compile_to_llvm(src).expect("compiles");
    assert_eq!(tree.matches("declare i32 @putchar(").count(), 1, "tree backend:\n{tree}");
    let dir = std::env::temp_dir().join(format!("vani-putchar-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("p.vani");
    std::fs::write(&p, src).unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_intentc")).arg("run").arg(&p).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "A");
}
