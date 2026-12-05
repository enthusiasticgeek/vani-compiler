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

/// 2026-12-01: an `#[inline]` callee is emitted alwaysinline, so the model
/// charges its body without the 5-cycle call overhead -- thin hardware
/// abstraction wrappers cost what they really cost.
#[test]
fn inline_callee_has_no_call_overhead() {
    let inl = "#[inline]\nfn w() -> i64 { return 1; }\n#[wcet(cycles=12)]\nfn f() -> i64 { return w(); }\nfn main() -> i64 { return f(); }\n";
    assert!(errors(inl).is_empty(), "{:?}", errors(inl));
    let call = "fn w() -> i64 { return 1; }\n#[wcet(cycles=12)]\nfn f() -> i64 { return w(); }\nfn main() -> i64 { return f(); }\n";
    assert!(errors(call).iter().any(|m| m.contains("'f' exceeds")), "{:?}", errors(call));  // inline: 11, call: 16
}

/// 2026-12-04: wrapping_add/_sub/_mul compile to a bare add/sub/mul, so
/// they are charged as unchecked arithmetic (2/2/4 cycles), never more
/// than the checked operator (2 + 3-cycle overflow guard). They used to
/// fall to the 10-cycle unknown-builtin catch-all, making the wrap-safe
/// form look twice as expensive and pushing DhruvaOS interrupt handlers
/// over budget when long-uptime counters were made wrap-safe.
#[test]
fn wrapping_arithmetic_costs_no_more_than_checked() {
    let f = |body: &str, n: u32| format!("#[wcet(cycles={n})]\nfn f(a: u32, b: u32) -> u32 {{ return {body}; }}\nfn main() -> i64 {{ return f(1 as u32, 2 as u32) as i64; }}\n");
    // checked `+`: 2 + 3 guard + operands + return = 12; wrapping: 9
    assert!(errors(&f("wrapping_add(a, b)", 9)).is_empty(), "{:?}", errors(&f("wrapping_add(a, b)", 9)));
    assert!(errors(&f("wrapping_sub(a, b)", 9)).is_empty(), "{:?}", errors(&f("wrapping_sub(a, b)", 9)));
    assert!(errors(&f("wrapping_mul(a, b)", 11)).is_empty(), "{:?}", errors(&f("wrapping_mul(a, b)", 11)));
    assert!(errors(&f("a + b", 11)).iter().any(|m| m.contains("'f' exceeds")), "{:?}", errors(&f("a + b", 11)));
    assert!(errors(&f("a + b", 12)).is_empty(), "{:?}", errors(&f("a + b", 12)));
}
