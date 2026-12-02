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
