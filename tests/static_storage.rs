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

/// `addr_bytes(a, N) -> mut ref [u8; N]`, `addr_view(a, N) -> ref [u8; N]`,
/// `str_addr(s) -> i64` (2026-12-01): typed byte-array views at an address
/// and a string's byte address -- they replaced DhruvaOS's last asm
/// identity-cast shims (u32_to_marr256, ptr_view64/256, str_to_u32).
const VIEWS: &str = r#"
static ARENA: [u8; 512];
fn view(base: mut ref i64, off: i64) -> ref [u8; 64] { return addr_view(ref_addr(base) + off, 64); }
fn wview(off: i64) -> mut ref [u8; 256] { return addr_bytes(ARENA + off, 256); }
fn main() -> i64 {
  let w: mut ref [u8; 256] = wview(8);
  w[3] = 42 as u8;
  let b: mut ref i64 = addr_ref(ARENA);
  let v: ref [u8; 64] = view(b, 8);
  if mmio_read_u8(str_addr("hi")) != (104 as u8) { return 9; }
  return v[3] as i64;
}
"#;

#[test]
fn addr_bytes_view_and_str_addr_lower_to_casts() {
    let ll = compile_to_llvm(VIEWS).expect("compiles to LLVM");
    assert!(ll.contains("to [64 x i8]*"), "addr_view lowering missing:\n{ll}");
    assert!(ll.contains("to [256 x i8]*"), "addr_bytes lowering missing");
    assert!(ll.contains("ptrtoint i8*"), "str_addr lowering missing");
    let c = compile_to_c(VIEWS).expect("compiles to C");
    assert!(c.contains("(uintptr_t)(\"hi\")") || c.contains("(uintptr_t)("), "{c}");
}

#[test]
fn addr_bytes_length_must_be_a_positive_literal() {
    let e = errors("fn main() -> i64 { let n: i64 = 4; let r: mut ref [u8; 4] = addr_bytes(0, n); return 0; }\n");
    assert!(e.iter().any(|m| m.contains("positive integer literal")), "{e:?}");
    let e = errors("fn main() -> i64 { let r: mut ref [u8; 4] = addr_bytes(0, 0); return 0; }\n");
    assert!(e.iter().any(|m| m.contains("positive integer literal")), "{e:?}");
    let e = errors("fn main() -> i64 { return str_addr(5); }\n");
    assert!(!e.is_empty(), "str_addr(5) must be rejected");
}

/// Escape analysis (2026-12-01 fix): a scalar element read or a numeric
/// cast through a borrowed array is a plain value, not an escaping ref --
/// but returning the ref itself must still be rejected.
#[test]
fn scalar_reads_through_a_borrow_do_not_escape() {
    let ok = "fn first(base: ref [u8; 8]) -> ref [u8; 8] { return base; }\n\
              fn main() -> i64 { let a: [u8; 8] = [7 as u8; 8]; let v: ref [u8; 8] = first(ref a); return v[3] as i64; }\n";
    assert!(errors(ok).is_empty(), "{:?}", errors(ok));
    let bad = "fn first(base: ref [u8; 8]) -> ref [u8; 8] { return base; }\n\
               fn leak(p: ref [u8; 8]) -> ref [u8; 8] { let a: [u8; 8] = [p[0]; 8]; let v: ref [u8; 8] = first(ref a); return v; }\n\
               fn main() -> i64 { return 0; }\n";
    assert!(errors(bad).iter().any(|m| m.contains("ref to local binding 'a' escapes")), "{:?}", errors(bad));
}

/// `memory_barrier() -> i64` (2026-12-01): a full hardware barrier -- LLVM
/// `fence seq_cst` (DMB), C `__sync_synchronize()`. DhruvaOS uses it around
/// VideoCore mailbox calls, which the asm did with cp15 c7,c10,5.
#[test]
fn memory_barrier_lowers_to_a_fence() {
    let src = "fn main() -> i64 { let _ = mmio_write_u32(4096, 1 as u32); let _ = memory_barrier(); return 0; }\n";
    let ll = compile_to_llvm(src).expect("compiles to LLVM");
    assert!(ll.contains("fence seq_cst"), "{ll}");
    let c = compile_to_c(src).expect("compiles to C");
    assert!(c.contains("__sync_synchronize()"), "{c}");
    let e = errors("fn main() -> i64 { return memory_barrier(1); }\n");
    assert!(e.iter().any(|m| m.contains("takes no arguments")), "{e:?}");
}

/// `static NAME: [u8; N] = [..];` (2026-12-01): initial bytes (at most N,
/// rest zero) -- e.g. DhruvaOS's console font, formerly .byte tables in asm.
#[test]
fn static_initializer_emits_constant_bytes() {
    let src = "static T: [u8; 4] = [1, 0x41, 255];\nfn main() -> i64 { return mmio_read_u8(T + 1) as i64; }\n";
    let ll = compile_to_llvm(src).expect("compiles to LLVM");
    assert!(ll.contains(r#"@__vani_static_T = internal global [4 x i8] c"\01\41\FF\00", align 16"#), "{ll}");
    let c = compile_to_c(src).expect("compiles to C");
    assert!(c.contains("static unsigned char __vani_static_T[4] __attribute__((aligned(16))) = {1,65,255};"), "{c}");
    let e = errors("static T: [u8; 2] = [1, 2, 3];\nfn main() -> i64 { return 0; }\n");
    assert!(e.iter().any(|m| m.contains("initializer has 3 bytes")), "{e:?}");
    let e = errors("static T: [u8; 2] = [256];\nfn main() -> i64 { return 0; }\n");
    assert!(e.iter().any(|m| m.contains("0..=255")), "{e:?}");
}

/// `#[no_mangle] static NAME: ...` (2026-12-01): a global symbol named
/// exactly NAME, so assembly (e.g. a fault handler with no usable stack)
/// can address vani-owned storage directly.
#[test]
fn no_mangle_static_is_a_global_symbol() {
    let src = "#[no_mangle]\nstatic capture_flag: [u8; 16];\nfn main() -> i64 { return mmio_read_u32(capture_flag) as i64; }\n";
    let ll = compile_to_llvm(src).expect("compiles to LLVM");
    assert!(ll.contains("@capture_flag = global [16 x i8] zeroinitializer, align 16"), "{ll}");
    assert!(ll.contains("ptrtoint [16 x i8]* @capture_flag to i64"), "{ll}");
    let c = compile_to_c(src).expect("compiles to C");
    assert!(c.contains("\nunsigned char capture_flag[16] __attribute__((aligned(16)));"), "{c}");
}

/// `atomic_cas_u32(addr, expected, desired) -> u32` (2026-12-01): returns
/// the old value; stores `desired` iff old == expected. LLVM cmpxchg
/// (LDREX/STREX on ARMv6K), C __sync_val_compare_and_swap. DhruvaOS's
/// lock-free console-ring reservation (formerly asm) uses it.
#[test]
fn atomic_cas_u32_lowers_to_cmpxchg() {
    let src = "static C: [u8; 16];\nfn main() -> i64 { return atomic_cas_u32(C, 0 as u32, 7 as u32) as i64; }\n";
    let ll = compile_to_llvm(src).expect("compiles to LLVM");
    assert!(ll.contains("cmpxchg volatile i32*") && ll.contains("seq_cst seq_cst"), "{ll}");
    assert!(ll.contains("extractvalue { i32, i1 }"), "{ll}");
    let c = compile_to_c(src).expect("compiles to C");
    assert!(c.contains("__sync_val_compare_and_swap((volatile uint32_t*)"), "{c}");
    let e = errors("fn main() -> i64 { return atomic_cas_u32(0, 1 as u32) as i64; }\n");
    assert!(e.iter().any(|m| m.contains("expects 3 arguments")), "{e:?}");
}

/// `f as i64` / `a as fn(..) -> R` (2026-12-01): a function value and its
/// code address convert both ways, so a freestanding program can keep
/// callbacks in static storage (DhruvaOS's DHDL registry and radio driver
/// tables, formerly asm) and call them back with the right type.
#[test]
fn fn_values_cast_to_and_from_i64() {
    let src = r#"
fn twice(x: u32) -> i64 { return (x as i64) * 2; }
fn via(f: fn(u32) -> i64, v: u32) -> i64 {
  let a: i64 = f as i64;
  let g: fn(u32) -> i64 = a as fn(u32) -> i64;
  return g(v);
}
fn main() -> i64 { return via(twice, 21 as u32); }
"#;
    let ll = compile_to_llvm(src).expect("compiles to LLVM");
    assert!(ll.contains("ptrtoint i64 (i32)*"), "{ll}");
    assert!(ll.contains("to i64 (i32)*"), "{ll}");
    let c = compile_to_c(src).expect("compiles to C");
    assert!(c.contains("((int64_t)(uintptr_t)("), "{c}");
    // other non-numeric casts stay rejected
    let e = errors("fn f() -> i64 { return 1; }\nfn main() -> i64 { let a: i32 = f as i32; return a as i64; }\n");
    assert!(e.iter().any(|m| m.contains("cannot cast")), "{e:?}");
}

/// `#[align(N)] static ...` (2026-12-01): alignment beyond the default 16 --
/// e.g. a BCM2835 DMA control block must be 32-byte aligned. Combines with
/// `#[no_mangle]`.
#[test]
fn align_attribute_sets_static_alignment() {
    let src = "#[align(32)]\nstatic CB: [u8; 32];\n#[no_mangle]\n#[align(64)]\nstatic shared_cb: [u8; 64];\nfn main() -> i64 { return mmio_read_u32(CB) as i64 + mmio_read_u32(shared_cb) as i64; }\n";
    let ll = compile_to_llvm(src).expect("compiles to LLVM");
    assert!(ll.contains("@__vani_static_CB = internal global [32 x i8] zeroinitializer, align 32"), "{ll}");
    assert!(ll.contains("@shared_cb = global [64 x i8] zeroinitializer, align 64"), "{ll}");
    let c = compile_to_c(src).expect("compiles to C");
    assert!(c.contains("__vani_static_CB[32] __attribute__((aligned(32)))"), "{c}");
    let e = errors("#[align(24)]\nstatic X: [u8; 32];\nfn main() -> i64 { return 0; }\n");
    assert!(e.iter().any(|m| m.contains("power of two")), "{e:?}");
}
