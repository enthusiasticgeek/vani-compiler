//! Reference soundness fixes (2026-12-01), found porting DhruvaOS to vani.
//!
//! 1. A function returning `mut ref T` skipped the return-ref elision rule
//!    entirely -- including recording which parameter the result borrows
//!    from -- so `let r = pick(mut ref local); return r;` returned a
//!    dangling reference. The same code with `ref` was rejected.
//! 2. A by-value parameter counted as "outlives the call" in the return
//!    escape check, so `return ref a` (a: [u8; 4]) dangled.
//! 3. `mut ref T` now coerces to `ref T` (dropping write access is always
//!    safe); before, every typed view needed a mut and a non-mut twin.
//! 4. A zero-ref-param ref return is allowed for both `ref` and `mut ref`
//!    (it can only point at static storage; escaping locals is caught at
//!    the return). It used to be rejected for `ref` only.
use vani::{compile, compile_to_c, compile_to_llvm};

fn errors(src: &str) -> Vec<String> {
    match compile(src) {
        Ok(_) => Vec::new(),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    }
}

#[test]
fn mut_ref_returned_through_a_helper_cannot_escape_a_local() {
    let src = r#"
fn pick(x: mut ref i64) -> mut ref i64 { return x; }
fn bad(p: mut ref i64) -> mut ref i64 {
  let v: i64 = 1;
  let r: mut ref i64 = pick(mut ref v);
  return r;
}
fn main() -> i64 { let z: i64 = 0; let _q: mut ref i64 = bad(mut ref z); return 0; }
"#;
    assert!(errors(src).iter().any(|m| m.contains("ref to local binding 'v' escapes")), "{:?}", errors(src));
}

#[test]
fn by_value_parameter_does_not_outlive_the_call() {
    let src = "fn f(a: [u8; 4]) -> ref [u8; 4] { return ref a; }\nfn main() -> i64 { return 0; }\n";
    assert!(errors(src).iter().any(|m| m.contains("'a' escapes")), "{:?}", errors(src));
}

#[test]
fn passing_through_a_ref_parameter_is_still_fine() {
    let src = r#"
fn pick(x: mut ref i64) -> mut ref i64 { return x; }
fn ok(p: mut ref i64) -> mut ref i64 { let r: mut ref i64 = pick(p); return r; }
fn main() -> i64 { let z: i64 = 7; let q: mut ref i64 = ok(mut ref z); return 0; }
"#;
    assert!(errors(src).is_empty(), "{:?}", errors(src));
}

#[test]
fn mut_ref_two_ref_params_is_ambiguous_like_ref() {
    let src = "fn f(a: mut ref i64, b: mut ref i64) -> mut ref i64 { return a; }\nfn main() -> i64 { return 0; }\n";
    assert!(errors(src).iter().any(|m| m.contains("exactly one ref parameter")), "{:?}", errors(src));
}

const COERCE: &str = r#"
static ARENA: [u8; 128];
fn sum4(v: ref [u8; 64]) -> i64 { return (v[0] as i64) + (v[1] as i64) + (v[2] as i64) + (v[3] as i64); }
fn view(base: mut ref i64, off: i64) -> ref [u8; 64] { return addr_bytes(ref_addr(base) + off, 64); }
fn ro() -> ref [u8; 64] { return addr_bytes(ARENA + 64, 64); }
fn main() -> i64 {
  let w: mut ref [u8; 64] = addr_bytes(ARENA, 64);
  w[0] = 1 as u8; w[1] = 2 as u8; w[2] = 3 as u8; w[3] = 4 as u8;
  let a: i64 = sum4(w);
  let r: ref [u8; 64] = w;
  let b: mut ref i64 = addr_ref(ARENA);
  let v: ref [u8; 64] = view(b, 0);
  return a + sum4(r) + (v[3] as i64) + (ro()[0] as i64);
}
"#;

#[test]
fn mut_ref_coerces_to_ref_in_args_lets_and_returns() {
    assert!(errors(COERCE).is_empty(), "{:?}", errors(COERCE));
    compile_to_llvm(COERCE).expect("LLVM");
    compile_to_c(COERCE).expect("C");
}

#[test]
fn coercion_does_not_grant_write_access_or_go_the_other_way() {
    let write = "static S: [u8; 16];\nfn main() -> i64 { let w: mut ref [u8; 16] = addr_bytes(S, 16); let r: ref [u8; 16] = w; r[0] = 1 as u8; return 0; }\n";
    assert!(!errors(write).is_empty(), "writing through a downgraded ref must be rejected");
    let up = "static S: [u8; 16];\nfn main() -> i64 { let r: ref [u8; 16] = addr_view(S, 16); let w: mut ref [u8; 16] = r; return 0; }\n";
    assert!(!errors(up).is_empty(), "ref -> mut ref must be rejected");
}

// 2026-12-24: call-argument aliasing through field paths and reborrows.
const ALIAS_PRELUDE: &str = r#"
struct S { v: Vec<i64>, w: Vec<i64> }
fn f(x: mut ref Vec<i64>, y: mut ref Vec<i64>) -> i64 { let _ = push(x, 1); return len(y) as i64; }
fn g(x: ref Vec<i64>, y: mut ref Vec<i64>) -> i64 { let _ = push(y, 1); return len(x) as i64; }
fn k(x: ref Vec<i64>, y: ref Vec<i64>) -> i64 { return len(x) as i64 + len(y) as i64; }
"#;

fn alias_errors(body: &str) -> Vec<String> {
    let src = format!(
        "{}fn main() -> i64 {{\n  let s: S = S {{ v: vec_with_capacity(4), w: vec_with_capacity(4) }};\n  {}\n  return 0;\n}}\n",
        ALIAS_PRELUDE, body
    );
    errors(&src).into_iter().filter(|m| m.contains("argument list aliases")).collect()
}

#[test]
fn two_mut_borrows_of_the_same_field_are_rejected() {
    assert!(!alias_errors("print f(mut ref s.v, mut ref s.v);").is_empty());
    assert!(!alias_errors("print g(ref s.v, mut ref s.v);").is_empty());
}

#[test]
fn disjoint_fields_and_shared_borrows_are_accepted() {
    assert!(alias_errors("print f(mut ref s.v, mut ref s.w);").is_empty());
    assert!(alias_errors("print k(ref s.v, ref s.v);").is_empty());
}

#[test]
fn a_mut_ref_vec_parameter_passed_twice_is_rejected() {
    let src = format!(
        "{}fn h(x: mut ref Vec<i64>) -> i64 {{ return f(x, x); }}\nfn main() -> i64 {{ return 0; }}\n",
        ALIAS_PRELUDE
    );
    assert!(errors(&src).iter().any(|m| m.contains("argument list aliases 'x'")), "{:?}", errors(&src));
    // Two shared reborrows of it are fine.
    let ok = format!(
        "{}fn h(x: mut ref Vec<i64>) -> i64 {{ return k(x, x); }}\nfn main() -> i64 {{ return 0; }}\n",
        ALIAS_PRELUDE
    );
    assert!(errors(&ok).is_empty(), "{:?}", errors(&ok));
}

#[test]
fn one_byte_buffer_as_mut_and_shared_argument_is_rejected() {
    // 2026-12-25: was a warning while DhruvaOS migrated; now an error.
    let src = r#"
fn cp(d: mut ref [u8; 8], s: ref [u8; 8]) -> i64 { d[0] = s[1]; return 0; }
fn h(b: mut ref [u8; 8]) -> i64 { return cp(b, b); }
fn main() -> i64 { return 0; }
"#;
    assert!(errors(src).iter().any(|m| m.contains("argument list aliases 'b'")), "{:?}", errors(src));
    let raw = r#"
fn cp(d: mut ref i64, s: ref i64) -> i64 { return 0; }
fn h(b: mut ref i64) -> i64 { return cp(b, b); }
fn main() -> i64 { return 0; }
"#;
    assert!(errors(raw).iter().any(|m| m.contains("argument list aliases 'b'")), "{:?}", errors(raw));
    // Disjoint constant slices of the buffer stay allowed.
    let ok = r#"
fn cp(d: mut ref [u8], s: ref [u8]) -> i64 { d[0] = s[0]; return 0; }
fn h(b: mut ref [u8; 8]) -> i64 { return cp(slice(b, 0, 4), slice(b, 4, 8)); }
fn main() -> i64 { return 0; }
"#;
    assert!(errors(ok).is_empty(), "{:?}", errors(ok));
}

#[test]
fn mut_ref_vec_parameters_are_noalias_in_llvm_ir() {
    let src = format!(
        "{}fn a(x: [u8; 4], y: mut ref [u8; 4]) -> i64 {{ y[0] = x[0]; return 0; }}\nfn main() -> i64 {{ return 0; }}\n",
        ALIAS_PRELUDE
    );
    let ir = compile_to_llvm(&src).expect("compiles");
    let f_line = ir.lines().find(|l| l.starts_with("define") && l.contains("@fn_f(")).expect("fn_f");
    assert_eq!(f_line.matches("noalias").count(), 2, "{}", f_line);
    let g_line = ir.lines().find(|l| l.starts_with("define") && l.contains("@fn_g(")).expect("fn_g");
    // Shared `ref Vec` params are noalias too (2026-12-25).
    assert_eq!(g_line.matches("noalias").count(), 2, "{}", g_line);
    let a_line = ir.lines().find(|l| l.starts_with("define") && l.contains("@fn_a(")).expect("fn_a");
    // No callers: nothing can pass it an aliasing pointer (2026-12-25).
    assert_eq!(a_line.matches("noalias").count(), 1, "{}", a_line);
}

fn define_line(ir: &str, f: &str) -> String {
    ir.lines().find(|l| l.starts_with("define") && l.contains(&format!("@fn_{}(", f))).expect(f).to_string()
}

#[test]
fn non_vec_ref_params_are_noalias_only_when_every_caller_passes_own_storage() {
    let src = r#"
static BUF: [u8; 16];
fn cp(d: mut ref [u8; 8], s: ref [u8; 8]) -> i64 { d[0] = s[1]; return 0; }
fn mid(d: mut ref [u8; 8], s: ref [u8; 8]) -> i64 { return cp(d, s); }
fn cp2(d: mut ref [u8; 8], s: ref [u8; 8]) -> i64 { d[0] = s[1]; return 0; }
fn mid2(d: mut ref [u8; 8], s: ref [u8; 8]) -> i64 { return cp2(d, s); }
fn raw(d: mut ref i64, s: ref i64) -> i64 { let _ = buf_x(d); let _ = buf_y(s); return 0; }
fn buf_x(d: mut ref i64) -> i64 { return 0; }
fn buf_y(d: ref i64) -> i64 { return 0; }
fn byval(x: [u8; 8], y: mut ref [u8; 8]) -> i64 { y[0] = x[1]; return 0; }
fn main() -> i64 {
  let a: [u8; 8] = [0; 8];
  let b: [u8; 8] = [1; 8];
  let _ = mid(mut ref a, ref b);
  let _ = mid2(mut ref a, ref b);
  let _ = mid2(addr_bytes(BUF, 8), ref b);
  let _ = raw(addr_ref(BUF), addr_ref(BUF + 4));
  let _ = byval(a, mut ref a);
  return 0;
}
"#;
    let ir = compile_to_llvm(src).expect("compiles");
    // Own locals all the way down: both levels keep noalias.
    assert_eq!(define_line(&ir, "mid").matches("noalias").count(), 2);
    assert_eq!(define_line(&ir, "cp").matches("noalias").count(), 2);
    // One caller passes an address: mid2's `d` loses it, and so does cp2's.
    let m2 = define_line(&ir, "mid2");
    assert!(m2.contains("* %arg_d") && !m2.contains("noalias %arg_d"), "{}", m2);
    let c2 = define_line(&ir, "cp2");
    assert!(!c2.contains("noalias %arg_d") && c2.contains("noalias %arg_s"), "{}", c2);
    // Fabricated addresses never get noalias, nor what they flow into.
    assert!(!define_line(&ir, "raw").contains("noalias"));
    assert!(!define_line(&ir, "buf_x").contains("noalias"));
    // One binding passed by value and by reference in one call.
    assert!(!define_line(&ir, "byval").contains("noalias"));
}

#[test]
fn a_reference_local_counts_as_its_source_buffer_in_a_call() {
    // 2026-12-25 (adversarial testing): `let q = p;` then `h(q, p)` passed
    // one buffer as mut and shared; Vec params are noalias, so this was UB.
    let vec_alias = r#"
fn h(d: mut ref Vec<i64>, s: ref Vec<i64>) -> i64 { let b: i64 = s[0]; d[0] = 99; return b + s[0]; }
fn g(p: mut ref Vec<i64>) -> i64 { let q: mut ref Vec<i64> = p; return h(q, p); }
fn main() -> i64 { return 0; }
"#;
    assert!(errors(vec_alias).iter().any(|m| m.contains("argument list aliases 'p'")), "{:?}", errors(vec_alias));
    let arr_alias = r#"
fn h(d: mut ref [u8; 4], s: ref [u8; 4]) -> i64 { d[0] = s[1]; return 0; }
fn g(p: mut ref [u8; 4]) -> i64 { let q: mut ref [u8; 4] = p; let r: mut ref [u8; 4] = q; return h(r, p); }
fn main() -> i64 { return 0; }
"#;
    assert!(errors(arr_alias).iter().any(|m| m.contains("argument list aliases 'p'")), "{:?}", errors(arr_alias));
    // Overlapping slices stored in locals.
    let slices = r#"
fn h(d: mut ref [u8], s: ref [u8]) -> i64 { d[0] = s[0]; return 0; }
fn main() -> i64 { let a: [u8; 8] = [0; 8]; let s1: mut ref [u8] = slice(mut ref a, 0, 4); let s2: ref [u8] = slice(ref a, 2, 6); return h(s1, s2); }
"#;
    assert!(!errors(slices).is_empty());
    // Still allowed: inline disjoint sub-slices, and a reference copy used
    // next to raw pointer arithmetic on the same buffer (DhruvaOS pattern).
    let ok = r#"
fn h(d: mut ref [u8], s: ref [u8]) -> i64 { d[0] = s[0]; return 0; }
fn k(a: mut ref i64, b: mut ref i64) -> i64 { return 0; }
fn g(kbuf: mut ref i64) -> i64 {
  let pass: mut ref i64 = kbuf;
  let salt: mut ref i64 = addr_ref(ref_addr(kbuf) + 32);
  return k(pass, salt);
}
fn main() -> i64 { let a: [u8; 8] = [0; 8]; return h(slice(mut ref a, 4, 8), slice(ref a, 0, 4)); }
"#;
    assert!(errors(ok).is_empty(), "{:?}", errors(ok));
}

// 2026-12-26: four ways to keep using a Vec's buffer after it is freed
// or reallocated, all accepted before.
#[test]
fn slice_of_a_vec_blocks_push_while_live() {
    let src = "fn main() -> i64 { let v: Vec<u8> = vec(); v.push(1); let s = slice(ref v, 0, 1); v.push(2); print s[0]; return 0; }\n";
    assert!(errors(src).iter().any(|m| m.contains("cannot mutably borrow 'v'")), "{:?}", errors(src));
    // A slice of a slice borrows the same root.
    let src2 = "fn main() -> i64 { let v: Vec<u8> = vec(); v.push(1); let r: ref [u8] = slice(ref v, 0, 1); let q: ref [u8] = slice(r, 0, 1); v.push(2); print q[0]; return 0; }\n";
    assert!(errors(src2).iter().any(|m| m.contains("cannot mutably borrow 'v'")), "{:?}", errors(src2));
}

#[test]
fn assigning_or_index_assigning_a_shared_borrowed_binding_is_rejected() {
    let src = "fn main() -> i64 { let v: Vec<u8> = vec(); v.push(1); let r: ref Vec<u8> = ref v; v = vec(); print r[0]; return 0; }\n";
    assert!(errors(src).iter().any(|m| m.contains("cannot assign to 'v' while it is borrowed by 'r'")), "{:?}", errors(src));
    let src2 = "fn main() -> i64 { let v: Vec<u8> = vec(); v.push(1); let r: ref [u8] = slice(ref v, 0, 1); v[0] = 5; print r[0]; return 0; }\n";
    assert!(errors(src2).iter().any(|m| m.contains("cannot index-assign to 'v' while it is borrowed by 'r'")), "{:?}", errors(src2));
}

#[test]
fn mutating_a_vec_inside_its_own_for_in_ref_loop_is_rejected() {
    let src = "fn main() -> i64 { let v: Vec<u8> = vec(); v.push(1); for x in ref v { v.push(x); } return 0; }\n";
    assert!(
        errors(src).iter().any(|m| m.contains("by the enclosing `for .. in ref` loop")),
        "{:?}",
        errors(src)
    );
    // Reading it, or mutating a different Vec, stays legal; so does
    // mutating it after the loop.
    let ok = "fn main() -> i64 { let v: Vec<u8> = vec(); v.push(1); let w: Vec<u8> = vec(); for x in ref v { w.push(x + v[0]); } v.push(3); return len(w) as i64; }\n";
    assert!(errors(ok).is_empty(), "{:?}", errors(ok));
}
