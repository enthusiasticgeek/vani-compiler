# Changelog

## [Unreleased]

### Added (2027-01-01)

- A `Closure(..)` parameter accepts a named function or a capture-free `fn`
  literal with the same signature (`apply(double, 5)`); it was "got
  fn(i64) -> i64". No allocation: the wrapper's environment is one word.
- An `if` expression's branches may run statements before their value
  (`let t = if c { let a = ..; for .. { } a } else { 0 };`), in `let`,
  `return`, assignment and argument position.

- `HashMap<i64 | OwnedStr, V>` for any V that fits in an `Option`: `Vec`,
  `Box` (so also owning structs and enums, boxed), Copy structs, tuples,
  `f64`. insert takes ownership of the value, get returns a deep copy, remove
  moves it out. Only integer / bool / OwnedStr values worked before (the docs
  wrongly said the full matrix had shipped).
- `try` works anywhere: in loop bodies, branches and before control flow
  (it needed a statement list ending in `return`); an OwnedStr error is
  forwarded as an owned copy.
- A generic enum constructor picks its instantiation from the payload
  (`Option.Some(3)`) or the target type (`Option.None` as an argument, field,
  element, assignment or return) when the program uses several
  instantiations; it was "unknown variable 'Option'" outside an annotated
  `let` / `return`.
- `match x.field` / `match v[i]` / `match v[i].field` match through a borrow.

- `clone()` deep-copies every enum: mixed payloads, `Vec`, `Box` (a new
  allocation) and recursive `Box<Self>` chains, on both backends (it was
  rejected since 2026-12-31, and shallow before that).
- `ref v[i]`: a shared, bounds-checked borrow of one element of a Vec or array.
- `--big-o`: loops that halve or double their condition variable
  (`n = n / 2`, `i = i * 2`, shifts) are O(log n).

### Fixed (2027-01-01)

- `vanic build` of a program with a `parallel for ... reduce` failed to link
  (undefined `GOMP_parallel`); libgomp is now linked when the IR uses it.
  The parallel-sum and array-statistics benchmarks build again.
- Calling a closure or fn pointer with an `OwnedStr` / `Vec` argument freed
  it twice (the caller kept ownership); the argument now moves.
- C: closures whose types differ only in a non-scalar parameter or return
  type (`Closure(i64) -> OwnedStr` vs `Closure(i64) -> i64`) shared one C
  struct, so the program did not compile.
- A value-yielding `while` producing an `OwnedStr`, `Vec` or struct did not
  compile (the result slot was initialised with an integer 0), and
  `break w;` freed `w` twice.

- Moving a pattern binding (a view) into a variable, field, element or map
  (`Option.Some(old) then { cur = old; }`) freed its payload twice; it is now
  an error suggesting a copy.
- LLVM: `Vec<Closure(..)>` elements were sized as 8 bytes (they are 16):
  heap overrun on growth; indexing one crashed the compiler.
- LLVM: dropping, clearing, overwriting and reassigning enums with mixed
  payloads or `Box` payloads, enum fields of structs, `Box<Enum>` payloads,
  and `Vec<dyn>` elements leaked or used invalid IR; now one enum value-drop
  helper. `v[i] = S { .. }` on a `Vec<dyn>` stored a pointer to a stack
  temporary (both backends).
- C: `Vec<E>` helpers for an enum E were emitted before E was complete.

- `--big-o` ignored calls inside `print`, `if`/`while` conditions, loop
  bounds, index expressions, block expressions and spawned tasks; a caller
  of a recursive function was reported as O(n^99); calls through `dyn`,
  function pointers and closures counted as O(1) (now "unknown").
- LLVM: cloning a `Vec<dyn Iface>` shared the elements (double free).

### Added (2026-12-31)

- `saturating_add`, `saturating_sub`, `saturating_mul` for every integer
  width (`i8`..`u64`): the result is clamped to the type's range instead of
  trapping.
- Nested index assignment `g[i][j] = v` (any depth) on arrays of arrays and
  `Vec<Vec<T>>`; reading `v[i][j]` from a `Vec<Vec<T>>` (or `t.0[i]`) when the
  chain starts at a variable.
- `mut ref a[i]` on a fixed array (owned or through a `mut ref`).
- A statement `match` whose arms cover every variant of the enum counts as
  returning when every arm returns (no `_` arm or trailing `return` needed);
  if no arm matches at run time it traps.

### Changed (2026-12-31)

- A folded shift or bitwise literal (`1 << 4`, `15 << 4`, `0xF0 | 0x0F`)
  takes the type of the value it is combined with, like a single literal:
  `status_u32 | (3 << 4)` was rejected ("got i64"). Arithmetic folds
  (`x_u32 * (1000 * 1000)`) still stay `i64`.
- `~` on a literal takes the target width: `let m: u32 = ~(15 << 4);` is
  `0xFFFFFF0F` (was rejected as -241).

### Fixed (2026-12-31)

- `if let` / statement `match` through a `ref` to an enum dropped the
  borrowed payload (a use-after-free or double free); with a named-variable
  scrutinee, an early `return` inside an arm freed the payload twice.
- A multi-field variant holding a `Box<Self>` (`Node(i64, Box<List>)`):
  the field binds as `ref List` (the C spelling did not match), and dropping
  frees the whole chain on both backends (it leaked every node after the
  first).
- An interface method using a generic type (`fn next(..) -> Option<i64>`)
  was rejected against an identical impl, a default method using one failed
  with "unknown type 'Option'", and an instantiation named only in an impl or
  interface signature was never created.
- C: a local `[[T; M]; N]` (and such a struct field) failed to compile, and
  reassigning one or initialising it from a nested literal emitted invalid C.
- C: `mut ref v[i]` was not bounds-checked.
- LLVM: reading `v[i][j]` from a `Vec<Vec<T>>` freed the row (double free).

### Fixed (2026-12-28)

- A generic call infers `T` from a struct-literal argument
  (`max_of(Speed { mbps: 12 }, ..)`); it required a variable first.
- Tutorial advanced/14 gains a side-by-side section: ten Rust/C++ snippets,
  each rewritten in vāṇी with its tested output.

- `Vec<dyn Iface>` now owns its elements: storing an element copies it to the
  heap, `clone` deep-copies it and dropping the Vec frees each one, including
  what it owns. Before, elements pointed at the caller's stack temporaries:
  `push(mut ref v, S { .. })` read dead stack on C, and a `Vec<dyn>` returned
  from a function or filled in a loop dangled on both backends.
- C: `for f in ref fs` over a `Vec<fn(..) -> ..>` failed to compile (the loop
  variable was declared `void*`).
- `for b in ref v` over a `Vec<bool>` read whole 64-bit words instead of bits,
  on both backends.
- LLVM: growing a `Vec<bool>` from capacity 1 reallocated to 0 bytes.
- `vec_with_capacity(..)` inside a struct literal took `Vec<i64>` instead of
  the field's type.

### Changed (breaking)

- Passing one buffer as `mut ref` and again in the same call (as another
  `mut ref`, a `ref`, a by-value argument or an overlapping slice) is now an
  error, `argument list aliases 'b'`, for every type. It was an error for
  `Vec` and a warning for arrays and raw byte buffers (2026-12-24 to -25)
  while DhruvaOS migrated. Disjoint constant sub-slices of one buffer may
  still go to one call; `copy_within` covers in-place moves.
- Coercing a type that owns heap memory (an `OwnedStr` or `Vec` field) to
  `dyn Iface` is an error when the interface has a method taking `self` by
  value. Each call through the vtable freed the object's fields, so a second
  call was a double free. Declare the method `self: ref Self` instead.

### Added

- Tutorial chapter advanced/14, "Coming from Rust or C++": a map of the
  Rust/C++ features vāṇी replaces (lifetimes, `Rc`, `Weak`, inheritance,
  exceptions), a USB plug-and-play Observer with generation-checked handles,
  and measured costs of each replacement.
- `if let` and `match` accept a `ref` to an enum (`fn f(e: ref E) { if let E.N(v) = e { .. } }`).

- `try` / `?` on a `Result<T, E>`: `let v = try f();` gives the `Ok` value or returns `Result.Err(e)` with the same error (any enum with exactly two payloaded variants: the first is the success case).
- Recursive enums through `Box`: `enum Tree { Leaf(i64), Node(Box<Tree>) }` with `box(enum_value)`; a `ref Box<T>` passes where a `ref T` is wanted, so `fn depth(t: ref Tree)` recurses with `depth(b)` on the payload. Dropping frees the whole structure iteratively (a million-node chain is fine) on both backends.
- Multi-field enum variants with owned fields (`Named(OwnedStr, Vec<i64>)`): stored as a boxed hidden struct; a pattern binds Copy fields by value, an `OwnedStr` field as a `Str` view and other owned fields as a `ref` borrow.
- `ref` of a temporary as a call argument (`size(ref Shape.Pt(3, 4))`): bound to a hidden local first.

- A user function may reuse a built-in's name (`fn find(..)`, `fn count(..)`):
  it shadows the built-in for plain calls; method syntax (`v.find(x)`) still
  means the built-in. It was rejected ("is a built-in name").
- Multi-field enum variants with plain-value fields: `enum Sh { Re(i64,
  i64) }`, `Sh.Re(2, 5)`, `Sh.Re(w, h) then ..` (match, guards, `if let`,
  `while let`).
- A capturing closure can be passed directly as a call argument
  (`apply(fn(x: i64) -> i64 { return x + k; }, 5)`).
- `~x` (bitwise NOT) for every integer type; `x ^ -1` did not type-check
  for unsigned types.
- `b as <integer>` (1 or 0).
- Character literals `'A'`, `'\n'`, `'\t'`, `'\r'`, `'\0'`, `'\\'`, `'\''`,
  `'"'`: an integer literal holding the ASCII byte. Loop labels (`'outer:`)
  are unchanged.
- Freestanding builds (`INTENT_TARGET_EMBEDDED=1`) get a built-in
  overlap-safe `memmove` when the program uses `copy_within` /
  `str_copy_to` and does not define one.
- `str_copy_to(dst: mut ref [u8], off: u64, s: Str) -> u64`: copies a
  `Str` into a byte buffer with one length scan and one bounds check
  (traps if it does not fit); returns the byte count.
- Slices: `ref [T]` / `mut ref [T]` for integer, float and bool elements.
  `ref [T; N]`, `ref Vec<T>` and `mut ref [T]` coerce to them;
  `slice(r, lo, hi)`, `len(s)`, `s[i]`, `s[i] = v` (bounds-checked),
  `for x in s`, `addr_slice(a, n)` (a checked view of a fixed address),
  `ref_addr(s)`. Lowered by all four backends. Tutorial "Slices: one
  function for every buffer size"; docs/slices_design.md.
- `copy_within(buf, src_lo, dst_lo, n)`: overlap-safe move inside one
  array, Vec or slice; traps unless both ranges fit.
- `print` is line-atomic across tasks: lines from concurrent tasks no longer
  interleave (a recursive lock, so a print whose item prints still works).
  `eprint` is not covered.
- Inside a function taking `b: mut ref [T; N]`, `slice(ref b, lo, hi)` is a
  read-only sub-slice.
- `if c { 0 } else { n }`: a literal branch takes the other branch's integer
  type.
- `VANIC_SSA_TRACE=1` (which backend path a program took, and why) and
  `VANIC_PROFILE_FNS=1` (per-function check time).

### Performance

- `vanic check`: shared per-program scopes, only mentioned consts per SMT
  query, irrelevant facts dropped before rewriting, an interval pre-pass
  that settles about a third of obligations without z3, balanced checker
  threads. DhruvaOS kernel: 73 s -> 15 s, 2.4 GB -> 0.7 GB, IR unchanged.
- LLVM `noalias` on `ref`/`mut ref` Vec parameters, and on other reference
  parameters that every direct caller fills from its own storage
  (whole-program analysis; never for `addr_*`/static-derived pointers,
  `#[no_mangle]` or address-taken functions). Graph BFS about 30% faster.
- `sort()` on `Vec<i64>`: LSD radix sort (4.5x on the sort benchmark).
- The SSA backends take programs with array locals (only array returns
  still route to the tree backends).

### Changed

- `print` / `eprint` / `f64_to_str` of a float with no format spec now show the shortest text that reads back as the same value (`0.1 + 0.2` prints `0.30000000000000004`, `123456789.0` prints `123456789`, `1.0 / 3.0` prints `0.3333333333333333`; an `f32` prints as an f32: `0.33333334`). They used C's `%g`, which kept only 6 significant digits (`1.23457e+08`) and hid rounding. `{:.N}` precision specs are unchanged.

### Added

- `match` as a statement: `match e { Pat then { stmts } ... _ then { stmts } }` (arms may also be `then call(..)`, literal int / bool / string patterns, optional `,`). The manual showed it, but only the expression form parsed.
- `sort_by(mut ref xs, less)` accepts a `fn(T, T) -> bool` "less than" comparator (named or inline), besides the `fn(T, T) -> i64` three-way one.
- `HashMap<Str, V>` (means the `HashMap<OwnedStr, V>` map), and plain `Str` keys (`"a"`, a `Str` variable) for `hashmap_insert` / `get` / `contains_key` / `remove` on a string-keyed map -- no more `"a" + ""` per key.
- `vec_map` / `vec_filter` / `vec_fold` accept a capturing closure (`Closure(..) -> R`), not only a plain `fn`.
- A function can `return fn(..) -> R { .. }` that captures its parameters (as `Closure(..) -> R`).

### Fixed

- LLVM: temporaries built inside a loop body (array literals passed by value, enum constructors, tuples, struct literals, spill slots) were `alloca`s at the use site, so every iteration grew the stack and a long loop segfaulted; they now live in the function's entry block.
- `str_to_upper` / `str_to_lower` are documented as ASCII-only (non-ASCII letters pass through unchanged).

- C backend: a program with a struct holding a `Vec<i64>` field that also used `Option` failed to compile ("unknown type name 'Enum_Option__i64'"); the Option typedef is now emitted before those Vec bundles.

- LLVM: building a mixed-payload enum inside a loop allocated a stack temporary per iteration (a 1M-iteration loop overflowed the stack); the temporary is now in the entry block.
- `let n: Str = obj.owned_field;` freed the field at scope end on the C backend (double free); a field read is a borrow.
- LLVM: a `ref`-typed `let` inside a block expression (a match arm) stored the pointer in a slot and then read the slot as the pointee.
- `ref b.field` / `mut ref b.field` on a `Box<Struct>` binding is now accepted (borrow through the box).

- `str_reverse` reversed bytes, splitting multi-byte UTF-8 characters (`"aé"` came out as invalid text); it reverses by character now.
- The manual's error-handling example used `try` on a `Result`, which is not implemented (only Option-shaped enums); it now shows the `match` forms and says so.

- LLVM: two `for x in ..` loops (or a `for x` over a parameter `x`) in one function emitted `%x.addr` twice ("multiple definition of local value"); a loop variable or a `let` inside a `while` / `if` body stayed visible after the block, so `return x` could read the inner value.
- LLVM: a field access through a `Box<Struct>` binding (e.g. `len(b.v)` on an `if let` payload) emitted an invalid GEP.
- Moving an owned field out of an `if let` / `match` binding (`let w = b.name;`) freed it twice on the C backend (the matched value still owns it); it is now a compile error suggesting a copy.

- Vec built-in audit (tools/combo_fuzz/vec_audit.py, C vs LLVM over edge vectors and scalars):
  - `vec_fill` with a negative count produced a huge length over a 1-slot buffer (reads of garbage memory); it now gives an empty Vec, like `vec_iota` / `vec_repeat`. `Vec<bool>` fills now set every bit (only bit 0 of each word was set, so `b[1]` read `false`; the C backend also failed to compile it).
  - `vec_fill` of an owned value (a Vec, OwnedStr, ...) shared one buffer between all slots and freed it repeatedly; it is now a compile error that suggests a clone loop.
  - `vec_with_capacity`, `vec_fill` and `vec_range` with a count whose byte size overflows trap "out of memory" instead of allocating a small buffer behind a huge capacity.
  - Element-wise `Vec<i64>` built-ins (`vec_add/sub/mul/div_scalar`, `vec_pow_scalar`, `vec_square`, `vec_negate`, `vec_abs`, `vec_diff`, `vec_add/sub/mul_pairwise`, `vec_range_span`) now trap on overflow like scalar arithmetic and `vec_sum`; they wrapped silently (undefined behaviour in the C runtime). `vec_div_scalar` / `vec_mod_scalar` with -1 no longer crash LLVM with SIGFPE (`x % -1` is 0).
  - `vec_pow_scalar` uses square-and-multiply; a huge exponent looped forever, and its LLVM helper grew the stack per element.
  - `vec_chunks` with a huge chunk size overflowed its chunk count on LLVM ("out of memory").
  - `vec_dot` of a `Vec<i64>` with a `Vec<f64>` is a compile error (it miscompiled).
  - `vec_range` over more than `i64::MAX / 8` elements wrapped its byte count on LLVM (small buffer, overrun, crash); it now traps "out of memory" like C.
  - `vec_clamp_scalar` with `lo > hi` returned `hi` on LLVM and `lo` on C; both give `lo` now, like `i64_clamp`.
  - `vec_fill(n, mut ref v)` is a compile error (it made n aliases of one mutable borrow).
- Collections audit (tools/combo_fuzz/coll_audit.py: random operation sequences, C vs LLVM vs a Python model):
  - `bst_remove` left a hole in the node arena but decremented `len`, which is also the next free slot, so the next `bst_insert` overwrote a live node (wrong results, hangs, segfaults on both backends). The arena is now kept dense.
  - The manual called `BinaryHeap` a max-heap; it is a min-heap (as the tutorial says).
- C backend miscompiles found by gen_arith fuzzing: a u64 constant above `i64::MAX` was emitted as a negative `int64_t` by the SSA C path (`MAX >> 59` gave MAX; `/` and `%` divided signed); u8/u16 `if`-expression arms and tree-C u8/u16 `<<` kept the bits C's int promotion adds, so a cast, comparison or division saw the untruncated value.
- String literals with a control character followed by a hex digit (`"a\0bc"`, `"\x01f"`) miscompiled on the C backend: control characters were written as greedy `\xHH` C escapes, which swallowed the following digits. They are octal escapes now.
- The manual's string example used `str_len` / `str_concat` / `str_find`, which do not exist; it now uses `len`, `+` and `str_index_of` (which returns `Option<i64>`), and notes that a `\0` ends a `Str`.
- New audit tools: tools/combo_fuzz/coll_audit.py (collections vs a Python model), graph_audit.py (graph algorithms vs Python), and vec_audit.py now covers closure-taking, Option-returning and string built-ins. Audit timeouts kill the whole process group (hung programs were left running as orphans).

- Embedded (freestanding) LLVM output no longer emits its fallback `memmove` when the program already defines one with any signature (DhruvaOS defines `i32 @memmove`); the duplicate definition made the IR invalid.
- NaN printing is now the same on all four backends: print, eprint and `f64_to_str` show `nan` whatever the sign bit (C masks the bit, because clang folded the old fabs-based version away). The sign bit of a NaN is still unspecified for `f64_copysign`/`f64_sign_bit`.
- f64 builtins (`f64_min`/`max`/`min_3`/`max_3`, `f64_clamp`, `f64_chebyshev`, `f64_harmonic_mean`, `f64_quadratic_root`, `f64_pow_int`, `f64_trunc_to_i64`, `f64_round`) moved into the shared math prelude, so the C and LLVM backends now give the same results (NaN-ignoring min/max, -0 < +0, overflow-safe harmonic mean, half-away-from-zero rounding, out-of-range trunc traps).
- `f64_uniform_random` is now rejected in pure functions like the other RNG builtins, and the LLVM backend sets up the RNG when only it is used.

- Signed division after a zero guard (`if b == 0 { return f; } return a / b;`)
  dropped the whole runtime check once the divisor was proven nonzero, so
  `i64::MIN / -1` wrapped on C and crashed with SIGFPE on LLVM. The check is
  now elided only when `b != -1` is proven too (`requires b > 0` still
  elides it).
- Integer math built-ins found wrong by the edge-value audit
  (tools/combo_fuzz/builtin_audit.py, with a Python reference) now share one
  implementation written in vāṇī (src/math_prelude.vani) instead of separate
  C and LLVM copies:
  - `i64_isqrt(MAX)` returned a negative number.
  - `i64_cube_root(MIN)` returned 0.
  - These looped forever near `i64::MAX`: `i64_log10_ceil`,
    `i64_next_prime` (it is also wrong on C), `i64_prev_prime`, and the
    divisor helpers.
  - `i64_pow_mod` was wrong on LLVM for a modulus above 2^32.
  - `i64_gcd` trapped whenever an argument was `MIN`. It now traps only
    when the result itself, 2^63, does not fit.
  - `i64_safe_div(MIN, -1, d)` wrapped on C and crashed on LLVM. It now
    traps.

  Primality is a deterministic Miller–Rabin test. `i64_divisor_count`,
  `_sum`, `i64_totient` and `i64_radical` factor with Pollard rho, so any
  64-bit input takes milliseconds.
- `i64_clamp` with `lo > hi` now returns `lo` on LLVM, as it does on C.
- `i64_set_bit` / `clear_bit` / `toggle_bit` / `test_bit` with an index
  outside 0..63 are a no-op or return false. Before, LLVM produced poison
  and C had undefined shifts.
- Guarded match arms on the same variant with differently named bindings
  (`E.A(v) if v > 3 then .., E.A(w) then w * 10`) generated invalid C/LLVM
  (`w` undeclared); the bindings are now unified.
- Constant shifts in function bodies fold the way they run: `(9 as i8) <<
  4` is -112 and `-1 << 1` is -2, as on variables (they were rejected with
  "does not fit" / "left shift of a negative value"). `const` items keep
  their stricter rules.
- `return 1 << k;` from a `-> u32` (etc.) function: the literal takes the
  return type instead of failing with "got i64".
- Tree-C backend: an out-of-range shift amount aborted on an `assert`
  (exit 134, buffered output lost); it now traps like the other backends.
- `str_repeat` with a huge count: the LLVM backend's `len * n` wrapped,
  allocated a tiny buffer and wrote past it. It now traps ("integer
  overflow"), and C exits 3 instead of aborting.
- Runtime allocations are checked: a failed malloc/realloc in a runtime
  helper prints "out of memory" and exits 3 on both backends. LLVM used the
  NULL result (null-pointer writes); C called a bare abort().
- Float negation on LLVM is `fneg`: `-x` for x = 0.0 gave +0.0 (`fsub
  0.0, x`), so `-0.0` printed `0` there and `-0` on C.
- A closure whose only capture is one number, bool or reference carries it
  inside the closure value itself: no environment block, so an escaping
  closure (returned from a factory) no longer leaks one.
- A two-field variant pattern (`L.Cons(v, rest)`) explains that variants
  hold one field in v1 instead of "expected ')'".
- `t.a[i] = v;` (one element of an array or Vec field, also through a
  `mut ref` parameter) parses and works; it was a parse error.
- C backend: a tuple holding a Vec (`fn f() -> (Vec<i64>, OwnedStr)`)
  failed to compile ("unknown type name 'intent_vec_int64_t'"): the tuple
  typedef was emitted before the Vec typedef it embeds.
- Indexing a `static` (which is the address of its storage) now says so
  and points at `addr_view` / `addr_slice`, instead of only "non-array
  type i64".
- Closures made at the same `fn(...)` expression shared one environment
  slot on both backends, so a second closure overwrote the first's
  captures (`let a = mk(10); let b = mk(20); a(1)` gave 21). Each closure
  value now gets its own environment. An affine closure (it owns a Vec or
  other non-Copy capture) frees it after its one call, including when it
  is called through another function's parameter (that block used to
  leak). A Copy-only closure that stays in its scope (it is only called,
  or passed to a function that only calls it) keeps its environment in a
  stack local that ends with the scope; one that escapes (returned,
  stored, aliased) keeps a heap environment for the program's lifetime,
  since closure values are freely copied.
- Matching on a temporary leaked its heap payload: `let n = match f() {..}`,
  `return match f()`, `print match f()`, `if let P = f() {..}`, and a
  temporary method receiver `f().m()`. The temporary is now bound to a
  hidden local, so its scope-exit drop runs (only for calls to functions
  returning an owned, non-reference value).
- `return box(a)` from a `-> Box<dyn I>` function and `xs.push(box(a))`
  into a `Vec<Box<dyn I>>` coerce like `let b: Box<dyn I> = box(a);` does.
- `parse_int` returns `None` for out-of-range input. It used `strtoll`,
  which saturated `"9223372036854775808"` to `Some(i64::MAX)`.
- Closures: calling a closure directly by name passed the captured
  variables' values at the call, not at creation. `let k = 5; let f =
  ..k..; k = 100; f(1)` saw 100, and a shadowing `let k` in between was
  picked up too, against the documented capture-by-copy. By-value captures
  are now snapshotted when the closure is created.
- `str_byte_at(s, i)` is bounds-checked. It was a raw `s[i]`, so a
  negative or past-the-end index read arbitrary memory.
- Vec reductions trap on overflow instead of wrapping: `vec_sum`,
  `vec_product`, `vec_dot`, `vec_mean`, `vec_running_sum`,
  `vec_running_product`, `vec_running_mean`, `vec_sliding_sum`,
  `vec_sliding_product`. The C `vec_sliding_sum` now sums each window
  like the LLVM backend does (the rolling update could overflow
  differently).
- Indexing a builtin's Vec result (`vec_running_sum(ref v)[2]`) crashed the
  LLVM backend ("Index on unsupported base"); it now bounds-checks, reads
  and frees the temporary.
- `join t` inside a larger expression (`print join a + join b;`,
  `let r = join t + 1;`) counts as consuming the task; it was rejected as
  "never consumed". A join under `&&`, `||`, `if` or `match` still does
  not count. The "never consumed" report order is now deterministic.
- Tree-C backend: unsigned division by zero aborted on an `assert`
  (exit 134, and no check at all under `NDEBUG`); it now prints "division
  by zero" and exits 3 like the other backends. Float division by zero
  follows IEEE (`inf`/NaN) there too, as on the other backends, instead of
  aborting.
- C backends: signed `<<` is computed on the unsigned representation, so
  shifting a negative value or shifting bits out is no longer undefined
  behaviour in the generated C.
- `insert` / `swap_remove` out of range and empty `pop` print the same
  message on the LLVM backend as on C (LLVM exited 3 silently).
- `let v: u8 = if b { 250 } else { 5 };` and `let v: Vec<u8> = vec(1, 2,
  3);` are accepted: an if-expression or `vec(...)` built only from integer
  literals takes the declared type when every literal fits. Both used to be
  rejected ("got i64").
- Borrow diagnostics name vani syntax (`mut ref`, `for x in ref v`)
  instead of Rust's `&T` / `&mut`.
- Integer math builtins now trap (exit 3) on overflow and on a zero
  divisor, like the checked operators. Before, `abs(i64::MIN)` (and `abs`
  of i8/i16/i32 MIN) returned MIN, `i64_pow`, `i64_gcd`, `i64_lcm`,
  `i64_abs_diff` and `i64_next_power_of_2` wrapped silently, and a zero
  divisor in `i64_div_floor`, `i64_mod_floor`, `i64_div_ceil` or
  `i64_div_round` crashed the process (SIGFPE; undefined behaviour on the
  C backend). `i64_div_round` no longer overflows on large in-range
  inputs, and `i64_mod_floor(MIN, -1)` is 0. `i64_factorial`,
  `i64_fibonacci`, `i64_binomial` and `i64_perm` still saturate by design.
- `pop` on an empty Vec prints "pop on empty Vec" and exits 3 on both
  backends (LLVM exited silently, C aborted with 134).
- Bounds checks inside loops: a `let` binding's constant value stayed
  visible while the checker typed a `while`, `for` or `for .. in` body that
  mutates it. `let i = 0; while i <= n { a[i]; i = i + 1; }` treated `a[i]`
  as the constant index 0 and dropped its bounds check; the C backend then
  read past the array without trapping. Loop bodies (and `while`
  conditions) now see those bindings as unknown. Loop-invariant entry
  checks still use the pre-loop facts. Code that only compiled because of
  the stale constant (an `i64` variable passed where `u64` is expected) now
  needs an explicit cast.
- Borrow checking: four ways to keep using a Vec's storage after it is
  freed or reallocated are now rejected. A `slice(ref v, ..)` result now
  borrows `v` like `ref v` does. Assigning or index-assigning a binding
  while a shared `ref` to it is live is rejected (before, only a live
  `mut ref` blocked it). Mutating a Vec inside its own `for x in ref v`
  loop is rejected.
- Float-to-int `as` casts truncate toward zero, so `-0.9 as u32` is 0 and
  `-2147483648.9 as i32` is `i32::MIN`. All four backends trapped on these
  because the range guard used `x >= MIN` instead of `x > MIN - 1`.
- `#[bounded_stack]` checking now uses each struct's real layout, the same
  one `vanic audit-safety` and `vanic stack-depth` use. The checker used to
  count every struct local as 32 bytes. Structs larger than that could pass
  a budget that was too small; smaller ones could fail a budget that
  audit-safety had suggested. Package budgets that were too small were
  raised in bignum, curve25519, ml, mqtt and sparse. DhruvaOS needed only
  its vendored mqtt.
- C backend: `let _ = f(...)` where `f` returns an array emitted invalid C
  (it passed the returned wrapper struct to memcpy).
- C backend: an array-typed `if` with a call in one branch and a literal or
  array local in the other emitted invalid C ("type mismatch in conditional
  expression"), whether the result was stored, returned or discarded.
- `let x: [T; 0] = []` now reports one clear error, suggesting
  `slice(ref buf, 0, 0)` or `vec()`. Before, it gave a wrong help text and a
  second "got i64" mismatch.

- SSA-C `parallel for` whose trip count `end - start` overflows (start at
  `i64::MIN`) skipped the loop and returned the seed; it now traps, as on
  tree-C.
- SSA-LLVM: several `parallel for` workers trapping at once crashed
  (SIGSEGV/SIGABRT) instead of exiting 3; the first trap now ends the
  process with `_exit(3)` after flushing output.
- LLVM: two array/Vec `let`s of one name in sibling blocks shared one stack
  slot name and failed to compile.
- Four miscompiles: a `step` loop overshooting the end (`u8 0..255 step 100`
  hung), unchecked `-MIN`, C `f(x)[i]` / array-call arguments, C 32-bit
  literal shifts.
- Array literals obey the lossless rule (`[u8; 3] = [1, 2, 300]` was stored
  as 44); a literal-op-literal expression folds exactly.
- The call-argument alias check now follows field paths (`f(mut ref s.v,
  mut ref s.v)` was accepted) and Vec reborrows (`f(x, x)` for a `mut ref
  Vec` param).

- Stack: a definition supplied for an `extern "C" fn` declared with
  `#[stack_cost(bytes=N)]` was never checked against N, although callers'
  `#[bounded_stack]` figures in a package were computed with it. It now
  must fit (an `#[inline]` definition counted as its callers see it, without
  a frame of its own) -- the same rule as a declared `#[wcet]`. Found while
  building vani-json, whose host test's accessors needed 48 bytes against
  the 32-byte default.
- WCET: an `if` whose branch ends in `return` was charged as if execution
  continued after it, so `if c { ...; return x; } rest` cost
  cond + then + rest instead of the worse of cond + then and cond + rest.
  Every guard clause in a function added its branch to the total. The
  estimator now tracks, per statement list, the worst path that falls
  through and the worst path that has returned, and statements after an
  all-paths return cost nothing. Loops and block expressions keep the
  previous conservative sum. DhruvaOS: shell_echo_char 13,779 -> 6,769
  cycles, irq_dispatch 1.94M -> 1.02M before any kernel change.
- WCET: a call to an `extern "C" fn` cost its empty body (0 cycles plus
  the call), so a budget over assembly primitives was "proven" with free
  primitives. An extern may now declare its cost, `#[wcet(cycles=N)] extern
  "C" fn ...`: a contract, checked against a definition when the program
  has one. Without a declaration, the estimate is UNBOUNDED and the
  diagnostic names the extern. `VANIC_WCET_DUMP=1` now says which extern made a
  function UNBOUNDED. DhruvaOS: 14 budgets (irq_dispatch,
  timer_tick_dispatch, the scheduler pickers, hrtimer_irq, ...) depended on
  free primitives, and its irq_dispatch budget rose 3.1x.
- An `extern "C" fn` declaration may be satisfied by a `#[no_mangle]`
  definition with the same signature in the same program (C's declaration
  plus definition; no `declare` is emitted). A vani consumer can now supply
  what a package declares, e.g. the vani-ssh and vani-tls13 byte accessors,
  whose host tests could not link before.

- LLVM backend: an array returned by value (`fn f() -> [T; N]`) was a
  first-class `[N x T]` value at every call, return and copy. LLVM's
  instruction selection splits such a value into N scalars, each with its
  own spill slot, so a function handling a 1 KB array had a ~6 KB frame on
  ARM and thousands of instructions per copy. DhruvaOS's DHCP readers
  overflowed a 12 KB task stack this way. Array returns now go through a
  caller-provided slot (`sret`): `let x = f()` and `return f()` hand
  their own slot down, and copies are `llvm.memcpy`. Measured on ARMv6 with
  DhruvaOS's pass pipeline: a 3-deep chain of 1 KB array returns went from
  13.2 KB to 3.1 KB of stack, and from 17.9k to 0.4k lines of assembly.
  Functions taken as values, interface methods, task entry points,
  closure bodies, `extern` and `#[no_mangle]` keep the old signature.
- LLVM backend: indexing an array-valued expression (`f(x)[i]`) was an
  internal compiler error (`unreachable!`: "Index on unsupported base").

## [v0.9.7] — 2026-09-16

See `RELEASE_NOTES/v0.9.7.md` for the full writeup.

### Added

- `[expr; N]` array-repeat literal syntax.
- Uninitialized `let x: T;` for zero-default-able types.
- `mut ref T -> ref T` reborrow allowed at call-argument position.
- `[T; N]` is now `Copy` when its element type `T` is `Copy`.
- DHDL v0.1 MVP: `#[mmio(size=N)]` attribute + whole-program MMIO
  overlap check.

### Fixed

- BUG-228: `--no-std` C emission no longer pulls in `pthread.h`/`signal.h`.
- BUG-229: `strlen` no longer declared `i64`, fixing garbage on 32-bit targets.
- BUG-230: diagnostic rendering no longer panics when a `Span` lands mid-char.
- BUG-231: `FnRef` (fn-pointer value) now respects `#[no_mangle]`, not just call sites.
- BUG-232: closure-environment leak triaged and fixed.
- BUG-233: `#[bounded_stack]` no longer undercounts `extern "C"` callee stack usage.
- Closure-capture double-free fixed; added `wrapping_add`/`wrapping_sub`/`wrapping_mul`.
- Fixed 753 instances of double-encoded mojibake in diagnostic text/comments.
- `leak_sweep` no longer flags `detach()`'s own inherently-flaky LeakSanitizer finding.

---

## [v0.9.6] — 2026-08-24

Same-day CI-fix follow-up to v0.9.5. See `RELEASE_NOTES/v0.9.6.md` for
the full writeup.

### Fixed

- `tests/vtables_phase3.rs` used `step` as an interface method name,
  colliding with v0.9.5's new `step` keyword — renamed to `advance`.
- `tools/leak_sweep_baseline.json` was missing an entry for
  `examples/embedded/dma_mmio_trigger.vani`'s expected ASan SEGV
  (hardcoded hardware peripheral address, not runnable as a native
  userspace process by design) — same pattern as the existing
  `bare_metal.vani` entry.

---

## [v0.9.5] — 2026-08-24

Consolidates 21 bug fixes (BUG-202 through BUG-227) plus L29 (fully) and
L32 closed since v0.9.4 (2026-08-17), a real feature (`step N` stride
clauses), and a full 90-file tutorial accuracy audit. See
`RELEASE_NOTES/v0.9.5.md` for the full writeup; full per-bug detail lives
in `docs/TODO_CURRENT.md`.

### Added

- **`step N`**: a stride other than 1 for range-form `for` loops
  (`for i from 0 to 20 step 3`), on both `to` and `downto`. Closes L29
  completely. Same-day 62-dialect keyword-parity sweep, matching the
  `downto` precedent's full scope.
- **`vanic coverage-gaps`**: mechanical feature-combination gap-ranking
  tool for audit rounds, wired into `tools/localfuzz`.
- **`vanic check --coverage`**: feature-combination coverage scoring
  against the example corpus.
- A missing beginner-track capstone chapter
  (`beginner/14_gradebook_capstone.md`), found while auditing all 90
  tutorial files for accuracy against a current build.

### Fixed

- **BUG-202/BUG-203**: `Vec<bool>`'s LLVM backend — a wrong bit-capacity
  formula causing a crash on the first `push` past an empty literal, and
  a sign-extension bug silently corrupting every later element once any
  element was set `true`.
- **BUG-204**: `set`/`set_mut` had no bounds check at all on the LLVM
  backend, corrupting the heap on an out-of-range index.
- **BUG-206**: `vec_swap` had no bounds check on either index, on either
  backend — the 7th bug in a recurring missing-bounds-check family.
- **BUG-207**: `TypedStmt::For`/`ForIter` never updated
  `ctx.current_block` on the LLVM backend, corrupting later phi-node
  predecessors.
- **BUG-208, BUG-210, BUG-211, BUG-212, BUG-213**: a family of stale-SMT-
  fact soundness gaps — a `mut ref` call (to a user function or a
  builtin) or an ordinary branch-merge/reassignment could leave a stale
  fact in the checker's model after the state it described changed,
  letting `prove`/`requires`/`ensures` accept false claims in the worst
  cases. Consolidated into one `invalidate_facts_on_opaque_mutation()`
  method.
- **BUG-209**: `lex_ident` (every Latin-script dialect) never got
  BUG-175's mid-word-apostrophe fix — French `l'arbre` failed to parse.
- **BUG-214**: `parallel for`'s integer `+`/`*` reductions could silently
  wrap on overflow in the C backend's OpenMP-generated final combine
  step, invisible to this compiler's own checked-arithmetic guards.
- **BUG-215**: `UnionFind.find()` silently returned an out-of-range index
  unchanged instead of trapping, letting `union()` perform an
  out-of-bounds heap write — a real, exploitable memory-safety bug.
- **BUG-216, BUG-217, BUG-218**: `Vec<T>` heap corruption/leak for
  level-4 builtin types, two more RAII-type instances in `Box`/`Region`,
  a `Mutex`/`Guard`/`RwLock` SSA-LLVM naming mismatch, and a real
  `Mutex<NonCopyT>` double-free soundness gap.
- **BUG-219**: a duplicate `reduce <var> with <op>;` clause for the same
  variable reached codegen instead of being rejected.
- **BUG-220**: struct-literal arity errors reused function-call-argument
  help text verbatim ("update the function's signature" for a struct).
- **BUG-222**: `parallel for`'s integer `+` reduction could silently wrap
  on overflow in LLVM's own manually-outlined pthread-pool combine step
  (both the SSA and tree backends).
- **BUG-223**: moving a heap-owning field out of a `ref`/`mut ref` struct
  parameter was accepted by the affine checker but double-freed at
  runtime.
- **BUG-224**: `extern "C" fn ... -> Str` always spelled its return type
  `const char*`, conflicting with real libc headers (`getenv`, `strdup`)
  whose own signature isn't `const`-qualified.
- **BUG-226**: bare `vanic test` reported every Kosh package's own
  `src/lib.vani` as a spurious failed test.
- **BUG-227**: full SMT verification hung indefinitely on several Kosh
  packages (`vani-symbolic`, `vani-ml`, `vani-pde`, `vani-probability`) —
  two independent verifier-performance bugs, both fixed.
- **L32**: `नियोग<T>` (`Task<R>`'s Devanagari spelling) couldn't be used
  as an explicit type annotation, only inferred.

### Upgrade notes

- **`step` is a new reserved word** (and its translation in every
  dialect that already has `to`/`downto`). An identifier literally named
  `step` will need renaming.

---

## [v0.9.4] — 2026-08-17

Consolidates 15 bug fixes (BUG-185 through BUG-199) plus two limitations
closed (L28, L30) since v0.9.3 (2026-08-12), alongside a feature-heavy
batch for a `0.9.x` release. See `RELEASE_NOTES/v0.9.4.md` for the full
writeup; full per-bug detail lives in `docs/TODO_CURRENT.md`.

### Added

- **`detach()` for `Task<R>`**: a second, mutually-exclusive way to
  consume a spawned task handle — the thread keeps running independently
  instead of being `join`ed. Five new real-world examples.
- **`cancel <name>;`**: interrupts a `task` thread blocked in a real
  syscall (`tcp_accept`, `tcp_recv`) via `pthread_kill`/`EINTR` on POSIX
  (`CancelSynchronousIo` on Windows).
- **Real compiler warnings** (`Severity::Warning`, non-fatal): to/downto
  bounds-direction contradiction, self-assignment, unused var/param,
  identical if/else branches — plus `--deny-warnings` to escalate any
  warning to a build failure.
- **`downto`** descending for-loops rolled out to all 62 dialects
  (English-only previously).
- **Inline print format specs**: `print x:03;` / `print y:.2;`.
- **`vanic test`, phases A–F**: `#[test]`+`fn main` coexistence,
  `--filter=<substring>`, `#[should_panic]`, parallel execution by
  default (`--test-threads=N`), package-level default discovery, and
  `assert_eq_i64/f64/bool/str` builtins.
- **`tools/backend_crosscheck.py`**: new CI-wired tool running every
  passing example through both backends and asserting matching exit
  codes; found a real bug (see BUG-194 below) on its first run.
- **`\xHH`** hex byte escape in string literals (00–7f).
- **Cross-language "did you mean" parser hints** for common C/Rust/
  Python/JS/Pascal mistakes (`foreach`, `do...while`, `switch`, C-style
  `for(;;)`, `let mut`, etc.).
- Build-time caching for `sort_runtime.c`/`parallel_runtime.c` (~66%
  wall-time reduction on a typical single-file build).

### Fixed

- **BUG-185**: `print(bool)` on tree-LLVM never updated
  `ctx.current_block` after its branch/merge, corrupting later phi-node
  predecessors — `lli` rejected the module outright on any program
  printing a bool then hitting a phi-consuming construct.
- **BUG-186**: `task`/`join` inside any loop body crashed `vanic check`
  unconditionally.
- **BUG-187**: `implement` blocks were never checked against their
  interface's declared parameter *types* — a mismatch produced silently
  wrong, backend-divergent output through a `Vec<dyn Iface>` vtable call.
- **BUG-191**: `Vec<Mutex<T>>`/`Guard<T>`/`RwLock<T>`/`ReadGuard<T>`/
  `WriteGuard<T>` collapsed onto one C typedef regardless of `T`.
- **BUG-192**: a bare `assert expr;` (no custom message) on tree-LLVM,
  and `parallel for`'s internal overflow guard, both silently dropped
  their runtime-trap message.
- **BUG-193**: a fresh `OwnedStr` passed as an argument to an ordinary
  user-defined function leaked — closes the general case BUG-159–161
  only fixed for specific builtins.
- **BUG-194**: bounds-check traps exited `abort()` (134) on C but
  `exit(3)` on LLVM for the identical program — now consistent.
- **BUG-195**: a same-scope shadowed `let` inside a match-arm/`try`-
  desugar block body produced a C "redefinition" compile error.
- **BUG-196**: `while`-loop codegen on tree-LLVM never updated
  `ctx.current_block`, corrupting short-circuit `&&`/`||` PHI nodes.
- **BUG-197**: `vanic publish` could silently drop a registry-index
  entry under rapid repeated publishes (stale CDN read).
- **BUG-198**: a `mut ref` Vec mutation didn't invalidate stale SMT
  length facts, eliding a real bounds check.
- **BUG-199**: `FieldAssign` didn't invalidate stale struct-field SMT
  facts, letting the checker prove directly false claims.
- **L28**: float-to-int `as` casts were unchecked UB on both backends,
  diverging in observable exit code — now a defined runtime range check.
- **L30**: added `tcp_buf_byte_at(i: i64) -> i64` so `tcp_recv`'s
  received bytes are inspectable from vāṇī code.
- `vani_translate.py` (dev tool) was silently broken for ~24% of
  dialects — its keyword-alias table had drifted from `src/lexer.rs`;
  now regenerated mechanically with a permanent regression suite.

### Documentation

A large tutorial-accuracy pass (acronym/glossary expansion, 25 primer
chapters' false "no compiler code" claims fixed, stale language/example
counts fixed), plus L31 documented: a `detach()`'d task still running
when `main` returns can segfault under `vanic run`'s default LLVM
`lli`-JIT path — root-caused to upstream `lli`'s own teardown, not
vāṇī's emitted IR; use `vanic build` or `--backend=c` instead.

---

## [v0.9.3] — 2026-08-12

Patch release. No new language features, no breaking changes — consolidates
6 bug fixes (BUG-179 through BUG-184) since v0.9.2, most of them in the
SMT-based bounds/overflow-elision pass shared by all four backends, plus a
tutorial-coverage pass and a QEMU cross-compile testing tool. See
`RELEASE_NOTES/v0.9.3.md` for the full writeup; full per-bug detail lives in
`docs/TODO_CURRENT.md`.

### Fixed (SMT bounds-elision soundness — BUG-181, 182, 183)

- **BUG-181** (memory-safety): a stale fact from before a `while` loop let
  the bounds-check elision pass "prove" a loop-mutated index always
  in-bounds using only its first-iteration value — an unconditional,
  always-reachable out-of-bounds memory access (SIGSEGV on the C backend,
  silent unbounded out-of-bounds heap reads on LLVM), not a narrower edge
  case. Fixed by disabling that elision for any index lexically inside a
  loop body — a deliberate, permanent soundness-over-performance trade-off
  (see `docs/v1_limitations.md`'s new **L26**).
- **BUG-182**: the same stale-fact shape at a loop's *exit*, not its
  interior — restoring the pre-loop fact snapshot wholesale (including
  facts about any variable the loop body reassigned) combined with the
  loop's own fresh post-loop facts into an internally contradictory fact
  set, from which the solver could "prove" anything, including a wildly
  out-of-range constant index being in-bounds.
- **BUG-183**: the identical stale-fact shape recurred at four more merge
  points besides loop exits — `if`/`else`, `if let`, `while let` (which had
  no fact-restore mechanism at all), and the `select`-statement loop
  desugar — plus a second, independent leak source at two of those sites:
  `env`'s own constant-tracking bypassing the fact list entirely.

### Fixed (other)

- **BUG-179**: a minimal `bptr_new` + `bptr_len` program with no `bptr_get`
  call anywhere crashed both backends outright — the `Option<i64>`
  enum type they both unconditionally referenced was never registered
  unless `bptr_get` was actually called somewhere in the program.
- **BUG-180**: an explicit generic type annotation (`Option<i64>`,
  `Result<T,E>`, or any user generic) on a `let` inside an
  `unsafe(...) { }` block or a `task { }` spawn block failed to resolve
  at all, regardless of what the annotation actually named.
- **BUG-184**: `--big-o`'s complexity-classification pass listed 3
  wrong/nonexistent builtin names (a `btreemap_contains_key` typo, plus
  two builtins — `btreeset_get`, `bst_search` — that don't exist),
  silently misclassifying real `BTreeMap`/`Bst` lookups as O(1) instead
  of O(log n). Advisory-annotation-only; never affected compiled code.

### Added

- **`tools/install-cross-qemu.sh`**: local QEMU + cross-toolchain install
  script for AArch64/RISC-V64 testing on this machine's Debian/Ubuntu-family
  setup, with a `--check`-only verify mode.
- **Tutorial coverage**: filled documentation gaps for ~150 previously-
  undocumented builtins, a RISC-V/RVV specifics section in the SIMD
  tutorial, and `clone`/`clone_at` docs.

### Internal

- `scripts/release.py` now refuses to tag a release while
  `RELEASE_NOTES/`/`CHANGELOG.md` still hold unfilled scaffold
  placeholders (the gap that let v0.9.2 ship with `TODO` stubs
  untouched) — see this file's own `## [v0.9.2]` entry, backfilled
  retroactively as part of the same fix.

---

## [v0.9.2] — 2026-08-11

Patch release. No new language features beyond positional `break`/`continue`
targets (below), no breaking changes — consolidates roughly 38 bug fixes
(BUG-141 through BUG-178) found across several audit rounds and a systematic
ASan/LeakSanitizer sweep since v0.9.1 (2026-08-07 through 2026-08-11). See
`RELEASE_NOTES/v0.9.2.md` for the full sweep-by-sweep writeup; full per-bug
detail lives in `docs/TODO_CURRENT.md`.

### Added

- **Positional `break`/`continue` targets** (BUG-176): `break inner` /
  `outer` / `middle` now resolve by loop-nesting *depth* rather than
  requiring a declared label, closing a feature gap three pre-existing
  `examples/edge_cases/mix_break_*.vani` files had been testing against
  code that was never actually implemented.

### Fixed (leak / use-after-free sweep — BUG-153–161, 2026-08-09–10)

- A systematic ASan/LeakSanitizer sweep of the full example corpus
  (BUG-153/154) found a real leak and a general use-after-free, then
  traced the same root shape to three more independent call sites over
  the next two days: a closure returned from (or simply called inside) a
  function leaked its captured-environment struct (BUG-155/156); a fresh
  `OwnedStr` narrowed to a `Str` — via a struct field assignment
  (BUG-157/158, confirmed general, not async-specific despite an initial
  narrower diagnosis, and separately confirmed to recur inside the async
  state-machine transform) or as a bare function-call argument
  (BUG-159) — could dangle or leak depending on the call shape; and the
  same escape vector recurred narrowly in `hashmap_get`/
  `contains_key`/`remove` and every `Trie` key operation (BUG-160/161).

### Fixed (backend safety / consistency — BUG-141–149, 162–164)

- **BUG-146–149**: four independent missing-bounds-check gaps found by a
  dedicated audit round: `Box<dyn Iface>` forward-declaration ordering
  plus a shift-amount width mismatch (BUG-146), `clone_at()` (BUG-147),
  `vec_remove_at()` (BUG-148), and fixed-size array indexing on
  tree-LLVM (BUG-149) — each a genuine unguarded out-of-bounds access on
  at least one backend.
- **BUG-141–145**: an `i64`-narrower `set()`/`set_mut()` call producing a
  mismatched LLVM call signature, a top-level `const` colliding with a
  same-named parameter in the checker's root scope, a nonexistent
  `.len` field reference in tree-C for fixed-array `while`-loop
  indexing, interface methods/local `let` annotations missing an
  existing type-existence check, and an unguarded overflow in LLVM
  `parallel for`'s GOMP trip-count arithmetic for any reduction
  operator.
- **BUG-162**: both LLVM runtime safety guards (overflow, div-by-zero,
  shift-range, bounds) exited silently on trap — now print the same
  kind of message the C backend already did.
- **BUG-163**: a struct field of type `Vec<T>` had NO bounds check on
  its index read on tree-LLVM — an unguarded out-of-bounds read, not
  just a message-parity issue.
- **BUG-164**: SSA-C rejected *any* `Vec<T>`-returning function outright,
  silently falling the entire enclosing program back to the slower
  tree-C path rather than just that one function.

### Fixed (soundness / localization — BUG-166–170)

- **BUG-167** (soundness): the SMT identifier sanitizer collapsed every
  non-ASCII character to the same single underscore, aliasing distinct
  variables with different non-Latin names into one SMT symbol — a real
  proof-soundness bug, not a cosmetic one.
- **BUG-166**: mojibake-corrupted `async`/`await` spellings in 4
  languages, zero non-English `eprint` coverage, and 2 dialect-purity
  violations.
- **BUG-168**: both backends spliced raw non-ASCII source identifiers
  directly into target-language symbol names at several call sites
  instead of mangling them, a latent crash/collision risk BUG-167's fix
  made newly reachable.
- **BUG-169/170**: two structure-keyword parity rounds across the
  India-language and "global language" dialect tables (59 of 60+
  dialect functions had at least one missing keyword), plus a
  SOV-vs-SVO grammar consistency check and a Pashto dead-multi-word-key
  fix.

### Fixed (native-speaker linguistic review + example corpus — BUG-171–175)

- **BUG-171**: a native-speaker-style review across ~40 dialects (Tiers
  A–D) found real word-choice mistakes, cross-dialect keyword
  contamination, and `prove`-vs-`assert` mixups — and, independently, a
  widespread `vec(0)`-is-not-an-empty-vec bug affecting 46 example
  files. Khmer/Burmese/Lao/Amharic and Tier E flagged for real human
  review rather than further automated passes.
- **BUG-172**: 66 pre-existing example-corpus failures closed (unqualified
  `Some`/`None`, dropped `ref`, `Box(...)` vs `box(...)`, block-bodied
  `match` arms, a genuine Georgian type-name-recognition compiler bug,
  several dialect-specific one-offs).
- **BUG-173**: `src/lsp.rs`'s completion keyword lists had drifted 263
  stale entries from the lexer's real tables; now mechanically
  regenerated (`tools/regen_lsp_keywords.py`) with a CI test guarding
  future re-drift.
- **BUG-174**: `break i;`/`continue i;` with `i` a plain local variable
  (not a loop label) was unconditionally misparsed as a label
  reference.
- **BUG-175**: the lexer treated any bare `'` as a label-start token
  even mid-identifier, breaking Hebrew geresh notation
  (`פיבונאצ'י`); fixing it exposed a second, previously-unreachable gap
  in both backends' identifier-mangling for `'`.

### Fixed (backend edge cases — BUG-177/178)

- **BUG-177**: a closure bound inside a block-expression `let` (as
  opposed to a top-level `let`) failed to compile on the C backend.
- **BUG-178**: `abs()` on an integer narrower than `i64` crashed the
  LLVM backend with a type-mismatched `@llabs` call.

---

## [v0.9.1] — 2026-08-07

Patch release consolidating roughly 70 bug fixes across five sweeps since
v0.9.0: the testing-matrix sweep below (BUG-68–80, 2026-08-02), a 49-row
feature-combination gaps sweep (BUG-81–104, 2026-08-03–04), 8 more bugs
found by `tools/localfuzz` random-mutation fuzzing (BUG-105–112,
2026-08-04–05), a root-cause-pattern audit across 8 categories (BUG-113–125,
2026-08-05–06), and a final day combining 15 directly-found bugs with a
full triage of a 77-item localfuzz backlog (BUG-126–140, 2026-08-07). No new
language features or breaking changes. See `RELEASE_NOTES/v0.9.1.md` for the
full sweep-by-sweep writeup; full per-bug detail for every number lives in
`docs/TODO_CURRENT.md`.

### Fixed (testing-matrix sweep, BUG-68–80)

- **BUG-68**: `ensures` clauses the SMT encoder couldn't fully verify (e.g. a `ref` struct parameter's field) were silently treated as PROVEN instead of erroring — a real soundness gap, not just a missing-feature restriction. Struct-field SMT modeling is now general (any struct-typed binding, not just literal-initialized locals), so this class of contract is now genuinely checked instead of rubber-stamped. Also fixed: a loop invariant over a struct field mutated via `p.field = ...;` inside the loop body was incorrectly rejected as "not preserved."
- **BUG-69**: `vec_fill` crashed the LLVM backend ("PHI node entries do not match predecessors!") whenever called anywhere after a plain `if` statement in the same function.
- **BUG-70**: constructing a user-defined generic struct (`Box2 { items: ... }`) broke with "unknown struct type" once a second instantiation of that same generic struct existed anywhere in the program — same bug class as the `Result`/`Option` construction bug fixed previously, just never re-checked for user-defined generic structs.
- **BUG-71**: generic type inference through a `ref Vec<T>` parameter bound `T` to the whole `Vec` instead of its element type, for any `T` (not container/generics-specific — even `T = i64` was affected).
- **BUG-72**: a generic function specialized over a `Tuple` type parameter crashed the LLVM backend with an invalid identifier (unescaped `[`/`]` in the mangled name).
- **BUG-73**: BUG-70's fix didn't cover a generic struct literal nested inside a `vec(...)` call's arguments — the natural way to write "a `Vec` of a generic struct."
- **BUG-74**: an enum variant payload shaped `Tuple` containing an `Array` (e.g. `(i64, [i64; 3])`) was incorrectly rejected as unsupported, and once admitted, crashed the C backend (typedef-ordering + an invalid array-assignment initializer).
- **BUG-75**: `clone_at` on a `Vec` element of a mixed-payload-type enum silently corrupted every scalar payload on the LLVM backend (e.g. `Num(7)` cloned as `Num(0)`); the C backend was unaffected.
- **BUG-76**: `Option<UserEnum>.None` crashed the LLVM backend — the payload-less-variant zero-placeholder codegen was missing a case for enum-typed payloads.
- **BUG-77**: an `extern "C" fn` returning a small struct by value crashed the LLVM backend the first time it was actually called (declaring one alone compiled fine) — the System V x86-64 ABI lowering only had the parameter-passing half of the fix, not the return-value half.
- **BUG-78**: any function taking a fixed-size array of tuples or structs (`[Tuple; N]` / `[Struct; N]`) by value crashed the C backend with an invalid parameter declaration.
- **BUG-79**: a struct field of SIMD type (`vec128<T>`/`vec256<T>`/`vec512<T>`) crashed the C backend with an invalid field declaration.
- **BUG-80**: `Option<Array<T,N>>` crashed the C backend when matched — wrong local-variable type spelling in the generated match arm, then (once fixed) an invalid C array-assignment initializer.

### Fixed (feature-combination gaps sweep, BUG-81–104)

49-row sweep across 11 categories (SIMD x containers/generics, generics x
concurrency handles, SMT contracts x generics/enums, async x everything,
`dyn` dispatch x generics, `try`/`?` x containers, thin-coverage collections,
FFI x generics, a 3-way affine-ownership x generics x containers nesting,
pattern-match depth, and boundary confirmations). Roughly 15 bugs found,
nearly all the same root cause recurring at different call sites: a
monomorphization/codegen "find every use of X" walker covering only a
handful of the AST's shapes, not all of them. Full per-bug detail in
`docs/TODO_CURRENT.md` and `docs/FEATURE_COMBINATION_GAPS_TODO.md`.

### Fixed (localfuzz-found bugs, BUG-105–112)

8 bugs found by `tools/localfuzz` random-mutation fuzzing, most notably
**BUG-110**: both SSA backends — the default codegen path for most vāṇī
programs — silently emitted fully unchecked arithmetic (no overflow,
divide-by-zero, or shift-range guards) regardless of what the checker had
determined was needed. The single most impactful fix in this release.

### Fixed (bug-pattern audit, BUG-113–125)

Organized by root-cause *pattern* rather than feature combination, across 8
categories. Highlights:

- **BUG-116**: the SSA path never lowered `requires` clauses at all — a
  violated precondition hit a fully unguarded raw `sdiv` on the default
  backend, a genuine silent safety hole.
- **BUG-113/115/117/120/135**: a recurring class of "raw `abort()` instead
  of a clean `exit(3)`" sites across both backends and both codegen paths
  (`requires` guards, Vec bounds checks, `#[bounded(N)]` recursion guards,
  checked-arithmetic guards) — each caused `lli` to print a misleading
  internal-crash-report banner for an ordinary, expected trap.
- **BUG-121**: `HashMap<K, bool>` produced invalid LLVM IR.
- **BUG-122**: two more packed-bit `Vec<bool>` layout gaps (nested-Vec
  construction, struct-field reads) beyond the one already fixed earlier.
- **BUG-124**: an entire family of real ARM Linux cross-compile targets
  (`arm-unknown-linux-gnueabi`/`gnueabihf`) misclassified as bare-metal,
  failing to link any program.
- **BUG-125**: found while verifying BUG-124's fix — AVX-512 sort-runtime
  code had no non-x86 fallback, failing to link on the same real cross
  target even after BUG-124 was fixed.

### Fixed (localfuzz backlog triage + new bugs, BUG-126–140)

15 bugs found and fixed directly in one day, then a separate pass triaging
a 77-item backlog of never-reviewed localfuzz findings (42 no longer
reproduced, 9 were a documented trap-code convention rather than bugs, the
rest false positives from the fuzzer mutating test programs into broken
control flow, not real compiler defects). Highlights:

- **BUG-130**: `vanic run` masked a signal-killed child as a bare exit code
  `1` instead of `128 + signal`.
- **BUG-133 / BUG-134**: `ensures` and `invariant` clauses gained real
  runtime enforcement, closing the long-standing asymmetry with `requires`
  — an SMT-undecidable clause now compiles clean with a runtime guard
  instead of either being silently ignored or blocking the build.
- **BUG-136**: the C backend's raw `abort()` traps (bounds/overflow/
  divide-by-zero/shift, deliberately not converted to `exit(3)`) didn't
  flush stdio, silently discarding any buffered `print` output before the
  crash.
- **BUG-137**: tuple-destructure `let (a, b) = ...;` shadowing (same names,
  same scope) failed to even compile on the C backend.
- **BUG-138**: a `u32`-typed `Vec` index reaching `clone_at`/`vec_remove_at`/
  the `simd*_load`/`simd*_store` family produced invalid LLVM IR.
- **BUG-139**: the checker never validated that a struct field, enum
  variant payload, or function parameter/return type actually names a real
  declared type — an undeclared type name (or a Rust-ism like `String`
  instead of `OwnedStr`) was silently accepted as long as it was never
  actually constructed.
- **BUG-140**: `parallel for` with a pathological loop range (an extreme
  start bound) silently executed zero iterations on the C backend instead
  of trapping — a genuine GCC OpenMP undefined-behavior case that the
  compiler now guards against.

### Documentation

- `tutorials/src/intermediate/09_ffi.md` — added a worked example for an `extern "C"` function *returning* a small struct by value (previously only parameter-passing was demonstrated; BUG-77 was found because this direction had never actually been exercised against a real linked C function).
- `tutorials/src/intermediate/04_generics_iface.md` — added a worked example constructing two different instantiations of the same user-defined generic struct in one program (BUG-70/BUG-73's exact scenario, now verified fixed).
- `tutorials/src/intermediate/12_smt_deepdive.md` — the "works today / doesn't yet" table now lists struct-field access in `requires`/`ensures`/`prove` as supported, reflecting BUG-68's fix.
- `tutorials/src/advanced/05_simd.md` — added a worked example of a struct holding both a `vec128<T>` field and a plain `Vec<T>` field (BUG-79's exact scenario, now verified fixed).
- `tutorials/src/intermediate/10b_runtime_errors_primer.md` — corrected two stale claims describing pre-BUG-129/BUG-130 behavior as still current (a `requires` clause on a `ref Vec<T>` parameter no longer hits a different SIGABRT-raising code path; `vanic run --backend=c` no longer masks a signal-killed child's exit code as a bare `1`); documented `ensures`/`invariant`'s new runtime-enforcement behavior (BUG-133/134); added a short addendum on the stdout-preservation fix (BUG-136).
- `tutorials/src/intermediate/12b_compile_time_vs_runtime_primer.md` — the "`requires`/`ensures`/`invariant` (at the failing site)" section and closing summary now describe all three contract kinds uniformly, reflecting BUG-133/134.

---

## [v0.9.0] — 2026-07-26

### Added

- **Ref-capturing closures can now be real `Closure` values** — a `[ref name]`-capturing closure (previously only usable as a same-scope call-by-name shorthand) can now be passed as an argument to a `Closure(...)->...`-typed higher-order function parameter, on both backends.
- **Non-escape enforcement for ref-capturing closures** — returning one, or storing one in an outer-scope `Vec<Closure(...)->...>`, is now rejected at compile time with a clear diagnostic, matching the existing protection for plain `ref` locals.
- **`vani-optimize` (Kosh package) gained `Closure`-accepting variants** of its gradient-descent functions (`gradient_descent_fixed_closure`, `armijo_line_search_closure`, `gradient_descent_backtracking_closure`), additive alongside the originals — lets an objective function capture data by reference instead of needing it as a global.

### Fixed

- **BUG-5 / L25**: `print`/`f64_to_str` scientific-notation exponent width differed between the C and LLVM backends on Windows (`1e+06` vs `1e+006`).
- **BUG-6**: a standalone unary-minus float literal (e.g. `-3.0` as a bare call argument) panicked the LLVM backend at codegen, even though `vanic check` accepted it cleanly.
- **BUG-7**: the scope-escape analyzer missed a struct-with-ref-field escaping through an intermediate `let` binding — confirmed via direct execution as a live dangling reference, not just a diagnostic-timing gap.
- **BUG-8 (LLVM backend only)**: indexing through a `ref`-typed `Vec` struct field silently read garbage — the field's own struct address was used one pointer level too shallow.
- **BUG-9**: the `FieldAssign` scope-escape check could be fooled when the assignment target was reached through a `ref`/`mut ref` parameter rather than an owned local (the parameter's lexical depth doesn't reflect the real, longer, caller-side lifetime of what it points to).
- **BUG-10**: a function merely *taking* a `Closure(...)->...`-typed parameter failed to compile unless some closure literal elsewhere in the same program happened to construct that exact shape — would have broken every existing consumer of a library adding such a function, not just been inert for them.
- **BUG-11 (C backend only)**: a closure shape referencing a `Vec<T>` could have its struct typedef ordered before `Vec<T>`'s own, if nothing else in the program triggered early Vec-bundle emission.
- **BUG-12**: the `push()` scope-escape check had the identical `mut-ref`-parameter flaw BUG-9 fixed for `FieldAssign`, for the same reason.

### Documentation

- `tutorials/src/intermediate/06_closures.md`, `06a_closures_primer.md`, and `03e_lifetimes_primer.md` updated — all three previously claimed ref-capturing closures were entirely unsupported; corrected, with a verified worked example added to the main closures chapter.
- New `docs/ref_capturing_closures_design.md` records the full scoping, implementation, and bug-fix history behind this release's closures work.

---

## [v0.8.1] — 2026-07-24

### Added

- **`f64_to_str_fixed` builtin** — fixed-precision float-to-string formatting (Rust `{:.N}` / C `%.*f` equivalent).
- **`sort_by` widened to any `Copy` `Vec<T>` element** (MATH-2), not just `i64`/`f64`.

### Fixed

- **Async fn returning `ref T` was broken** — a regression from this release's own nested-ref-return check: `async fn` desugars to a plain fn returning `Future<T>` *before* the elision check runs, so every legal `async fn f(...) -> ref T` was indistinguishable from an illegal nested ref and rejected. `Future<T>` is now unwrapped before the check applies.
- **Two ref-related compiler crashes** — a `ref`/`mut ref` nested inside a tuple or generic return type (`(ref i64, ref i64)`, `Option<ref i64>`) crashed the LLVM backend or produced malformed IR instead of a diagnostic; printing a `ref` value hit the same unhandled-type gap in `print`/`eprint`. Both now produce clean diagnostics.
- **L23 phase 2: `pub(kosh)` wrongly rejected same-project sibling-module access** — only cross-package (`[deps]`) access to a `pub(kosh)` item should be rejected; a sibling module in the same project is now correctly allowed, matching the tutorials' worked example.
- **BUG-1: `file_read_line`/`stdin_read_line` undefined at LLVM link time** — no LLVM implementation existed; both SSA backends also silently mangled the calls into a bogus user-fn symbol instead of erroring.
- **BUG-3: C-backend Vec-bounds optimizer hint false-aborted** on the standard "zip two different-length Vecs" pattern by asserting bounds safety inside `if`-guarded branches too aggressively.
- **BUG-4: `implement`/`methods on` blocks didn't parse `#[attr]`-prefixed methods** — same gap already fixed for `module` bodies; both now share `parse_attributed_fn`.
- **S-13/S-15 diagnostic span pointed at the wrong token** — the composite-safety-tag (`asil_d`, `do178c_level_a`, etc.) missing-`#[bounded_stack]`/`#[wcet]` diagnostic pointed past the end of the annotated function instead of at it.
- **BUG-2 (`wcet`): struct-literal field expressions weren't recursed into** — a struct literal calling real functions in its fields was under-counted to a flat 5-cycle estimate, letting `vanic check` accept a WCET budget below the function's real worst case.
- **MATH-1: `sort()` on `Vec<i64>`/`Vec<f64>` crashed under `vanic run`/`test`** — the JIT path never linked `sort_runtime.c`, unlike the AOT build path.

### Documentation

- Kosh math-library ecosystem TODO items (MATH-1, MATH-2, BUG-2) marked done; C-backend and implement-block gaps found while building `vani-bignum` tracked and then closed.
- New chapter 34 (lifetimes: multi-ref returns, scalar-ref dead end) and targeted C++ equivalents cross-referenced into the generics/interfaces primers and glossary.
- `pub(kosh)`/region+arena/`print` f64-formatting tutorial fixes; recursive/self-referential `Box<Self>` limitation documented; subsystem test-filter reference table added to `ONBOARDING.md`.
- All 5 open safety-standards TODO items marked resolved.

---

## [v0.8.0] — 2026-07-22

### Added

- **`pub(kosh)` enforcement** — a `pub(kosh)` item is now correctly rejected when referenced by a *different* Kosh package (`[deps]` consumer) via `pkgname::item`, closing the L23 gap from v0.7.0's namespacing arc. Intra-module and same-package access are unaffected. Known remaining gap: same-project sibling-module access to a `pub(kosh)` item is also currently rejected (stricter than intended, not a regression) — see `docs/v1_limitations.md` L23.

---

## [v0.7.0] — 2026-07-22

### Added

- **Kosh package dependency namespacing** — every `[deps]` package is compiled inside its own namespace; call its functions as `pkgname::item` instead of unqualified. Closes a real name-collision gap (a dependency's function could collide with a vāṇī builtin or another dependency and be an unrecoverable compile error).
- **Fully transitive, diamond-safe dependency resolution** — a dependency of a dependency resolves automatically, deduplicated by `(name, version)`; two packages sharing a third dependency resolve to one compiled copy instead of a silent missing-function error.
- **Circular Kosh dependency detection** — rejected at compile time with a full cycle-chain diagnostic (`pkg_a -> pkg_b -> pkg_a`), reusing the Tarjan SCC algorithm behind `vanic acyclicity`.
- **Migration diagnostic** — an unqualified call to a dependency function now suggests the qualified fix (`did you mean matrix::mat_zeros?`) instead of a bare unknown-function error.
- **`vani.lock` records the full resolved dependency graph**, not just direct `[deps]` entries.
- **`vanic add` sanitizes non-identifier package names** into valid `[deps]` keys automatically (a `[deps]` key is now a namespace identifier).

### Fixed

- **Release pipeline never attached binaries to any GitHub release** (verified back through v0.4.0) — `actions/download-artifact@v4`'s nested-subdirectory layout defeated the "flatten" step, a self-referential no-op. Fixed with `merge-multiple: true`. Also added retention: only the 3 most recent releases keep binaries attached.

### Documentation

- `pub(kosh)` visibility tier documented as unenforced (behaves identically to `pub`) — pre-existing gap, not introduced by this release. Tracked as L23 in `docs/v1_limitations.md`.

---

## [v0.6.0] — 2026-07-21

### Added

- **Generic trait bounds inline syntax** — `fn f<T: Iface>(x: T)` as sugar for `where T is Iface` (G1).
- **Slice/vec destructure patterns in `match`** — `[first, .., last]` on `Vec<T>` and `[T; N]` (L1).
- **`#[repr(C)]` / `#[repr(packed)]` struct layout attributes** (L2).
- **`select { await poll then binding { body } }`** — round-robin async select, desugars to `while true` + guards (L3).
- **Runtime integer overflow guards (Add/Sub/Mul)** with SMT elision when `requires` bounds prove safety (L4).
- **Closures capture non-`Copy` (affine) bindings** — move-capture semantics, single-call enforcement, scope-exit Drop guard (L5).
- **`Vec<bool>` packed bit-array** — 64 elements per `u64` word, same API (XL1).
- **`vanic test`** — built-in `#[test]`-attribute test runner (XL2).
- **`for await x in <Option<T> expr>`** stream syntax, desugars to `while let` (XL3).
- **Multi-pass generic monomorphization** — nested generic call chains (`f<T>` calling `g<T>` calling `h<T>`) now specialize correctly (XL4).
- **`Atomic<f64>`** — `new`/`load`/`store`; `atomic_fetch_add` explicitly rejected on `f64` (G3).
- **`vanic audit-safety` + `vanic publish` safety-coverage gate** — verifies `#[bounded_stack]`/`#[wcet]` coverage wherever eligible; `vanic publish` hard-blocks on any gap (`--allow-partial-safety-coverage` escape hatch).
- **`file_open` gains a required `buffered: bool` argument** — `buffered: false` calls `setvbuf(..., _IONBF, 0)` for crash-safe unbuffered writes. **Breaking**: old 2-arg calls are now a compile error.

### Performance

- Sort: pdqsort replaces Lomuto quicksort (branchless block partition, Tukey ninther, heapsort fallback) — 32% faster on 1M integers.
- Sort: O(n) pattern detection for sorted/reverse-sorted input.
- Sort: AVX-512 bitmask scan in the block-partition hot path — ~5% further improvement.
- Parallel `for … reduce`: persistent pthread pool replaces per-invocation thread spawn — 36% faster on 50M-element reduction.
- `getelementptr inbounds` on all Vec/Array GEPs (SSA-LLVM backend) — 18% faster sieve benchmark.

### Fixed

- `vanic run` misreporting a failed `assert` as a stack overflow on Windows (`abort()`/`SIGABRT` vs LLVM's crash handler) — now uses `exit(3)`.
- `vanic publish`/`vanic vendor` silently dropping a package's own vendored path dependencies from the published tarball.
- `sha256_file` corrupting checksums on Windows (GNU coreutils' backslash-escape prefix glued onto the hash by a naive whitespace split).
- `clone_at` on `Vec<(i64, OwnedStr)>` — missing Tuple/OwnedStr codegen arms in both backends (G2).

---

## [v0.5.3] — 2026-07-17

Feature + performance release. See `RELEASE_NOTES/v0.5.3.md` for the full writeup.

### Added

- **Generic trait bounds inline syntax** (G1) — `fn f<T: Iface>(x: T)` as sugar for `where T is Iface`.
- **`clone_at` on `Vec<(i64, OwnedStr)>`** (G2) — Tuple + `OwnedStr` element support.
- **`Atomic<T>` extended to `f64`** (G3).

### Performance

- pdqsort replacing Lomuto introsort; ascending/reverse-sorted pattern-detection passes; AVX-512 bitmask scan for the sort partition step; persistent pthread pool for `parallel for`; `getelementptr inbounds` on every Vec/Array GEP.

### Fixed

- LSP test helper's `Uri` construction (fluent-uri API compatibility).

---

## [v0.5.2] — 2026-07-17

Security patch release.

### Fixed

- Bumped `lsp-types` 0.94 → 0.97 to drop a transitive `idna < 1.0` dependency (Dependabot-flagged GHSA advisory).

---

## [v0.5.1] — 2026-07-17

Feature release, closing out the L-series and XL-series work queued after v0.5.0. See `RELEASE_NOTES/v0.5.1.md` for the full writeup.

### Added

- **Closure capture of affine (non-Copy) bindings** (L5).
- **`select { await poll then binding { body } }` syntax** (L3).
- **Runtime integer overflow guards for `Add`/`Sub`/`Mul`** (L4), with SMT elision.
- **Slice/vec destructure patterns in `match`** (L1).
- **`#[repr(C)]` / `#[repr(packed)]` struct layout attributes** (L2).
- **`Vec<bool>` packed bit-array representation** (XL1).
- **`vanic test` built-in test runner** (XL2).
- **`for await x in expr` stream syntax** (XL3).
- **Multi-pass monomorphizer** (XL4) — fixes nested generic function chains a single pass couldn't fully resolve.

### Fixed

- A curly-quote encoding bug in `parser.rs`, found while building the `vanic test` runner.
- CI: a shadowing XL2 test arm that had silently broken the `test` subcommand's own test coverage.

---

All notable changes to vāṇī (vanic) are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).
Versions follow [Semantic Versioning](https://semver.org/).

---

## [v0.5.0] — 2026-07-15

### Added

- **`if let` / `while let`** — bind enum payload variables in conditional and loop position (M1).
- **Or-patterns** — combine multiple patterns in one match arm with `|`; compiler expands before type-checking (M2).
- **Pattern guards** — `Opt.Some(n) if n > 0 then …` refines which values an arm matches; guarded and unguarded arms for the same variant merge into one switch case with an `if`/`else` (M3).
- **`vec512<T>` + `simd512_*` builtins** — 512-bit SIMD targeting AVX-512/SVE-512/RVV VLEN=512; 7 builtins: splat, load, store, add, sub, mul, reduce_add (M4).

### Fixed

- **OwnedStr double-free in by-value enum match** — scrutinee Drop is now suppressed only when the arm body is a direct move-out (`Var(binding)`), not for view-only or no-binding arms (M5).
- **Generic T inference through user-defined Apply constructors** — `unify_param_to_arg` now strips the `"Name__"` prefix from monomorphized struct/enum names to recover the concrete T, fixing garbage specialization names like `unbox__Struct_Wrap__i64__` (M6).

---

## [v0.4.5] — 2026-07-13

### Changed

- **README.md** — restored C-scenic / Rust-ic introduction paragraph and full
  Trademark section (unregistered common-law marks + third-party marks notice).
  Added naming/disambiguation note for the `vanic` CLI binary.
- **`benchmarks/README.md`** — updated performance table to v0.4.5 actuals
  (fresh 3-run median, `-O3 -march=native`). vāṇī wins or ties C in 9 of 12
  benchmarks. Rewrote "Where vāṇī wins" and "Open gaps" sections to reflect
  closed gaps (sieve, matrix, parallel-sum, array-stats, linked-list, hashmap).
  Removed stale v0.2.1-dev analysis.
- **`benchmarks/results/RESULTS.md`** — regenerated from fresh 12-benchmark
  run (2026-07-13 20:17). All 12 benchmarks with bar charts.

---

## [v0.4.4] — 2026-07-13

### Changed

- **README.md** — benchmark catalogue and results links added to Key docs table.
- **`docs/language_manual.md`** — four correctness fixes:
  - `for i in 0 to n` corrected to `for i from 0 to n` (canonical range syntax).
  - `parallel for` reduce syntax fixed to `reduce sum with +;` form.
  - `Channel<T, N>` added to Concurrency section with example and primitive-selection table.
  - Editor integration (LSP) expanded: names `intent-lsp` binary, links to
    per-editor setup guide in `tutorials/src/installation.md`.

---

## [v0.4.3] — 2026-07-13

### Changed

- **README.md restructured** — 5 108 lines condensed to ~120. Removed internal
  arc ledger, duplicate language reference, and scattered sections. Now a clean
  landing page with one example, install snippet, and links to real docs.

### Added

- **`docs/language_manual.md`** — full language reference: types, ownership,
  control flow, closures, SMT, safety attributes, SIMD, file I/O, bare-metal,
  tooling, FFI, and glossary.
- **`docs/languages.md`** — all 57 human-language dialects with per-dialect
  native-speaker verification status. Section renamed from
  "Indian-subcontinent-first" to "Global Language Coverage".
- **`docs/philosophy.md`** — design rationale, affine ownership rationale,
  Rust/C++ comparisons, and why Rust for the compiler core.

---

## [v0.4.2] — 2026-07-13

### Added

- **`scripts/sync_version.py`**: single source of truth for the project version.
  Reads `Cargo.toml` and patches the "Current version" line in `RELEASING.md`
  and the version line in `TODO.md`. Run after every Cargo.toml bump.
- **`.githooks/pre-commit`**: blocks commits when any version-bearing doc is
  stale relative to `Cargo.toml`. Install once per clone:
  `git config core.hooksPath .githooks`.

---

## [v0.4.1] — 2026-07-13

### Added

- **`Vec<f64>` builtin parity (F64-2 – F64-5)**: `vec_sum`, `vec_mean`,
  `vec_min`, `vec_max`, `vec_argmin`, `vec_argmax`, `vec_median`,
  `vec_kth_smallest`, `vec_fold`, `vec_map`, `vec_filter`, `vec_swap`,
  and `vec_dot` now accept `Vec<f64>` arguments. Both the C and LLVM
  backends emit dedicated `double`-typed helpers. All operations that
  previously required a `Vec<i64>` now work identically on `Vec<f64>`.
- **`#[no_nan]` safety attribute (T2.4)**: new primitive that rejects
  calls to builtins with a documented NaN-as-error-sentinel contract:
  `f64_nan()` (explicit NaN constructor) and `vec_kth_smallest` on
  `Vec<f64>` (returns quiet NaN `0x7FF8000000000000` on out-of-bounds).
  Automatically implied by `#[asil_d]`, `#[do178c_level_a]`,
  `#[iec_61508_sil3]`, and `#[iec_61508_sil4]`. Composes with
  `#[no_float]`. 6 lib tests cover rejection, acceptance, nesting,
  and composite implication.

---

## [v0.3.1] — 2026-07-11

### Fixed — CI / Test Harness

- **AArch64 and RISC-V CI**: added `z3` to `apt-get install` in both QEMU
  jobs; all `smt::tests::*` and `*_invariant_keyword_compiles` tests now pass
  on AArch64 and RISC-V (previously failing with "no SMT solver available").
- **`intentc` deprecation warning**: the legacy `intentc` binary alias no longer
  emits its deprecation warning when stderr is not a TTY. CI, scripts, and
  integration tests now get clean stderr; interactive terminal users still see
  the hint.
- **`parser.rs` doctest**: grammar notation in a doc comment was being executed
  as a Rust doctest, failing with `E0762: unterminated character literal` on
  Devanagari single-quoted strings. Fenced the block as ` ```text `.
- **Amharic example files**: `keywords.vani` and `verified.vani` used `ለ`
  (the Amharic lexer keyword for `for`) as a parameter name, causing a parse
  error in the formatter. Renamed to `ሎ`.
- **RISC-V env-var race**: `complexity_pass_silent_without_opt_in` now holds
  `env_lock()` and clears `INTENT_MAX_COMPLEXITY` / `INTENT_CHECK_COMPLEXITY`
  before calling `enforce_complexity`, preventing leakage from
  `complexity_pass_runs_when_invoked_directly` under QEMU sequential scheduling.
- **Cargo.toml version**: aligned to `0.3.1` — the `v0.3.0` release tag was
  created without bumping `Cargo.toml` (remained at `0.2.3`); this release
  corrects the drift.

### Tests — Known Issues Tracked (marked `#[ignore]`)

Seven integration tests are now explicitly ignored pending underlying fixes:
- `run_parallel_example_proves_race_free_and_runs` — LLVM IR emits atomic load
  without alignment; `lli` rejects it.
- `windows_snprintf_dprintf_shim_roundtrip` — LLVM IR undefined value
  `%t3.c.addr` in `echo_p3b_str_local`'s snprintf path.
- `windows_tcp_echo_blocking_three_clients` — LLVM IR undefined value
  `%t3.fd.addr` for TCP fd locals in `tcp_multi_echo`.
- `intentc_test_expands_directory_arg_to_intent_files` and
  `intentc_test_passes_for_all_examples_and_fails_on_violated_assertion` —
  `echo_with_timeout.vani` LLVM IR has undefined value for async TCP locals.
- `intentc_check_accepts_directory_and_summarizes` — some example `.vani` files
  with `prove` statements fail z3 verification at `check` time.
- `llvm_backend_run_produces_same_output_as_c` — `tcp_echo.vani` LLVM IR has
  undefined values for socket locals.
- `fmt_roundtrips_every_example` — multiple translated example files have
  pre-existing formatter parse errors (keyword-as-identifier, `Box<Vec<T>>`
  type parsing). Amharic files fixed; remaining languages need systematic audit.

Two lib tests conditionally ignored on non-x86 targets:
- `mixed_place_assign_leaf_owned_str_emits_drop` and
  `mixed_place_assign_leaf_vec_emits_drop` — C backend drop emission for
  mixed-place index+field assign is architecture-dependent; `free()` call not
  emitted on AArch64 or RISC-V. Investigation tracked.

---

## [0.2.3] — 2026-07-05

### Performance — Builtins & Hash

- **`vec_fill(n, val)` builtin**: new `Vec<T>` bulk-initializer — allocates with
  `malloc` then fills with `memset` (for `i8` elements) or a phi-based fill loop
  (for wider types). Eliminates the 2M sequential `push()` calls in the sieve
  benchmark. Sieve gap vs C: 1.25× → **vāṇī 4% faster** (13.1ms vs 13.5ms).
  Available in both tree-LLVM and C backends. SSA-LLVM backend correctly routes
  programs using `vec_fill` or `set(mut ref ...)` to tree-LLVM.
- **Multiply-shift hash**: replaced the FNV-1a 8-step byte loop in all hashmap/
  hashset `__hash_key` functions (i64 and f64 key variants) with a 3-instruction
  PCG multiply + XOR-fold (`k * 6364136223846793005 ^ (result >> 33)`). Reduces
  per-hash cost from ~48 operations to 3; hashmap benchmark: 42ms → 41ms.
- **SSA-LLVM routing fix**: `set_mut` (in-place `set(mut ref ...)`) was not in
  the SSA-LLVM reject list, causing programs without `push_mut` to fall through
  to the SSA backend which emits undefined `@fn_set_mut`. Added `set_mut` and
  `vec_fill` to the reject list; affected programs now correctly use tree-LLVM.

---

## [0.2.2] — 2026-07-05

### Performance — Compiler & Benchmarks

- **`opt -O3` / `llc -O3`**: upgraded the LLVM pipeline from `-O2` to `-O3`,
  enabling more aggressive inlining, loop unrolling, and auto-vectorization.
  Fibonacci gap closed from 1.90× → 1.57×; matrix now at parity with C;
  parallel sum and array statistics now beat C (vāṇī faster).
- **Benchmark correctness fix**: all C/C++ benchmark files used bare `long`
  which is 32-bit on Windows/MinGW, giving wrong outputs and an unfair 2×
  SIMD advantage (32-bit fits 2× more elements per AVX2 register than 64-bit).
  Changed all 20 C/C++ files to `int64_t` / `PRId64` (`fib`, `sieve`,
  `matmul`, `sort`, `graph_index`, `graph_weakptr`, `parsum`, `hash`, `list`,
  `alloc`, `stats`). With a fair comparison, vāṇī beats C in 6/10 benchmarks.
- **Fibonacci gap analysis**: the remaining 1.57× gap vs GCC is due to GCC's
  O3 recursive tree-inlining pass (3–4 levels inline, ~25 labels / 337 ASM
  lines for 2 real call sites). LLVM has no equivalent pass; the gap is ~φ
  (≈ 1.618) as predicted. vāṇī already beats GCC with `noinline` (866ms vs
  1116ms), confirming LLVM's tail-call elimination gives a 1.29× advantage
  over naive recursion.
- **Benchmark runner**: fix stale `opt -O2` header; fix array statistics
  description to note vāṇī uses parallel reduces while C/C++/Rust are
  sequential.

---

## [0.2.1] — 2026-07-04

### Performance — Compiler & Benchmarks

- **Sieve Vec<i8>**: switched sieve benchmark from `Vec<i64>` to `Vec<i8>`
  (8× smaller working set fits L1/L2 instead of spilling to L3); sieve gap vs C
  closes from 3.35× to 1.03× (near parity).
- **`hashmap_with_capacity(n)`**: new builtin pre-allocates a power-of-two slot
  table ≥ 2n, eliminating incremental grow rehashing; hashmap gap closes from
  1.94× to ~1.0× parity with C. Wired in checker, LLVM backend, and C backend.
- **FNV-1a hash restored**: reverted a Fibonacci-hash experiment (`k * Φ`) that
  caused a 4× hashmap regression; FNV-1a iterative hash reinstated across all 6
  codegen sites (4 template + 2 concrete).
- **Runtime thread count**: parallel-for thread default now reads
  `std::thread::available_parallelism()` at compile time instead of a hardcoded
  4; `OMP_NUM_THREADS` env-var still overrides. Host builds scale automatically.
- **Alloca hoisting**: scalar `let` allocas moved to function entry block; local
  accumulators in outlined parallel-for functions hoisted similarly, enabling
  LICM and better register allocation.
- **Benchmark runner**: fix Unicode crash on Windows cp1252 console; auto-detect
  vanic from repo `target/release/`; upgrade C/C++ to `-O3 -march=native` and
  Rust to `-C opt-level=3 -C target-cpu=native` for a fair native comparison;
  deleted stale `RESULTS_SAMPLE.md`; regenerated `RESULTS.md` with 4-language
  (C / C++ / Rust / vāṇī) comparison table.

---

## [0.2.0] — 2026-07-01

### Added — Tooling

- **`vani_translate.py` v3 — 57-language translator** — expanded from 5 to 57
  supported languages; SOV word-order rewriting for 20 languages; `--llm` flag
  for AI-assisted translation of comments, strings, and identifiers via
  Anthropic / OpenAI / Ollama backends.
- No compiler or language changes.

---

## [0.1.9] — 2026-06-23

### Added — Language

- **Named loop labels** — `label: for/while` + `break label` + `continue label`;
  any nesting depth; undefined label produces a clear compile error. Both the
  SSA-C and LLVM backends emit correct labeled exits.
- Supersedes the positional break keywords (`break inner/middle/outer`)
  introduced in v0.1.8; plain `break` / `continue` still target the innermost
  loop.
- 3 new adversarial tests.

---

## [0.1.8] — 2026-06-23

### Added — Language

- **Block comments `/* ... */`** — multi-line, arbitrarily nested; unterminated
  comment produces a clean diagnostic (no panic).
- **Print block `print { ... }`** — groups multiple print lines under one
  `print` keyword; each `;`-terminated item becomes a separate output line.
- **Positional break** — `break inner` / `break middle` / `break outer` exit a
  loop by nesting position. (Superseded by named labels in v0.1.9.)
- Both C and LLVM backends; 8 new adversarial tests.

---

## [0.1.7] — 2026-06-21

### Added — Docs / Tutorials

- **10 new tutorial pages (~1 650 lines)** covering: function pointers as
  first-class values, native file I/O primer + worked examples, advanced math
  library deep-dive, Vec statistics and combinators, condition variables,
  cross-compilation primer, function attributes reference, advanced collections
  (Graph/BST/Trie/SkipList/UnionFind/BloomFilter/Deque), and full `vanic` CLI
  reference.
- No compiler changes; test count unchanged.

---

## [0.1.6] — 2026-06-21

### Added — Language / Tooling

- **`--target=<triple>`** — cross-compilation to arbitrary LLVM targets; passes
  `--mtriple` to `llc`; selects cross-linker via `$CROSS_CC` or `<triple>-gcc`;
  bare-metal triples (containing `none` or `eabi`) suppress libc/OpenMP/pthread
  linker flags.
- **`--no-std` (C backend)** — suppresses all `#include` lines; emits a minimal
  typedef preamble (`uint8_t`, `int64_t`, `size_t`, `uintptr_t`, `NULL`);
  auto-activates for bare-metal triples.
- **`#[link_section = "..."]`** — places function in the named linker section
  (C: `__attribute__((section(...)))`; LLVM IR: `section "..."`).
- **`#[no_mangle]`** — suppresses `intent_` prefix and Unicode mangling in both
  backends; linker scripts can reference the bare vāṇī function name.
- **`mmio_read_u8` / `mmio_write_u8`** — 8-bit volatile MMIO builtins.
- **`mmio_read_u16` / `mmio_write_u16`** — 16-bit volatile MMIO builtins.
- **QEMU user-mode run** — `vanic run --target=<linux-triple>` transparently
  invokes `qemu-<arch>-static`.
- Resolves L19 in `docs/v1_limitations.md` (all 5 bare-metal sub-gaps: target
  flag, no-std, no_mangle, link_section, narrow MMIO widths).

---

## [0.1.5] — 2026-06-21

### Added — Language

- **Native file I/O** — `FileHandle` affine RAII type; automatically `fclose`d
  at scope exit. New builtins: `file_open`, `file_is_ok`, `file_read_line`,
  `file_write`, `file_close`, `file_flush`, `stdin_read_line`, `flush_stdout`.
  Both C and LLVM backends.
- **`eprint` statement** — writes to stderr; syntax identical to `print`; both
  backends route through `fprintf(stderr, ...)`.
- Resolves L18 in `docs/v1_limitations.md` ("native file I/O").

---

## [0.1.4] — 2026-06-20

### Fixed — Compiler

- **Non-Copy elements in tuples** — `(OwnedStr, i64)` and similar tuples
  containing non-Copy types were previously rejected with "v1 tuples are
  Copy-only"; now fully supported across both backends. `ast.rs`,
  `checker.rs`, `backend_c.rs`, and `backend_llvm.rs` all updated.
- **`Box<T>` as enum variant payload** — `Option<Box<T>>` and any enum with a
  `Box<T>` payload were rejected by the checker; now accepted. Scope-exit and
  per-slot drop handlers added in both backends.

### Fixed — Docs

- Tutorial site broken-link sweep (19 files): wrong GitHub repo URLs, wrong
  relative paths, ellipsis placeholder URLs — all repaired.
- `SUMMARY.md` duplicate `installation.md` entry removed (caused mdBook to
  render the page starting from an anchor, dropping all content above it).

---

## [0.1.3] — 2026-06-19

### Added — Installation docs

- **System requirements table** in `INSTALL.md` — minimum tool versions
  (Rust 1.75+, z3 4.8+, LLVM 14–22, gcc/clang 9+, Python 3.8+ optional).
- **Tested OS matrix** — explicit per-row verification status across Ubuntu
  20.04 / 22.04 / 24.04, Debian 10 / 12, Arch, Fedora, Windows 11 (GNU),
  WSL2; macOS marked ⚠️ unverified pending hardware.
- **Older Linux (Debian 10 Buster) subsection** — step-by-step guide to
  install z3 4.8.17 from the GitHub pre-built binary (glibc 2.27, compatible
  with Buster's glibc 2.28) when the apt repo only ships z3 4.4.1 (too old).
  Includes fallback `--backend=c` note to avoid the older LLVM 7 in Buster's apt.

### Changed — Docs

- `INSTALL.md` test counts updated to **2421+** throughout (was 2089).
- Windows status note updated to 2026-06-19.

---

## [0.1.2] — 2026-06-19

### Added — Language / Parser

- **SOV fn / struct / enum declarations** — name-first top-level shapes now supported
  (`add(a, b) -> i64 fn { … }`, `Point struct { … }`, `Dir enum { … }`).
  Parser rewrites token stream to canonical order; all downstream passes are unchanged.
  Wired in top-level and module-body dispatchers with `parse_match_arms_block` refactor.
- **Devanagari aliases for `extern` / `type` / `intent` / `invariant`** verified and
  tested: `बाह्य` / `प्रकार` / `उद्देश्य` / `अपरिवर्तनीय`.
- **`intentc` deprecation warning** — startup prints a migration notice toward `vanic`.

### Added — Platform ABI

- **Win64 struct-return classifier** — `is_ffi_safe_struct_win64`: size ∈ {1, 2, 4, 8}
  bytes only; platform-specific rejection hint.
- **AArch64 struct classifier** — `is_ffi_safe_struct_aarch64`: HFA (1–4 identical
  f32/f64 fields) OR all-scalar ≤ 16 bytes.
- `is_ffi_safe_struct` dispatches per target at compile time (SysV / Win64 / AArch64).

### Added — Dialect purity

- Sub-dialect gate (`spelling_supports_dialect`) verified across all 45 Devanagari
  structure-keyword aliases; stale doc comment in `enforce_language_purity` corrected.
- 2 new dialect-rejection tests: Marathi-pragma rejects Sanskrit-only `अन्यथा`; Hindi-pragma
  rejects Marathi-only `थांब`.

### Added — Tutorials

- `tutorials/src/advanced/02b_barrier_primer.md` — Barrier intuition, API, worked 3-thread example.
- `tutorials/src/advanced/02c_rwlock_primer.md` — RwLock state encoding, RAII guards, writer-starvation caveat.
- `tutorials/src/intermediate/04d_default_methods_primer.md` — default methods and blanket impls.
- All three added to `tutorials/src/SUMMARY.md`.

### Added — Tooling

- **`tools/vani_translate.py` v2** — auto-detect source language from pragma; `--verify`
  round-trip flag; `--list-keywords` markdown table; `--batch` directory mode;
  `--inplace` with `.bak` backup; UTF-8 stdout fix for Windows.

### Changed — Docs / Examples

- All Devanagari examples organised under `examples/language/{sanskrit,hindi,marathi}/`
  (14 Sanskrit, 12 Hindi, 12 Marathi); each carries a `// श्री।` header.
- `STATUS.md` / `TODO.md` condensed; pre-Arc-8 history moved to `*_ARCHIVE.md` files.
- `docs/v1_limitations.md`: L13 updated (SOV fn/struct/enum now supported; match-as-stmt
  stays keyword-first). L15/L16/L17 marked resolved.

### Distribution

- `v0.1.2` tagged and published to crates.io (`cargo install vanic`).

---

## [0.1.1] — 2026-06-18

### Added — Language

- **`Barrier`** — N-thread rendezvous primitive (`barrier_new(n)` / `barrier_wait(mut ref b) -> bool`).
  Stack-by-value, affine. Uses a generation counter to prevent ABA races under futex/WaitOnAddress.
  Both C and LLVM backends with inline IR lowering.
- **`RwLock<T>` / `ReadGuard<T>` / `WriteGuard<T>`** — readers-writer lock parametric over any value
  type T. `rwlock_read` acquires a shared read guard; `rwlock_write` acquires an exclusive write guard.
  RAII drop releases the lock. State encoding: 0=unlocked, N>0=N concurrent readers, -1=write-locked.
  Per-T C struct bundles + LLVM preamble types. Both backends.
- **Parametric `Mutex<T>` / `Guard<T>`** — previously i64-only; now any element type (integers,
  bool, struct, enum). Per-T C bundles via `collect_mutex_specs` + `emit_mutex_bundle`.
- **Parametric `Channel<T, N>`** — struct and enum element types now accepted in addition to
  integer widths and bool. C backend uses `c_element_storage` + `memset` zero-init; LLVM backend
  uses `channel_slot_llvm_string` for aggregate slots. Naming is consistent across both backends.
- **Traits phase 2** — default methods in interface declarations; blanket impls (`implement<T> Iface for Wrapper<T> where T is Iface`).
  Satisfiability checking with bounded generics.

### Added — Package manager (kosh)

- Runtime download URL configurable via `config.json`; custom CA certificate file support for
  private registries via `cafile` field.

---

## [0.1.0] — 2026-06-18

First public release. vāṇī compiles, verifies, and runs programs written
in a readable, proof-annotated language with affine types, closures,
generics, async/await, and a package manager.

### Added — Language

- **Generics** — `struct Foo<T>`, `enum Option<T>`, `fn id<T>(x: T) -> T`.
  Methods blocks and interface implementations on generic instantiations
  (`methods on Pair<i64>`, `implement Sumable for Pair<i64>`). Bounded
  generics via `where T is Cmp`. Full monomorphization to concrete types.
- **First-class closures** — `let f = fn(x: i64) -> i64 { x * 2 };`
  By-value captures and `[ref xs]` reference-capture syntax. `Closure(T) -> R`
  fat-pointer type for higher-order functions. Built-in HOF:
  `vec_map`, `vec_filter`, `vec_fold`.
- **`match` enum exhaustiveness** — payload exhaustiveness checking; rejects
  bindings on variants that carry no payload.
- **`forall` quantifiers** — `prove forall x: i64, x + 0 == x;` in proof
  positions. SMT layer emits `(forall ((x Int)) ...)` for Z3 discharge.
- **`break value` / labeled loops** — `let x = loop { break 42; };`
  and `'outer: while … { break 'outer; }`.
- **`volatile_read` / `volatile_write`** — MMIO builtins for embedded targets,
  gated by `INTENT_TARGET_EMBEDDED=1`.
- **`unsafe(reason = "…") { … }`** — explicit unsafe blocks with mandatory
  justification string. Raw pointer types `*const T` / `*mut T`,
  `Pool<T>` / `Handle<T>` generational-handle allocator, `Tainted<T>` wrapper.
- **`try` / `?` operator** — desugars for `Option<T>` and `Result<T, E>`
  return types. Postfix `?` form.
- **`pub use` re-exports and glob imports** — `pub use module::item;`,
  `use module::*;` resolved through facade modules.

### Added — Async

- **v3.1 async/await** — `async fn`, `await`, task structs synthesized per
  async function, poll-based execution model, `CancelToken` auto-plumbing,
  multi-task scheduling, `io_recv_async` / `io_send_async` / `io_accept_async`.
- **epoll / WSAPoll** — non-blocking TCP, `epoll_new/add_read/wait_one/close`,
  cooperative echo server in a single OS thread.
- **Windows async TCP** — full IOCP → WSAPoll/select rewrite for Windows
  compatibility; WSAECONNRESET handled.

### Added — Package manager (Kosh)

- **`vani.toml` manifest** — `[package]` (name, version, entry) and `[deps]`
  with semver constraints (`^1.0`, `~1.2`, `>=1.0`, exact).
- **`vani.lock`** — lockfile with SHA-256 checksums; verified at install time.
- **`vanic add <name>[@constraint]`** — resolves from registry, downloads
  tarball, extracts to `vendor/`, updates manifest and lockfile.
- **`vanic publish`** — builds tarball, checks publisher authorization,
  creates GitHub Release, appends to sparse index.
- **`vanic vendor`** / **`vanic remove`** / **`vanic search`** / **`vanic update`**.
- **Publisher governance** — `vanic apply-publisher` (accept agreement + open
  GitHub issue), `vanic registry-approve`, `vanic registry-blacklist`.
- **Registry** live at `https://enthusiasticgeek.github.io/kosh-index`.

### Added — Diagnostics

- **Elaboration on 597 diagnostic sites** — every compiler error includes a
  WHAT / WHY / HOW explanation. 20+ families: `type_mismatch`,
  `duplicate_declaration`, `duplicate_parameter`, `match_wrong_pattern_type`,
  `iface_missing_method`, `pure_fn_calls_non_pure`, `builtin_wrong_arg_type`,
  and more.

### Added — Internationalization

- **62 non-English keyword dialects** — Sanskrit, Hindi, Marathi, Bengali,
  Gujarati, Punjabi, Tamil, Telugu, Kannada, Malayalam, Odia, Assamese,
  Sinhala, Nepali, Urdu, Sindhi, Punjabi-Shahmukhi, Persian, Pashto,
  Spanish, French, Russian, German, Italian, Portuguese, Dutch, Swedish,
  Norwegian, Danish, Finnish, Hebrew, Armenian, Georgian, Japanese, Mandarin,
  Korean, Arabic, Amharic, Tibetan, Mongolian, Cherokee, Lao, Vietnamese,
  Hausa, Yoruba, Indonesian, Malay, Swahili, Filipino, and more.
  Activated via `// vani-lang: <name>` pragma.
- **LSP dialect-aware completion** — keyword autocomplete respects the active
  dialect pragma.

### Added — Tooling

- **LSP (`intent-lsp`)** — hover types, go-to-definition, diagnostics,
  semantic-token highlighting, completion. Works on broken documents.
- **Big-O annotation** — `--big-o[=auto|force|off]` flag annotates each
  function's asymptotic complexity in compiler output.
- **`install.sh` / `install.ps1`** — one-line installers for Linux/macOS
  and Windows that download the correct release binary.
- **GitHub Actions release workflow** — tag push builds 5 target triples
  (Linux x86_64/aarch64, macOS x86_64/aarch64, Windows x86_64) and
  attaches archives to the GitHub release.

### Fixed

- LLVM: `fcmp une` for `!=` so NaN != NaN evaluates to true (IEEE 754).
- LLVM: `Vec<Box<dyn Iface>>` element slot size (8 → 16 bytes for fat pointer).
- LLVM: per-element drop in `Vec<Box<T>>__free`.
- SSA/LLVM: `select` for aggregate captures instead of self-bitcast.
- SSA backends: runtime bounds guards for `InstrKind::Index { checked }`.
- Checker: `as` int-to-int cast wraps at compile time rather than rejecting.
- Checker: `MethodCall` receiver not consumed by `skip_call_args`.
- Checker: generic struct names resolved at `StructLit` lookup sites.
- Checker: `try`-desugar accepts `Option<T>` / `Result<T,E>` return types.
- Checker: glob import resolves `pub use` re-exports.
- Big-O: sort-outside-loop correctness (O(n log n) not O(n)).
- Windows: full end-to-end test parity on Windows 11 (GNU toolchain).
- Windows: WSAPoll/select replaces IOCP shim; stale-fd close on disconnect.

---

## [v0.3.0] — 2026-07-10

Active development. See [RELEASING.md](RELEASING.md) for the roadmap and
[docs/TODO_CURRENT.md](docs/TODO_CURRENT.md) for the current work queue.

### Feature — QEMU system-mode bare-metal integration (SIMD-10, 2026-07-10)

`vanic run` now supports QEMU system-mode via `--qemu-machine=<board>`. For
bare-metal triples (`arm-none-eabi`, `riscv32-unknown-none-elf`, etc.), adding
`--qemu-machine=lm3s6965evb` (or any supported board) builds an ELF and
launches `qemu-system-arm -machine lm3s6965evb -nographic -semihosting -kernel
<elf>` automatically. Supported boards: `lm3s6965evb`, `mps2-an385` (ARM),
`sifive_e`, `sifive_u` (RISC-V 32), `virt` (AArch64). Env-var override:
`QEMU_SYSTEM_<ARCH>`. Six new unit tests in `src/main.rs`.

### Feature — `vec256<T>` and `simd256_*` builtins (SIMD-9, 2026-07-10)

Added `vec256<T>` — a 256-bit SIMD register type — alongside seven
`simd256_*` builtins (`simd256_splat`, `simd256_load`, `simd256_store`,
`simd256_add`, `simd256_sub`, `simd256_mul`, `simd256_reduce_add`). Lane
counts are twice those of `vec128<T>` (e.g. `vec256<f32>` has 8 lanes). LLVM
IR type is `<N x T>`; on x86-64+AVX2 this lowers to `ymm` registers; on
AArch64 without SVE, to two 128-bit NEON registers. Eight files changed;
two lib tests; three edge-case files (`mix_simd256_basic.vani`,
`mix_simd256_i32_mul.vani`, `xfail_simd256_type_mismatch.vani`).

### CI — AArch64 and RISC-V QEMU lib-test jobs (SIMD-6, SIMD-7, 2026-07-10)

Added two CI jobs to `.github/workflows/ci.yml`:

- **`test-aarch64-qemu`**: `cargo test --lib --target aarch64-unknown-linux-gnu`
  under `qemu-aarch64-static`. Validates parser, type-checker, SSA lowerer, and
  both backends on emulated AArch64. vanic is pure Rust (no native LLVM
  dependency) so cross-compilation requires no special toolchain.
- **`test-riscv64-qemu`**: `cargo test --lib --target riscv64gc-unknown-linux-gnu`
  under `qemu-riscv64-static`. Validates correctness on emulated RV64GC.

Both jobs run on every push to `main` via `ubuntu-latest`.

### Test — `ARR` bucket confirmed live (SIMD-8, 2026-07-10)

Fixed-size arrays (`[T; N]` type, `[e0, …]` literal, `a[i]` indexing) are
confirmed working. Added `mix_arr_indexing.vani` (ARR+SCAL) and
`mix_arr_struct_elems.vani` (ARR+STRT) to `examples/edge_cases/`.
`TEST_MATRIX.md` ARR row is now filled. Pin raised 87 → 89.

### Performance — SSA LLVM backend alwaysinline optimisations (2026-07-03)

Three `alwaysinline` changes that let LLVM's LICM and ConstraintElimination
passes work across function-call boundaries:

- **`@__intent_bounds_check` always-inline + `@llvm.assume`**: bounds check
  is expanded inline at every `xs[i]` site. GVN can now eliminate duplicate
  checks in the same block; ConstraintElimination eliminates checks where the
  loop condition already implies `idx < len` (BFS outer loop: `while head <
  queue.len { curr = queue[head] }`).

- **`set_mut` always-inline**: `set(mut ref xs, i, v)` expands to an inline
  GEP + store. LLVM LICM then hoists the data-pointer load out of enclosing
  while-loops, giving the sieve inner loop register-resident base address —
  matching C's direct array-index throughput.

- **`push_mut` always-inline**: `push(mut ref xs, v)` expands inline. LLVM
  sees the grow-path branch as unlikely and keeps Vec fields in registers
  across BFS queue iterations.

Results vs thread-local baseline (2026-07-01):

| Benchmark | before | after | Δ |
|-----------|--------|-------|---|
| Sieve | 66.8 ms | 51.4 ms | −23 % |
| BFS | 56.1 ms | 43.5 ms | −22 % |
| HashMap | 65.2 ms | 50.8 ms | −22 % |
| Array stats | 106.2 ms | 82.0 ms | −19 % |
| Parallel sum | 556.1 ms | 474.3 ms | −15 % |
| Fibonacci | 1028 ms | 875.9 ms | −15 % |

---

### Performance — thread-local reduction accumulation (2026-07-01)

Replaced per-element `atomicrmw seq_cst` ops in `parallel for … reduce`
regions with **per-thread stack-local accumulators**. The parallel body now
accumulates into a non-atomic local; a single `atomicrmw` (or CAS loop for
`*`) per thread combines the result at the parallel region's exit.

Results vs prior baseline:

| Benchmark | before | after | Δ |
|-----------|--------|-------|---|
| Parallel sum (50 M elems) | 1300 ms | 556 ms | −57 % |
| Array statistics (10 M elems) | 499.7 ms | 106.2 ms | −79 % |
