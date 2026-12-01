//! 2026-12-01: a freestanding program (DhruvaOS) supplies its own
//! C-runtime symbols in vani -- `#[no_mangle] fn strlen`, `memcpy`,
//! `dprintf`. The LLVM prelude declares those names unconditionally, and
//! LLVM rejects a `declare` + `define` pair for one symbol ("invalid
//! redefinition of function"). The backend must drop the prelude
//! declaration of every symbol the module itself defines, and keep the
//! declarations of everything else.
use vani::compile_to_llvm;

fn count_lines(ll: &str, prefix: &str, sym: &str) -> usize {
    ll.lines()
        .filter(|l| l.starts_with(prefix) && l.contains(&format!("@{sym}(")))
        .count()
}

#[test]
fn user_defined_runtime_symbols_replace_prelude_declarations() {
    let ll = compile_to_llvm(
        r#"
#[no_mangle]
fn strlen(s: u32) -> u32 {
  let n: u32 = 0 as u32;
  while mmio_read_u8(wrapping_add(s, n) as i64) != (0 as u8) {
    n = wrapping_add(n, 1 as u32);
  }
  return n;
}
#[no_mangle]
fn dprintf(_fd: i32, _fmt: u32, _a: i64, _b: i64) -> i32 {
  return 0 as i32;
}
fn main() -> i64 { return strlen(0 as u32) as i64; }
"#,
    )
    .expect("compiles to LLVM");
    for sym in ["strlen", "dprintf"] {
        assert_eq!(count_lines(&ll, "define ", sym), 1, "{sym} must be defined once");
        assert_eq!(count_lines(&ll, "declare ", sym), 0, "prelude declare of {sym} must be dropped");
    }
    // untouched prelude symbols keep their declarations
    assert_eq!(count_lines(&ll, "declare ", "memset"), 1, "memset declare must stay");
}

#[test]
fn programs_without_overrides_keep_every_prelude_declaration() {
    let ll = compile_to_llvm("fn main() -> i64 { return 0; }\n").expect("compiles to LLVM");
    for sym in ["strlen", "dprintf", "exit", "memcpy"] {
        assert_eq!(count_lines(&ll, "declare ", sym), 1, "{sym} declare must stay");
    }
}
