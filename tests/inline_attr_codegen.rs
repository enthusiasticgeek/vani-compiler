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
