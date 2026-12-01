//! `static NAME: [u8; N];` (2026-12-01): zero-initialised, 16-aligned
//! module-level storage; NAME reads as the storage address (i64) and is
//! used with the mmio_read/write builtins. Added so freestanding and
//! hosted vani programs (DhruvaOS, DharaFS) can keep state without a C
//! runtime. Also locks in: a top-level const/static is never an
//! assignment target, and a static cannot be shadowed.
use vani::{compile, compile_to_c, compile_to_llvm};

const PROG: &str = r#"
static COUNTERS: [u8; 64];
fn bump(i: i64) -> u32 {
  let a: i64 = COUNTERS + i * 4;
  let v: u32 = mmio_read_u32(a) + (1 as u32);
  let _ = mmio_write_u32(a, v);
  return v;
}
fn main() -> i64 { return bump(0) as i64; }
"#;

#[test]
fn llvm_emits_zeroed_aligned_global_and_address_reads() {
    let ll = compile_to_llvm(PROG).expect("compiles to LLVM");
    assert!(
        ll.contains("@__vani_static_COUNTERS = internal global [64 x i8] zeroinitializer, align 16"),
        "storage definition missing:\n{ll}"
    );
    assert!(ll.contains("ptrtoint [64 x i8]* @__vani_static_COUNTERS to i64"), "address read missing");
}

#[test]
fn c_emits_zeroed_aligned_array_and_address_macro() {
    let c = compile_to_c(PROG).expect("compiles to C");
    assert!(c.contains("static unsigned char __vani_static_COUNTERS[64] __attribute__((aligned(16)));"), "{c}");
    assert!(c.contains("#define v_COUNTERS ((int64_t)(uintptr_t)__vani_static_COUNTERS)"), "{c}");
}

fn errors(src: &str) -> Vec<String> {
    match compile(src) {
        Ok(_) => Vec::new(),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    }
}

#[test]
fn static_must_be_a_byte_array() {
    let e = errors("static S: [u32; 8];\nfn main() -> i64 { return 0; }\n");
    assert!(e.iter().any(|m| m.contains("must be a byte array")), "{e:?}");
}

#[test]
fn static_is_not_an_assignment_target() {
    let e = errors("static S: [u8; 8];\nfn main() -> i64 { S = 5; return 0; }\n");
    assert!(e.iter().any(|m| m.contains("cannot assign to 'S'")), "{e:?}");
}

#[test]
fn const_is_not_an_assignment_target() {
    let e = errors("const C: i64 = 1;\nfn main() -> i64 { C = 5; return C; }\n");
    assert!(e.iter().any(|m| m.contains("cannot assign to 'C'")), "{e:?}");
}

#[test]
fn static_cannot_be_shadowed() {
    let e = errors("static S: [u8; 8];\nfn main() -> i64 { let S: i64 = 5; return S; }\n");
    assert!(e.iter().any(|m| m.contains("would shadow the static 'S'")), "{e:?}");
}

/// `ref_addr(r) -> i64` / `addr_ref(a) -> mut ref i64` (2026-12-01): the
/// bridge between typed buffers and address-based storage.
#[test]
fn ref_addr_and_addr_ref_lower_to_pointer_casts() {
    let src = r#"
static ARENA: [u8; 256];
fn scratch_get() -> mut ref i64 { return addr_ref(ARENA + 16); }
fn get_byte(buf: mut ref i64, off: u32) -> u32 { return mmio_read_u8(ref_addr(buf) + (off as i64)) as u32; }
fn main() -> i64 { return get_byte(scratch_get(), 5 as u32) as i64; }
"#;
    let ll = compile_to_llvm(src).expect("compiles to LLVM");
    assert!(ll.contains("inttoptr i64"), "addr_ref lowering missing");
    assert!(ll.contains("ptrtoint i64*"), "ref_addr lowering missing:\n{ll}");
    let c = compile_to_c(src).expect("compiles to C");
    assert!(c.contains("((int64_t*)(uintptr_t)("), "addr_ref C lowering missing");
    assert!(c.contains("((int64_t)(uintptr_t)("), "ref_addr C lowering missing");
}

#[test]
fn ref_addr_requires_a_reference() {
    let e = errors("fn main() -> i64 { return ref_addr(5); }\n");
    assert!(e.iter().any(|m| m.contains("ref_addr() requires")), "{e:?}");
}
