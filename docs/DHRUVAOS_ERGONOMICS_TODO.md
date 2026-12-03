# Language ergonomics gaps found via DhruvaOS

A running, append-only log of real vani-language limitations found
while writing DhruvaOS (a bare-metal Raspberry Pi kernel,
`~/source/dhruvaos`) — specifically the from-scratch Pi 4/5
(AArch64) port, `kernel/kernel_main_rpi4.vani`. Distinct from
`docs/TODO_CURRENT.md`'s BUG-N entries: those are *bugs* (compiler
does something wrong); everything here is a missing *feature* or
ergonomic gap (compiler does nothing, forcing a workaround) found by
a real, large, external, freestanding consumer of the language.
Kept separate so this specific feedback channel — "what does a real
systems-programming user hit that a language client should have
covered?" — doesn't get lost in the day-to-day bugfix log.

**How to use this list**: each entry has a real file:line reference
into `src/` for where the gap lives, a concrete DhruvaOS call site
that hit it, and the workaround actually shipped (so a future fix
can judge whether the workaround becomes unnecessary or just
redundant). Pick items up in any order — none block each other.

---

## 1. No array-repeat literal syntax (`[expr; N]`) — FIXED 2026-09-10

**Fixed**: `src/parser.rs`'s `TokenKind::LBracket` arm in
`parse_primary_expr` now accepts `[expr; N]`, desugaring at parse time
to N clones of the same `Expr` AST node -- exactly the "N copies"
`ArrayLit` shape `v31_default_init_expr` already built internally.
`N` must be a compile-time constant (literal int or a previously-
declared `const NAME: i64 = <int>;`), mirroring `parse_type`'s own
`[T; N]` array-length acceptance rule rather than inventing a new one.
Verified via a standalone probe (int-literal length, const-name
length, alongside the pre-existing comma-list form) on both the LLVM
and C backends, plus the full local test suite (278/279 passing; the
1 failure, `concurrent_pipeline_dashboard_example...`, is pre-existing
flaky concurrency test infrastructure unrelated to this change --
confirmed by rerunning it alone, which passed). Commit `8b2bc9bb`.

**Found**: round 86 of the Pi 4/5 port (loopback netif abstraction,
2026-09-06), writing a 512-byte zero-initialized frame buffer.

**Gap**: `src/parser.rs`'s array-literal parser (`parse_primary_expr`,
the `TokenKind::LBracket` arm, ~line 6491-6512) only ever accepts a
comma-separated explicit element list — there is no `[expr; N]`
repeat form at all in expression position. Confirmed empty-handed via
`grep -rn "ArrayRepeat" src/` (no such variant exists anywhere in the
AST) and via a live `vanic check` probe:

```vani
fn zero4() -> [u8; 4] {
  return [0 as u8; 4];   // parse error -- no such syntax
}
```

Every one of Rust's, C99's (with `= {0}` idiom), and Zig's array
languages has some form of this; vani currently forces the user to
hand-enumerate every element, which becomes actively unworkable past
a few dozen elements (DhruvaOS needed a 512-element zero literal for
a netif frame buffer, and Ethernet's real MTU would need 1514).

**Interesting existing internal precedent**: the compiler already
knows how to synthesize exactly this shape internally, just not as
user-facing syntax — see `v31_default_init_expr` in `src/parser.rs`
(~line 7986-7993, "Phase 3f -- `[T; N]`: ArrayLit with N copies of
default(T)"), used only for missing-struct-field default synthesis.
Exposing a `[expr; N]` front-end form that lowers to the same
"N copies" `ArrayLit` this internal helper already builds looks like
a small, well-precedented addition rather than new compiler
machinery — the desugaring target already exists, only the surface
syntax and its parse/typecheck entry point are missing. `expr` would
need to be evaluated once and copied `N` times (for `Copy` element
types only, matching how `[T; N]` locals are already documented as
genuine `Copy` stack values elsewhere in this repo's own docs) or
require `expr` to be a compile-time constant, either is fine —
whichever is the smaller diff.

**Workaround shipped**: a one-off helper function returning the
fully-enumerated literal by value (confirmed via a standalone probe
that a function CAN return a fixed-array type by value — no existing
test in this repo's own suite did this before, but nothing in the
parser/checker rejects it either). See DhruvaOS commit `a9d189d`,
`kernel_main_rpi4.vani`'s `netif_zero_frame_rpi4() -> [u8; 512]`. One
512-element hand-typed literal, called everywhere a zeroed frame
buffer is needed. Chose 512 bytes specifically BECAUSE of this gap
(deliberately smaller than a real 1514-byte Ethernet MTU) — the
missing feature directly shaped a real design decision downstream,
not just a one-time inconvenience.

---

## 2. `let` always requires a full initializer — no uninitialized declaration — FIXED 2026-09-10

**Fixed**: `parse_let_stmt` now accepts `let x: T;` (type annotation,
no `= expr`) for any `T` the v3.1 async-fn default-init synthesizer's
own `v31_local_type_allowed` already recognizes as having a
well-defined zero value -- desugars eagerly at parse time to `let x: T
= v31_default_init_expr(T);`, exactly option (b) from this gap's own
original design note. By the time the checker/backends see the
statement it's indistinguishable from one the user wrote with an
explicit zero initializer, so no new dataflow analysis was needed.

Also extended `v31_local_type_allowed`/`v31_default_init_expr`
themselves (previously only `i64`/`bool`/`f64`/`str`/`OwnedStr`) to
cover every sized integer width (`u8`/`u16`/`u32`/`u64`/`i8`/`i16`/
`i32`, defaulting to an explicit `0 as <T>` cast expr, matching this
codebase's own established zero-literal idiom) -- without this, gap
#2's own primary motivating case, `let buf: [u8; 512];` (a bare-metal
scratch frame buffer with no heap allocator), would have stayed
rejected even though `let buf: [i64; 512];` was already accepted. This
extension is a strict superset for the pre-existing synthesizer too
(struct-field defaults), not a behavior change for anything it already
handled.

Verified via 3 standalone probes (scalar/array/struct zero values +
the scratch-then-fill pattern this gap exists to unblock; the
`f32`-has-no-default error path; the no-annotation `let v;` case still
producing the original "expected '='" error) on both backends, plus
the full local test suite (0 failures). Commit range starting
`87805ef5` (parser.rs's own combined gap #2 + integer-width diff).

**Found**: same round 86 session, immediately adjacent to gap #1
above (the two compound each other).

**Gap**: `src/parser.rs`'s `parse_let_stmt` (~line 4914 onward)
unconditionally calls
`self.expect_keyword("'='", |kind| matches!(kind, TokenKind::Equal))?`
after the optional type annotation — there is no path through this
function that allows `let x: T;` without `= expr`. Confirmed by
reading the function body directly (every branch, including the
destructure-`let` form, requires `=`).

This means a fixed-size local array meant purely as scratch space
(contents to be filled by a loop or a called function immediately
after) has no way to be declared without ALSO providing some initial
value — compounding gap #1 above, since that initial value then also
can't use a repeat-literal shorthand. On a bare-metal target with no
heap allocator (DhruvaOS's own Pi 4/5 port has none, by design), this
pattern — "give me N bytes of scratch, I'll fill it myself" — is
extremely common (every frame buffer, every receive buffer, every
hash-output buffer in `kernel_main_rpi4.vani` needs it).

**Design note for whoever picks this up**: an uninitialized `let`
is memory-safety-relevant (reading before writing would be real
undefined behavior on the C backend, since C locals aren't
zero-initialized by default) — so this likely wants either (a) the
checker enforcing definite-assignment-before-use for any `let`
declared without an initializer (a real, non-trivial dataflow
analysis, but the kind of thing Rust already does for exactly this
reason), or (b) restricting the no-initializer form to only array/
struct types with a well-defined zero value and having the C/LLVM
backends actually emit a zero-fill, sidestepping the analysis
entirely at the cost of a wasted memset the caller didn't need. (b)
composes directly with fixing gap #1 above (implement `[expr; N]`
generally, then `let x: [T; N];` desugars to `let x: [T; N] =
[<T's zero value>; N];` and gap #2 becomes free).

**Workaround shipped**: same as gap #1 — a helper function
supplying the (still fully-enumerated) initial value, so `let`'s
existing "always has an initializer" rule is satisfied trivially.

---

## 3. No reborrow from `mut ref T` to `ref T` — PARTIALLY FIXED 2026-09-10 (call-argument case only)

**Fixed (narrow scope)**: a `mut ref T` value already in hand (a bare
variable reference -- `f(buf)`, not `f(ref buf)`/`f(mut ref buf)`) can
now satisfy a `ref T` parameter at a direct function-call argument
position without an explicit cast. `src/checker.rs`'s new
`reborrow_mut_ref_as_ref_arg` fires only when: the argument expression
is a plain `ExprKind::Var`, its checked type is `Type::RefMut(inner)`,
and the parameter wants exactly `Type::Ref(inner)` (identical inner
type) -- it retypes the argument in place (`Ref`/`RefMut` share an
identical runtime representation, a plain pointer, in both backends;
this is a pure relabeling, not a value transformation).

**Deliberately NOT a general reborrow feature**: this gap's own
original writeup flagged the real design tension -- "does vani want a
real (if narrow) borrow-checking pass" with lifetime/exclusivity
tracking, not just a type-coercion rule. This fix takes the narrowest
sound slice of that: reborrowing ONLY at a direct-call argument
position, where the reborrowed `ref` never outlives that one call (not
stored, not returned, not bound to a `let`). `let y: ref T = mut_ref_
var;` (a persistent reborrowed binding) and reborrow through other
expression positions (field access, index, indirect/fn-pointer calls)
remain unimplemented -- picking those up would need the fuller
borrow-checking pass this writeup originally called out, not an
extension of this same narrow mechanism.

**Soundness reasoning**: the existing argument-list aliasing check
(`classify_arg`/`check_arg_aliasing`, `src/checker.rs`) already treats
a bare ref-typed `Var` argument as an untracked Copy value (per its
own pre-existing comment: "Re-borrows of `&T`/`&mut T` could alias the
underlying owner but we don't track that yet") -- this fix's retyping
introduces no NEW aliasing hazard beyond that pre-existing, already-
accepted limitation, since it only changes what TYPE a `mut ref T`
argument presents as at one call site, not whether it's tracked.

Verified via 3 standalone probes on both backends: this gap's own
exact worked example (`read_first`/`write_and_read`), a negative
control confirming `ref T -> mut ref T` is still correctly rejected
(the reborrow is intentionally asymmetric), and workaround case 3 from
this entry's own "workaround shipped" section below (one `ref`-typed
helper now callable from both a `ref`-holding site and a `mut ref`-
holding site, no more standardizing every caller on `mut ref`). Full
local suite: 3030 lib tests + 278/279 e2e tests (the 1 "failure",
`detach_heartbeat_example...`, confirmed flaky/unrelated -- passed 3/3
in isolated reruns, a non-deterministic concurrent-print interleaving
issue with no connection to call-argument type coercion).

**Found**: round 88 of the Pi 4/5 port (a real shared IPv4 header
module + packet filter, 2026-09-06), writing `ipv4_build_header_rpi4`
and the packet-filter ingress hook in `netif_recv_frame_rpi4`.

**Gap**: a value already held as a `mut ref T` function parameter
cannot be passed to a callee expecting a plain `ref T`, even though a
`mut ref` is a strictly more capable/permissive access than `ref` (in
Rust terms, `&mut T` reborrows as `&T` for free, all the time — this
is one of the most common patterns in Rust code). Confirmed via a
standalone `vanic check` probe:

```vani
fn read_first(buf: ref [u8; 4]) -> u8 { return buf[0]; }
fn write_and_read(buf: mut ref [u8; 4]) -> u8 {
  buf[0] = 9 as u8;
  return read_first(buf);        // error: got mut ref, wanted ref
}
```

with the checker's own error: `argument 1 to 'read_first' must be
assignable to ref [u8; 4], got mut ref [u8; 4]`. Wrapping the
argument in an explicit `ref buf` doesn't help either — it produces a
literal reference-to-a-reference (`ref mut ref [u8; 4]`), not a
reborrow, and fails typecheck just as hard against the callee's plain
`ref [u8; 4]` parameter. There is no syntax in the language today
that gets from "I have a `mut ref T`" to "pass it somewhere that only
needs read access" without changing the callee's own signature.

This compounds badly in exactly the shape a real filtering/parsing
pipeline naturally takes: a function holds a buffer `mut ref` because
it just wrote into it (e.g. finishing a checksum-eligible header) and
then needs to call a handful of small, genuinely read-only helper
functions on that same buffer to finish its work (compute the
checksum it just made room for, in this case). Every one of those
read-only helpers has to be pushed onto `mut ref` too, purely to
satisfy the type checker, not because they need write access — and
that requirement then propagates transitively to every OTHER call
site of those same helpers, even ones that only ever had a `ref` in
hand and now can't call them at all (see gap's own worked case below).

**Note this is a real design tension, not a simple oversight**: one
of vani's own stated design principles (per this repo's docs) is that
`ref`/`mut ref` at a call site make aliasing and mutation cheap to
audit by inspection — a general reborrow rule needs to preserve that
audit property (in particular, the reborrowed `ref` must not remain
usable at the same time as the original `mut ref`, exactly like
Rust's own borrow checker enforces for `&mut` reborrows) rather than
just being a type-level `mut ref T -> ref T` coercion with no
lifetime/exclusivity tracking behind it. Whoever picks this up should
treat it as "does vani want a real (if narrow) borrow-checking pass,"
not "loosen one type rule."

**Workaround shipped, two shapes depending on the situation**:
1. Where an *owned local* already exists (not a parameter) — pass it
   as either kind at each call site instead of trying to convert an
   existing reference value. This works because vani DOES let a plain
   (non-`mut`) `let`-bound local supply `mut ref` (or `ref`) freely at
   its own call site — the restriction is only on re-wrapping an
   *already-reference-typed* value. See DhruvaOS commit `a9d189d`'s
   own SHA-256 code for this pattern already in use before round 88
   ever hit the parameter case.
2. Where the value genuinely only exists behind a `mut ref` PARAMETER
   (no owned local available) — copy through a fresh local first. See
   `netif_recv_frame_rpi4` in `kernel_main_rpi4.vani`: instead of
   filtering `out` (a `mut ref` param) directly, the function now
   reads the frame into a local `[u8; 512]`, passes THAT local as
   `ref` to the (read-only) packet filter, then copies it into `out`
   only if the filter allows it. Costs one extra 512-byte copy per
   receive call — acceptable at this scale, but a real reborrow
   feature would remove both the copy and the extra local entirely.
3. Where a read-only helper is called from both a `ref`-holding site
   and a `mut ref`-holding site (this round's `ipv4_checksum_rpi4`,
   needed from both `ipv4_build_header_rpi4`'s `mut ref frame` and
   `ipv4_verify_checksum_rpi4`'s otherwise-`ref` frame): standardized
   the helper AND every caller in that specific chain on `mut ref`,
   inlining what would otherwise be a delegated call to a `ref`-only
   sub-helper (`arp_read_u16_be_rpi4`) to avoid the mismatch
   recurring one level down. Only done for the specific functions
   that actually needed to interoperate with a `mut ref`-holding
   caller — the rest of the file's read-only helpers (the whole ARP
   module, most of the new IPv4 module) were left on plain `ref`,
   since nothing ever calls them from a `mut ref` context.

---

## 4. Fixed arrays (`[T; N]`) are move-only on plain `let`/`=` — no Copy, no `.clone()` — FIXED 2026-09-10

**Fixed**: `Type::is_copy()` (`src/ast.rs`) now recurses into the
array element type (`Type::Array { element, .. } => element.is_copy()`)
instead of unconditionally returning `false` -- mirroring the
`Type::Tuple` rule immediately below it ("Copy only when ALL elements
are Copy"). Both backends ALREADY emitted a real whole-array value
copy for `let ys: [T; N] = xs;` regardless of this flag (LLVM: load/
store the aggregate; C: memcpy) -- this was purely a checker-level
move-tracking restriction with no codegen dependency, so the fix is a
single match-arm change plus one follow-on codegen fix below.

**A real regression found and fixed along the way**: the C backend's
generic `Vec<T>.sort_by()` helper (`backend_c.rs`, the
`if element.is_copy() { ... }` block emitting a quicksort
implementation) had silently relied on `is_copy() == true` also
implying "plain C `=` assignment and a bare `{ct} key = a[i];`-style
local works for this element type" -- true for scalars/structs/enums,
but never true for a raw C array (C arrays can't be assigned via `=`
or copy-initialized as a plain local, only `memcpy`'d). Before this
fix, `Type::Array` was ALWAYS `is_copy() == false`, so this whole
sort/sort_by codegen path was simply never emitted for any
`Vec<[T; N]>` instantiation -- once arrays could be Copy, the C
backend tried to emit `intent_arr2_Struct_Point key = a[i];`-style
code, which doesn't compile in C. Fixed by excluding `Type::Array`
from that specific gate (`element.is_copy() && !matches!(element,
Type::Array { .. })`), restoring the exact pre-existing behavior for
array elements (sort/sort_by unavailable for `Vec<[T; N]>`, same as
before) without reverting the fix for actual scalar/struct Copy
types. Found via the full local e2e test suite, not manual review --
`vec_of_array_of_struct_from_named_variables_runs_correctly_on_both_
backends` failed with a C compile error inside a never-called-at-
runtime helper function, since many of this codebase's C helper
functions are emitted eagerly per `Vec<T>` instantiation regardless
of whether the program actually calls them.

Also updated 3 pre-existing lib.rs unit tests
(`let_alias_moves_source_array`, `move_into_function_consumes_array`,
`task_rejects_non_copy_capture_by_value`) that had used `[i64; N]`/
`[u32; N]` purely as a stand-in "non-Copy" fixture type -- retargeted
to `[OwnedStr; N]` (genuinely non-Copy) to keep covering real array
move/capture semantics, and added 2 new tests
(`copy_element_array_survives_move_into_function`,
`copy_element_array_let_alias_does_not_move`) covering the new
Copy-array behavior itself, including gap #4's own original worked
example from this file. Both new tests use `assert` rather than
`prove` -- the SMT-based `prove` verifier doesn't yet track array
VALUES symbolically across a copy (arrays were always-moved before
this fix, so it never needed to), a separate, deeper limitation
outside this gap's own scope; real runtime correctness (including
mutation-isolation -- proving the copy is a true bytewise copy, not
an aliased reference) was separately confirmed via standalone probes
run live on both backends.

Full local suite: 3030 lib tests + 279 e2e tests, 0 failures.

**Found**: round 95 of the Pi 4/5 port (field25519 field arithmetic +
X25519 Diffie-Hellman, 2026-09-06), writing the RFC 7748 Montgomery
ladder in `x25519_scalarmult_rpi4`.

**Gap**: `let y: [u32; 8] = x;` (or plain `y = x;` for two existing
locals) MOVES `x` rather than copying it — a later use of `x` in the
same function fails typecheck with `cannot borrow 'x' after it was
moved`, confirmed via a standalone probe (`movetest.vani`):

```vani
fn use_it(v: ref [u32; 4]) -> u32 { return v[0]; }
fn f() -> u32 {
  let x: [u32; 4] = [1 as u32, 2 as u32, 3 as u32, 4 as u32];
  let y: [u32; 4] = x;   // moves x
  let a: u32 = use_it(ref x);   // error: cannot borrow 'x' after it was moved
  return a + y[0];
}
```

There is also no escape hatch: array types have no `.clone()` method
(`clonetest.vani` probe: "methods are attached to struct/enum types
only in v1"), so the only way to duplicate a `[T; N]` value today is a
hand-written element-by-element copy loop.

**This corrects a wrong assumption already written into this repo's
own docs** (gap #1 above, line ~58: "matching how `[T; N]` locals are
already documented as genuine `Copy` stack values elsewhere in this
repo's own docs") and into an earlier DhruvaOS project memory note
that called `[T; N]` arrays "genuine Copy stack values." That claim
is only true for *passing* an array by `ref`/`mut ref` at a call site
(the callee borrows the caller's storage, nothing is copied or
moved) — it does NOT hold for plain value-binding (`let`/`=`), which
is move-only with no opt-in Copy. For a value type with no heap
involvement (a `[u32; 8]` is 32 bytes of plain data, no different
from a struct of 8 `u32` fields), forcing move-only semantics with no
Copy/Clone escape hatch is a real ergonomic gap other Rust-like
languages close via `#[derive(Copy, Clone)]` for arrays of Copy
element types.

**Workaround shipped**: every place a genuine duplicate was needed
(not just a borrow), replaced the natural `let y = x;` with an
explicit zero-then-copy-loop:

```vani
let x3: [u32; 8] = fe_zero_rpi4();
let x3i: i64 = 0;
while x3i < 8 {
  x3[x3i] = x1[x3i];
  x3i = x3i + 1;
}
```

Also drove a broader design choice this round: because this gap
compounds with gap #3 (no reborrow) and a separate confirmed
aliasing-XOR rule (a `mut ref` borrow of a variable cannot coexist
with any other borrow of that same variable in one call — expected,
correct behavior for a memory-safe language, not itself a gap, but
worth recording as context: `f(ref x, ref y, mut ref x)` fails with
"argument list aliases 'x': an '&mut' borrow cannot coexist with
another use of the same variable in the same call"), the whole
field25519/X25519 module was designed around bignum/field functions
**returning their result by value** rather than Pi 1's ARM32
out-parameter convention — sidesteps all three constraints at once,
since an owned local can always supply either `ref` or `mut ref` at
its own call site, and `x = f(ref x)` (read via `ref`, then reassign
from the call's own return after the borrow ends) was confirmed via
probe (`reassigntest.vani`) to work correctly. See DhruvaOS
`kernel_main_rpi4.vani`'s `field25519_add_rpi4`/`field25519_mul_rpi4`/
etc. and `x25519_scalarmult_rpi4`.

---

## Gap #5: C backend rejects struct literals whose fields are arrays (found round 166→172, 2026-09-10)

Found while extracting DhruvaOS's round-166 TLS 1.3 code into the new
`vani-tls13` standalone kosh package (task #172) and validating it
with `vanic run test/host_test.vani --backend=c` as a second check
beyond the usual host-LLVM-JIT verification. Not a TLS bug or a
DhruvaOS bug — it's in the shared `crypto_hash` package's own
`Sha256Ctx`/`Sha512Ctx` structs, which have `[u32; 8]`/`carry: [u8; N]`
array fields. `vani-crypto-hash`'s own standalone `test/host_test.vani
--backend=c` reproduces the same error with zero DhruvaOS/TLS code
involved at all — confirmed pre-existing, not introduced by this
round's work.

Repro: any `fn f(...) -> SomeStruct { return SomeStruct{ arr_field:
some_array_local, ... }; }` where `arr_field`'s declared type is a
fixed-size array. `backend_c.rs`'s struct-literal codegen emits a
plain scalar assignment (`.h = v_h0`) into a designated-initializer
list for an array-typed struct field, which C rejects as "makes
integer from pointer without a cast" — the codegen path is treating
the array-typed field like a scalar field instead of emitting a
`memcpy`/element-wise-copy the way `is_copy()`-array assignment
elsewhere in the C backend already does (see gap #4's own `sort_by`
fix in `backend_c.rs`, which hit a related but different array-vs-
scalar assumption).

**Not yet fixed** — found via a package validation pass, not blocking
any live DhruvaOS work (the Pi 4/5 build pipeline uses `vanic emit
--backend=llvm`, never `--backend=c`, and the LLVM path handles this
correctly — confirmed via the live QEMU boot). Every kosh package with
an array-field struct (crypto_hash's Sha256Ctx/Sha512Ctx, chacha20_
poly1305's Poly1305Ctx, tls13's TlsTrafficKeys/TlsEncryptResult/
TlsDecryptResult, etc.) likely can't be validated under `--backend=c`
until this is fixed — worth a real fix pass in `backend_c.rs`'s
struct-literal emission for array-typed fields, but scoped as
compiler-side follow-up work, not attempted inside the DhruvaOS
session that found it.

---

*(Append new entries below this line as they're found. Keep the
"found in round N" provenance and a real DhruvaOS commit/file
reference on each — that's what makes these actionable instead of
just a wishlist.)*


## 5. No module-level storage; no reference <-> address conversion -- FIXED 2026-12-01

**Found**: porting DhruvaOS's C runtime (boot/rpi1/runtime_stubs.c) and
DharaFS's runtime/*.c to vani. Every piece of runtime state was a C static;
every buffer primitive turned a `mut ref i64` into a byte address. The kernel
worked around it with fixed RAM addresses + one-instruction asm identity
casts (ptr_to_u32/u32_to_ptr), which a hosted program (DharaFS's host tests)
cannot do.

**Fix**: `static NAME: [u8; N];` (zeroed, 16-aligned storage; NAME is its
address) and the `ref_addr` / `addr_ref` builtins. Both tree backends; the SSA
paths defer to them for programs using these. Tests: tests/static_storage.rs.

**Also fixed on the way**: (1) the LLVM prelude declared strlen/exit/dprintf/
memcpy unconditionally, so a program defining them (a kernel's own runtime)
failed with "invalid redefinition" -- prelude declares of user-defined symbols
are now dropped (tests/runtime_symbol_override.rs). (2) assigning to a
top-level const (`C = 5`) was silently accepted; it is now an error.

**Known gap (resolved 2026-12-01)**: `ref_addr(ref local)` used to report a
misleading "main must return i64" diagnostic. It compiles since the
escape-analysis fix in #6 (an integer result carries no borrow).


## 6. Typed byte views at an address; string address; memory barrier -- FIXED 2026-12-01

**Found**: removing DhruvaOS's last asm identity-cast shims (u32_to_marr256,
ptr_view64/256, arr64_to_u32, str_to_u32) and planning the port of the
asm VideoCore-mailbox routines (which issue cp15 c7,c10,5 DMBs).
`addr_ref` only produced `mut ref i64`; there was no way to get a
`ref [u8; N]` / `mut ref [u8; N]` at an address, nor a `Str`'s address, nor
a barrier.

**Fix**: `addr_bytes(a, N) -> mut ref [u8; N]`, `addr_view(a, N) -> ref [u8; N]`
(N a positive literal), `str_addr(s) -> i64`, `memory_barrier() -> i64`
(LLVM `fence seq_cst`, C `__sync_synchronize()`, both SSA backends too).
`ref_addr` already accepted array refs. Tests: tests/static_storage.rs.

**Also fixed on the way**: escape analysis flagged `return v[3] as i64`
(`v: ref [u8; N]` borrowing a local) as a ref escaping -- a scalar element read
or a numeric cast yields a plain value. Real escapes (`return v`) are still
rejected; both are locked in by `scalar_reads_through_a_borrow_do_not_escape`.

**Language note**: `mut ref T` does not coerce to `ref T` (hence the two view
builtins). A general coercion would be the cleaner fix; deferred, as it
touches every assignability check.


## 7. Statics could not hold initial data or be shared with asm -- FIXED 2026-12-01

**Found**: DhruvaOS's console font (boot/font8x16.S, 4 KB of `.byte` rows)
needs initial contents, and a few asm state variables are written directly by
code that has no stack to call through (the fault handlers in vectors.S clear
`uart_capture_active` first thing). With only zeroed, private statics, both
had to stay in asm.

**Fix**: `static NAME: [u8; N] = [b0, b1, ...];` (literal bytes, at most N,
the rest zero) and `#[no_mangle] static NAME: [u8; N];` (a global symbol
named exactly NAME). Both tree backends. Tests: tests/static_storage.rs.


## 8. No atomic read-modify-write on an address -- FIXED 2026-12-01

**Found**: DhruvaOS's console mirror ring is fed from task, IRQ and FIQ
context; its slot reservation was an LDREX/STREX loop with the capacity
check inside it, in boot/ui_state.S.

**Fix**: `atomic_cas_u32(addr, expected, desired) -> u32` (LLVM cmpxchg seq_cst,
C __sync_val_compare_and_swap; tree and SSA backends). The reservation is now
vani with a bounded retry count (WCET-gated). Tests: static_storage.rs.


## 9. Function values could not be stored and called back -- FIXED 2026-12-01

**Found**: DhruvaOS's DHDL registry (boot/dhdl_state.S) and the WiFi/BLE
radio driver tables (boot/{wifi,ble}_radio_state.S) store callbacks
registered from vani and tail-call them later; vani had `fn(..) -> R` values
but no way to put one in storage and get it back.

**Fix**: `f as i64` and `a as fn(..) -> R` casts (both tree backends:
ptrtoint/inttoptr, `(int64_t)(uintptr_t)` / `(fn_t)(uintptr_t)`). Tests:
static_storage.rs `fn_values_cast_to_and_from_i64`.


## 10. WCET model ignored calls inside if/match/block expressions -- FIXED 2026-12-01

**Found**: porting DhruvaOS's UART TX queue, a budgeted function's real
work sat in `let rc = if usr { a() } else { b() };` and the estimate did not
move when b() changed. safety.rs's `wcet_expr` sent IfExpr/Match/Block to a
flat 5-cycle fallback -- a silent underestimate in a safety gate.

**Fix**: IfExpr = cond + max(branches) + 2 (the `if` statement's rule),
Match = scrutinee + max(arms) + 2, Block = statements + tail. Also
`VANIC_WCET_DUMP=1` prints every function's estimate (stderr) for finding
where an overrun comes from. Tests: tests/wcet_model.rs. DhruvaOS needed four
budgets raised by 1-17% to the honest values.


## 11. No alignment control for statics -- FIXED 2026-12-01

**Found**: porting boot/dma_uart_state.S: a BCM2835 DMA control block must be
32-byte aligned (`.align 5`); statics were always 16.

**Fix**: `#[align(N)] static ...` (N a power of two, 1..4096; never below the
default 16), combinable with `#[no_mangle]`. Tests: static_storage.rs.


## 12. `mut ref` returns escaped the borrow rules; ref coercion; index on a call -- FIXED 2026-12-01

**Found** while removing DhruvaOS workarounds:
- **Soundness hole:** `validate_return_ref_elision` / `compute_elided_ref_source`
  tested `is_ref()` (immutable only), so `mut ref` returns skipped elision.
  `let r = pick(mut ref local); return r;` compiled and returned a dangling
  reference; the identical code with `ref` was rejected.
- **Soundness hole:** the return-escape check treated *any* parameter as
  outliving the call, so `fn f(a: [u8; 4]) -> ref [u8; 4] { return ref a; }`
  dangled.
- **Ergonomics:** no `mut ref T` -> `ref T` coercion, so every typed view
  needed a mut and a read-only twin builtin (addr_bytes/addr_view).
- **Compiler crash:** indexing a call result (`view()[0]`) hit
  `unreachable!("Index on unsupported base")` in the LLVM backend.

**Fix**:
- `mut ref` returns follow the same elision rule as `ref` returns:
  - one ref parameter: the result borrows from it;
  - two or more: rejected as ambiguous;
  - zero: allowed for both kinds, provided only statics escape.
- Only ref-typed parameters outlive the call.
- `mut ref T` coerces to `ref T` (type-only; the borrow source is kept).
- The LLVM backend indexes any `ref [T; N]`-typed expression.

Tests: tests/ref_soundness.rs. Downstream, one DhruvaOS function returned a
static scratch buffer as `mut ref` while taking `link: mut ref i64`, which
the corrected rule reads as a borrow of `link`. Its API was clarified.


## 13. `len`, `join`, `detach`, `cancel` were reserved everywhere -- FIXED 2026-12-01

**Found** writing the DhruvaOS BLE central: `let len: i64` or a variable
named `cancel` failed with a cascade of "expected identifier" errors.

**Fix**: contextual keywords. `len` is the builtin only when `(` follows;
`join`/`detach`/`cancel` are task operations only when a task name follows.
Tests: tests/contextual_len.rs.


## 14. `const` initializers had to be literals -- FIXED 2026-12-02

**Found** deriving DhruvaOS kernel-config values
(`SCHED_TICK_US = 1000000 / CONFIG_TICK_HZ`) and register masks.

**Fix**:
- Integer `as` casts, `& | ^ << >>`, and consts declared later (retried to
  a fixpoint; cycles still rejected).
- Every intermediate must fit its type; a cast must not truncate.
- A static's address is never folded (it used to fold to an internal
  sentinel value).
- 2026-12-03: a rejected initializer names the reason at the failing
  sub-expression, for example "300 does not fit in u8", "'A' is i64, not
  u32; convert it with `A as u32`", or "'BUF' is a static".

Tests: tests/const_expr.rs.


## 15. `#[inline]` was honoured only by the tree LLVM backend -- FIXED 2026-12-03

**Found** writing the tutorial for #14 and the WCET change below:
- The CLI's default path, the SSA LLVM backend, and both C backends
  emitted `#[inline]` functions as ordinary calls.
- The stack analyser (frame folding) and, since 2026-12-02, the WCET model
  (no call overhead) both assume an inlined body. Their results were
  therefore optimistic for programs compiled through those paths.
- DhruvaOS was not affected: its build uses the tree LLVM backend plus
  `opt -passes=always-inline`.

**Fix**:
- SSA LLVM backend: `alwaysinline` (`vanic build`'s `opt -O3` inlines it).
- Both C backends: `__attribute__((always_inline))`. In the tree C
  backend this applies to internal (`static`) functions only.
- `#[bounded(N)]` functions are excluded everywhere, since their depth
  counter needs a real frame.

Tests: tests/inline_attr_codegen.rs (+2).


## 16. A `for` inside an `if` kept its loop counter in memory -- FIXED 2026-12-03

**Found** porting the DhruvaOS scheduler's task picker to vani: the port was
2.6x slower than its asm original on the Pi 1B (15.1 vs 5.9 µs per call).
The disassembly showed `mov r0, sp; sub r7, r0, #8; mov sp, r7` in the middle
of the function, and an `ldrd`/`strd` of a 64-bit loop counter on every
iteration.

**Cause**: BUG-238's fix hoisted a `for` induction-variable alloca to the
entry block only when the loop was nested inside another loop. A `for`
inside an `if`/`match` arm also sits outside the entry block, so its alloca
was dynamic: mem2reg can't promote it, and the counter lived in memory. On
DhruvaOS data RAM is non-cacheable, so every access cost a full memory
round trip.

**Fix**: hoist every `for` induction alloca (unless
`skip_alloca_hoisting`), the same rule as a scalar `let`; the start-value
store stays at the loop. Test: tests/inline_attr_codegen.rs
`for_inside_if_has_entry_block_induction_alloca` (fails without the fix).

DhruvaOS effect on the board, whole kernel:

| Measure | Before | After |
|---|---|---|
| timer tick average | 23-24 µs | 17 µs |
| IRQ dispatch, worst | 67-88 µs | 42 µs |
| scheduler picker per call | 15.1 µs | 6.7 µs |
