//! WCET model soundness (2026-12-01): calls inside `if`/`match`/block
//! *expressions* must be costed. They used to fall through to a flat
//! 5-cycle estimate, so `let x = if c { heavy() } else { 0 };` passed a
//! `#[wcet]` budget that `if c { x = heavy(); }` correctly failed. Found
//! porting DhruvaOS's UART TX queue: the budgeted path's real work sat
//! inside an if-expression and was never counted.
use vani::compile;

fn errors(src: &str) -> Vec<String> {
    match compile(src) {
        Ok(_) => Vec::new(),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    }
}

const HEAVY: &str = r#"
fn heavy() -> i64 {
  let s: i64 = 0;
  for i from 0 to 100 { s = s + 1; }
  return s;
}
"#;

#[test]
fn call_in_if_expression_is_costed() {
    let src = format!("{HEAVY}#[wcet(cycles=50)]\nfn f(c: bool) -> i64 {{ let x: i64 = if c {{ heavy() }} else {{ 0 }}; return x; }}\nfn main() -> i64 {{ return f(true); }}\n");
    let e = errors(&src);
    assert!(e.iter().any(|m| m.contains("'f' exceeds its `#[wcet(cycles=50)]`")), "{e:?}");
}

#[test]
fn if_expression_takes_the_costlier_branch() {
    // the cheap branch must not mask the expensive one, in either position
    let src = format!("{HEAVY}#[wcet(cycles=50)]\nfn f(c: bool) -> i64 {{ return if c {{ 0 }} else {{ heavy() }}; }}\nfn main() -> i64 {{ return f(true); }}\n");
    assert!(errors(&src).iter().any(|m| m.contains("'f' exceeds")), "{:?}", errors(&src));
}

#[test]
fn cheap_if_expression_still_fits() {
    let src = "#[wcet(cycles=50)]\nfn f(c: bool) -> i64 { return if c { 1 } else { 2 }; }\nfn main() -> i64 { return f(true); }\n";
    assert!(errors(src).is_empty(), "{:?}", errors(src));
}
