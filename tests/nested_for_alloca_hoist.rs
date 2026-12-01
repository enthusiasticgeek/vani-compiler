//! BUG-238 (2026-12-01): a `for` loop nested inside another loop emitted
//! its induction-variable alloca inside the outer loop body. LLVM's
//! mem2reg only promotes entry-block allocas, so each outer iteration
//! grew the stack (DhruvaOS: `while true { for t from 0 to 16 { .. } }` in
//! a task overflowed its 8 KB stack in about a second). Every alloca must
//! sit in the entry block.
use vani::compile_to_llvm;

/// Allocas of `@fn_<sym>` that are NOT in its entry block.
fn non_entry_allocas(ll: &str, sym: &str) -> Vec<String> {
    let mut lines = ll.lines().skip_while(|l| !(l.starts_with("define") && l.contains(&format!("@fn_{}(", sym))));
    let _define = lines.next().unwrap_or_else(|| panic!("no define for {sym} in:\n{ll}"));
    let mut in_entry = true;
    let mut bad = Vec::new();
    for l in lines {
        if l.starts_with('}') {
            break;
        }
        let t = l.trim_end();
        if !t.starts_with(' ') && t.ends_with(':') || (!t.starts_with(' ') && t.contains(":") && t.contains("; preds")) {
            if !t.starts_with("entry") {
                in_entry = false;
            }
            continue;
        }
        if !in_entry && t.contains("= alloca ") {
            bad.push(t.to_string());
        }
    }
    bad
}

#[test]
fn for_inside_while_hoists_its_induction_alloca() {
    let ll = compile_to_llvm(
        r#"
fn spin(n: i64) -> i64 {
  let total: i64 = 0;
  let k: i64 = 0;
  while k < n {
    for t from 0 to 16 {
      total = total + t;
    }
    k = k + 1;
  }
  return total;
}
fn main() -> i64 { return spin(3); }
"#,
    )
    .expect("compiles to LLVM");
    let bad = non_entry_allocas(&ll, "spin");
    assert!(bad.is_empty(), "allocas outside the entry block (stack grows per outer iteration): {bad:?}");
}

#[test]
fn for_inside_for_hoists_both_induction_allocas() {
    let ll = compile_to_llvm(
        r#"
fn grid(n: i64) -> i64 {
  let total: i64 = 0;
  for a from 0 to 8 {
    for b from 0 to 8 {
      total = total + a * b + n;
    }
  }
  return total;
}
fn main() -> i64 { return grid(1); }
"#,
    )
    .expect("compiles to LLVM");
    let bad = non_entry_allocas(&ll, "grid");
    assert!(bad.is_empty(), "allocas outside the entry block: {bad:?}");
}
