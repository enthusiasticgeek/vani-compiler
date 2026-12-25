//! Literal typing (2026-12-24): array-literal elements obey the same
//! no-loss rule as `let`; literals adapt inside `wrapping_*`; an operator
//! on two literals folds exactly (`1 << 63` into u64) without changing
//! the type of any expression that already compiled.

use vani::{compile, compile_to_llvm};

fn errors(src: &str) -> Vec<String> {
    match compile(src) {
        Ok(_) => Vec::new(),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    }
}

fn main_body(body: &str) -> String {
    format!("fn main() -> i64 {{\n  {}\n  return 0;\n}}\n", body)
}

#[test]
fn out_of_range_array_literal_elements_are_rejected() {
    for body in [
        "let a: [u8; 3] = [1, 2, 300];",
        "let a: [i8; 2] = [1, -200];",
        "let a: [u8; 2] = [1, -1];",
    ] {
        let e = errors(&main_body(body));
        assert!(e.iter().any(|m| m.contains("does not implicitly convert")), "{}: {:?}", body, e);
    }
}

#[test]
fn in_range_and_widening_array_literals_still_compile() {
    for body in [
        "let a: [u8; 3] = [0, 128, 255];",
        "let a: [i8; 2] = [-128, 127];",
        "let a: [f32; 2] = [1.5, 2.5];",
        "let x: u8 = 3; let a: [i64; 2] = [x, 4];",
    ] {
        assert!(errors(&main_body(body)).is_empty(), "{}: {:?}", body, errors(&main_body(body)));
    }
}

#[test]
fn literals_adapt_to_the_other_wrapping_argument() {
    for body in [
        "let a: u8 = 250; let b: u8 = wrapping_add(a, 10);",
        "let x: i32 = 5; let y: i32 = wrapping_mul(x, -2228);",
        "let x: i32 = 5; let y: i32 = wrapping_mul(x, 0 - 2228);",
        "let x: u16 = 9; let y: u16 = wrapping_sub(3, x);",
    ] {
        assert!(errors(&main_body(body)).is_empty(), "{}: {:?}", body, errors(&main_body(body)));
    }
    for body in [
        "let a: u8 = 1; let b: u8 = wrapping_sub(a, 300);",
        "let a: u8 = 1; let b: u8 = wrapping_sub(a, -1);",
    ] {
        let e = errors(&main_body(body));
        assert!(e.iter().any(|m| m.contains("cannot be represented")), "{}: {:?}", body, e);
    }
}

#[test]
fn literal_operator_literal_folds_exactly() {
    assert!(errors(&main_body("let z: u64 = 1 << 63;")).is_empty());
    assert!(errors(&main_body("let z: u64 = 18446744073709551615 >> 4;")).is_empty());
    let e = errors(&main_body("let z: i64 = 1 << 63;"));
    assert!(e.iter().any(|m| m.contains("cannot be represented as i64")), "{:?}", e);
    assert!(!errors(&main_body("let z: i64 = 10 / 0;")).is_empty());
    assert!(!errors(&main_body("let z: i64 = 1 << 64;")).is_empty());
    assert!(!errors(&main_body("let z: u8 = 3 * 100;")).is_empty());
}

#[test]
fn folded_literal_that_fits_i64_keeps_i64_arithmetic() {
    // `1000 * 1000` must stay an i64 constant: if it adapted to the u32
    // operand, this multiply would move from i64 to u32 arithmetic.
    let src = main_body("let x: u32 = 5000; let y: i64 = x * (1000 * 1000); print y;");
    let ir = compile_to_llvm(&src).expect("compiles");
    assert!(ir.lines().any(|l| l.contains("mul i64") && l.contains("1000000")), "expected an i64 multiply by the folded 1000000:\n{}", ir);
    assert!(!ir.contains("mul i32") && !ir.contains("umul.with.overflow.i32"), "multiply narrowed to u32");
}

#[test]
fn literal_if_branch_takes_the_other_branch_type() {
    let ok = "fn room(p: u64, n: u64) -> u64 { return if p > n { 0 } else { n - p }; }\n\
              fn pick(c: bool, x: u8) -> u8 { return if c { x } else { 255 }; }\n\
              fn neg(c: bool, x: i16) -> i16 { return if c { -1 } else { x }; }\n\
              fn main() -> i64 { return 0; }\n";
    assert!(errors(ok).is_empty(), "{:?}", errors(ok));
    let bad = "fn f(c: bool, x: u8) -> u8 { return if c { x } else { 256 }; }\nfn main() -> i64 { return 0; }\n";
    assert!(errors(bad).iter().any(|m| m.contains("cannot be represented as u8")), "{:?}", errors(bad));
    let neg_unsigned = "fn f(c: bool, x: u32) -> u32 { return if c { -1 } else { x }; }\nfn main() -> i64 { return 0; }\n";
    assert!(!errors(neg_unsigned).is_empty());
}
