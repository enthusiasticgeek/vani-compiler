# Slices: `ref [T]` / `mut ref [T]` (design, 2026-12-24)

## Why

Every buffer in DhruvaOS and DharaFS is either a fixed `[u8; N]` or a heap
`Vec<T>`. A routine that works on "some bytes" has to be written once per
size, or take a bigger array plus offset/length parameters it checks by hand.
That is where the kernel's near-duplicate helpers, DharaFS's 486-site
scratch-buffer bounds audit, and the "raw buffer overrun corrupts the next
static" bug class come from. A slice carries its length with the pointer, so
every access is checked against the real extent and one function serves all
sizes.

## Surface

```vani
fn checksum(data: ref [u8]) -> u32 { ... len(data) ... data[i] ... }
fn fill(dst: mut ref [u8], v: u8) -> i64 { ... dst[i] = v; ... }

let buf: [u8; 512] = [0; 512];
let c: u32 = checksum(ref buf);                 // [u8; 512] -> [u8]
let part: ref [u8] = slice(ref buf, 16, 48);    // elements 16..48, len 32
let _ = fill(slice(mut ref buf, 0, 8), 0xFF);
let v: Vec<u8> = ...;
let c2: u32 = checksum(ref v);                  // Vec<u8> -> [u8]
```

- `ref [T]`, `mut ref [T]`: only behind a reference (a slice never owns).
- Element types, v1: integers, floats, bool.
- Implicit, lossless coercions at call arguments and typed `let`:
  `ref [T; N]` / `ref Vec<T>` -> `ref [T]`; same for `mut ref`;
  `mut ref [T]` -> `ref [T]`.
- `slice(r, lo, hi)`: sub-slice `[lo, hi)`. Traps unless `lo <= hi <= len(r)`.
  Inside a function taking `b: mut ref [T; N]`, `slice(ref b, ..)` gives a
  read-only sub-slice (2026-12-25).
  The SMT layer discharges it like an index when it can.
- `s[i]` read, `s[i] = v` write (`mut` only): bounds-checked against the
  runtime length; elided when proven, like Vec indexing (`<s>_len` symbol).
- `len(s)` -> `u64`.
- `copy_within(buf, src_lo, dst_lo, n)`: memmove inside one `mut ref`
  buffer; traps unless both ranges fit (2026-12-25).
- `for x in s` (or `for x in ref s`) over a slice: an index loop, each
  element bounds-checked like `s[i]` (2026-12-24).

## Representation

- LLVM: `{ T*, i64 }` passed by value (two registers on ARM/x86-64).
- C: `typedef struct { T* data; int64_t len; } intent_slice_<T>;` by value.
- SSA backends (2026-12-25): the same `{ T*, i64 }` value. Coercions,
  `s[i]`, `s[i] = v`, `len`, `slice()` and `copy_within` are lowered on
  SSA-LLVM and SSA-C; `addr_slice` / `ref_addr` still route the program to
  the tree backends (like every `addr_*` builtin), as does a slice nested
  inside another type. `VANIC_SSA_TRACE=1` prints which path a program took.

## Safety rules

- A slice is a borrow of its source: `slice(mut ref buf, ..)` is a mutable
  borrow of `buf` for the slice's lifetime (it is built from the same
  `RefMut` expression tree, so the existing borrow tracking applies).
- Escape: same rule as `ref` returns (a returned slice must come from the
  single ref parameter, a static, or a fixed address).
- Aliasing: two `mut ref [T]` arguments from the same root are rejected by
  the call-argument check (root + field path). Sub-slices of one buffer are
  conservatively treated as overlapping (no disjointness proof in v1), so
  `copy(slice(mut ref b, 0, 8), slice(ref b, 8, 16))` is rejected in v1;
  `copy_within(mut ref b, src_lo, dst_lo, n)` covers in-place moves.
- No `noalias` on slice parameters in v1 (DhruvaOS in-place operations).
- `addr_slice(a, n) -> mut ref [u8]` (raw address + runtime length) is the
  unchecked escape hatch for drivers, beside `addr_bytes`.

## WCET / stack

- A slice parameter costs 16 bytes of stack (2 words) in the stack-depth
  model; an index costs the Vec index cost (load len, compare, branch).

## Staging

1. Type + parser + checker (coercions, `len`, index, `slice`), tree LLVM.
2. Tree C backend; SSA gate; WCET/stack costs.
3. SMT bounds elision for slice indices; interval pre-pass support.
4. `for x in s`, `copy_within`, `addr_slice`; tutorial + manual section.
5. Port one DhruvaOS/DharaFS family of size-specific helpers as the proof.

Each stage lands with tests/slices.rs cases on both backends, including
adversarial ones (index == len, `slice` with `lo > hi`, `hi > len`, a slice
escaping a local, two mutable slices of one buffer).
