//! `len` is a contextual keyword (2026-12-01): the builtin only when `(`
//! follows. It used to be reserved everywhere, so `let len: i64 = ..` (or a
//! parameter named `len`) failed with a cascade of "expected identifier"
//! errors -- DhruvaOS code had to rename every such variable.
use vani::{compile, compile_to_c, compile_to_llvm};

const SRC: &str = r#"
struct P { len: i64 }
fn f(len: i64) -> i64 { let n: i64 = len + 1; return n; }
fn main() -> i64 {
  let len: i64 = 3;
  let xs: Vec<i64> = vec(1, 2, 3, 4);
  let p: P = P { len: 5 };
  return f(len) + (len(xs) as i64) + p.len + (xs.len() as i64) - 4;
}
"#;

#[test]
fn len_is_an_identifier_unless_called() {
    if let Err(d) = compile(SRC) {
        panic!("{:?}", d.iter().map(|x| x.message.clone()).collect::<Vec<_>>());
    }
    compile_to_llvm(SRC).expect("LLVM");
    compile_to_c(SRC).expect("C");
}

#[test]
fn len_builtin_with_space_before_paren_still_works() {
    let src = "fn main() -> i64 { let xs: Vec<i64> = vec(1, 2); return len (xs) as i64; }\n";
    assert!(compile(src).is_ok());
}

/// `join` / `detach` / `cancel` (2026-12-01): task operations only in the
/// `<kw> <task-name>` shape; ordinary identifiers otherwise.
#[test]
fn task_words_are_identifiers_outside_task_statements() {
    let src = "fn f(cancel: i64, join: i64) -> i64 { let detach: i64 = cancel + join; return (detach as u32) as i64; }\nfn main() -> i64 { let cancel: i64 = 1; return f(cancel, 2); }\n";
    if let Err(d) = compile(src) {
        panic!("{:?}", d.iter().map(|x| x.message.clone()).collect::<Vec<_>>());
    }
}
