//! Const initializers as compile-time integer expressions (2026-12-02):
//! `as` casts between integer types, bitwise ops and shifts, on top of the
//! existing + - * / %. Added so DhruvaOS can derive kernel-config values
//! (`const SCHED_TICK_US: u32 = (1000000 / CONFIG_TICK_HZ) as u32;`) and
//! register masks without hand-computed literals.
//!
//! Safety rules locked in here: every intermediate must fit its type (the
//! same operation traps at run time), a shift must be below the type's
//! width and must not drop set bits, a cast must not truncate, and a
//! `static`'s link-time address is never folded.
use vani::{compile, compile_to_llvm};

fn errors(src: &str) -> Vec<String> {
    match compile(src) {
        Ok(_) => Vec::new(),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    }
}

/// The folded value appears in the IR as a typed immediate (`i32 N` /
/// `i64 N`, ending at a delimiter), not just as a substring somewhere.
fn has_immediate(ll: &str, want: i128) -> bool {
    ["i32", "i64"].iter().any(|t| {
        let pat = format!("{t} {want}");
        ll.match_indices(&pat).any(|(i, _)| {
            matches!(ll[i + pat.len()..].chars().next(), Some(' ' | '\n' | ',' | ')'))
        })
    })
}

fn folds_to(decls: &str, name: &str, want: i128) {
    // main returns the const so the value reaches the IR as an immediate
    let src = format!("{decls}\nfn main() -> i64 {{ return {name} as i64; }}\n");
    let errs = errors(&src);
    assert!(errs.is_empty(), "{src}\n{errs:?}");
    let ll = compile_to_llvm(&src).expect("compiles");
    assert!(has_immediate(&ll, want), "{name} should fold to {want}:\n{src}\n{ll}");
}

#[test]
fn cast_of_other_typed_const() {
    folds_to(
        "const HZ: i64 = 1000;\nconst US: u32 = (1000000 / HZ) as u32;",
        "US",
        1000,
    );
}

#[test]
fn bitwise_and_shift_masks() {
    folds_to("const M: u32 = (1 as u32) << (31 as u32);", "M", 2147483648);
    folds_to("const A: u32 = 0xF0;\nconst B: u32 = 0x0F;\nconst C: u32 = (A | B) ^ (0x3 as u32);", "C", 0xFC);
    folds_to("const D: i64 = 0x5A000000 | (2 << 16);", "D", 0x5A020000);
    folds_to("const E: i64 = 0xFF00 >> 8;", "E", 0xFF);
    folds_to("const F: i64 = 0xFF & 0x0F;", "F", 0x0F);
}

#[test]
fn literal_only_inner_expression_folds_at_i64() {
    folds_to("const T: u32 = (250000 * 4) as u32;", "T", 1000000);
}

#[test]
fn truncating_cast_rejected() {
    let e = errors("const BIG: i64 = 300;\nconst X: u8 = BIG as u8;\nfn main() -> i64 { return X as i64; }\n");
    assert!(e.iter().any(|m| m.contains("const 'X'") && m.contains("compile-time constant")), "{e:?}");
}

#[test]
fn intermediate_overflow_rejected() {
    // 0xFFFFFFFF + 1 overflows u32 even though the final value would fit
    let e = errors("const X: u32 = (0xFFFFFFFF as u32) + (1 as u32) - (1 as u32);\nfn main() -> i64 { return X as i64; }\n");
    assert!(e.iter().any(|m| m.contains("const 'X'")), "{e:?}");
}

#[test]
fn shift_out_of_range_or_dropping_bits_rejected() {
    let e = errors("const X: u32 = (1 as u32) << (32 as u32);\nfn main() -> i64 { return X as i64; }\n");
    assert!(e.iter().any(|m| m.contains("const 'X'")), "{e:?}");
    let e = errors("const Y: u32 = (0xFFFFFFFF as u32) << (4 as u32);\nfn main() -> i64 { return Y as i64; }\n");
    assert!(e.iter().any(|m| m.contains("const 'Y'")), "{e:?}");
}

#[test]
fn static_address_is_not_a_constant() {
    let e = errors("static BUF: [u8; 16];\nconst A: i64 = BUF;\nfn main() -> i64 { return A; }\n");
    assert!(e.iter().any(|m| m.contains("const 'A'")), "{e:?}");
    let e = errors("static BUF: [u8; 16];\nconst A: i64 = BUF + 4;\nfn main() -> i64 { return A; }\n");
    assert!(e.iter().any(|m| m.contains("const 'A'")), "{e:?}");
}

#[test]
fn function_call_still_rejected() {
    let e = errors("fn f() -> i64 { return 1; }\nconst A: i64 = f();\nfn main() -> i64 { return A; }\n");
    assert!(e.iter().any(|m| m.contains("const 'A'")), "{e:?}");
}

#[test]
fn const_may_reference_a_later_const() {
    // declaration order is module order under `use`; it must not matter
    let src = "const US: u32 = (1000000 / HZ) as u32;\nconst HZ: i64 = 500;\nfn main() -> i64 { return US as i64; }\n";
    assert!(errors(src).is_empty(), "{:?}", errors(src));
    let ll = compile_to_llvm(src).expect("compiles");
    assert!(has_immediate(&ll, 2000), "{ll}");
    // a genuine cycle still fails, once per const, without hanging
    let e = errors("const A: i64 = B + 1;\nconst B: i64 = A + 1;\nfn main() -> i64 { return A; }\n");
    assert!(e.iter().any(|m| m.contains("const 'A'")) && e.iter().any(|m| m.contains("const 'B'")), "{e:?}");
}

/// 2026-12-02: a rejected initializer says *why*, at the failing part.
#[test]
fn rejection_names_the_reason() {
    let cases: [(&str, &str); 8] = [
        ("const BIG: i64 = 300;\nconst SMALL: u8 = BIG as u8;", "300 does not fit in u8"),
        ("const MASK: u32 = (0xFFFFFFFF as u32) << (4 as u32);", "shifts set bits out of u32"),
        ("fn five() -> i64 { return 5; }\nconst F: i64 = five();", "function calls are not compile-time constants"),
        ("const A: i64 = 5;\nconst B: u32 = A + (1 as u32);", "'A' is i64, not u32; convert it with `A as u32`"),
        ("static BUF: [u8; 16];\nconst P: i64 = BUF + 4;", "'BUF' is a static"),
        ("const X: i64 = Y + 1;\nconst Y: i64 = X + 1;", "depend on each other in a cycle"),
        ("const D: i64 = 10 / (5 - 5);", "division by zero"),
        ("const S: u32 = (1 as u32) << (40 as u32);", "shift by 40: a u32 shift amount must be 0..31"),
    ];
    for (decls, want) in cases {
        let src = format!("{decls}\nfn main() -> i64 {{ return 0; }}\n");
        let e = errors(&src);
        assert!(e.iter().any(|m| m.contains(want)), "{src}\nwanted: {want}\ngot: {e:?}");
    }
}
