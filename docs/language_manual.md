# vāṇī Language Manual

> **Quick navigation** — use your browser's in-page search (`Ctrl-F` / `Cmd-F`).
> The [Tutorial Book](https://enthusiasticgeek.github.io/vani-compiler/) covers the
> same material with worked examples and exercises.

---

## Contents

1. [Syntax conventions](#syntax-conventions)
2. [Multilingual keywords](#multilingual-keywords)
3. [Types](#types)
4. [Ownership and references](#ownership-and-references)
5. [Control flow](#control-flow)
6. [Functions and closures](#functions-and-closures)
7. [Structs, enums, and generics](#structs-enums-and-generics)
8. [Collections](#collections)
9. [Strings](#strings)
10. [Error handling](#error-handling)
11. [Modules and visibility](#modules-and-visibility)
12. [Concurrency](#concurrency)
13. [Async / await](#async--await)
14. [SMT verification](#smt-verification)
15. [Safety attributes](#safety-attributes)
16. [SIMD and vectorization](#simd-and-vectorization)
17. [File I/O](#file-io)
18. [Bare-metal and cross-compilation](#bare-metal-and-cross-compilation)
19. [Tooling reference](#tooling-reference)
20. [FFI and linking](#ffi-and-linking)
21. [Glossary](#glossary)

---

## Syntax conventions

vāṇī accepts multiple spellings for most constructs. All aliases resolve to the
same AST node — generated code is identical regardless of which form you use.
The compiler ships 62 dialects across 26 scripts (see §[Multilingual keywords](#multilingual-keywords)).

| Canonical | Accepted aliases |
|-----------|-----------------|
| `let`     | `assign` |
| `return`  | `give`, `give_back`, `give back` |
| `pub`     | `public` |
| `module`  | `mod` |
| `fn`      | (no alias; keyword-first) |

Comments: `//` single-line, `/* … */` block (nesting supported).

Contextual keywords: `len` is the length builtin only when `(` follows
(`len(xs)`, `xs.len()`). `join`, `detach` and `cancel` are task operations
only when a task name follows (`join worker;`). Everywhere else, all four are
ordinary identifiers: `let len: i64`, a parameter named `cancel`, or a
function named `join`.

Human-language aliases are enabled per file with `// vani-lang: hindi` (or any
supported dialect). See [Language Coverage](languages.md).

---

## Multilingual keywords

vāṇī ships 62 dialects across 26 scripts. The tables below show every
structural keyword in **English → Sanskrit → Hindi → Marathi**; the same
pattern extends to all other dialects (see [Language Coverage](languages.md)).

Enable dialect purity per file:

```vani
// vani-lang: sanskrit

कार्य योग(क: i64, ख: i64) -> i64 { पुनरागम क + ख; }
```

### Declarations and visibility

| English | Sanskrit (*saṁskṛta*) | Hindi (*hindī*) | Marathi (*marāṭhī*) |
|---------|----------------------|-----------------|---------------------|
| `fn` | `कार्य` *kārya* | `फलन` *phalan* | `कार्य` *kārya* |
| `let` / `assign` | `माना` *mānā* | `माना` *mānā* | `मान` *māna* |
| `struct` | `संरचना` *saṁracanā* | `संरचना` *saṁracanā* | `संरचना` *saṁracanā* |
| `enum` | `विकल्प` *vikalpa* | `गणन` *gaṇan* | `गणन` *gaṇan* |
| `const` | `स्थिर` *sthira* | `स्थिर` *sthira* | `स्थिर` *sthira* |
| `pub` / `public` | `सार्वजनिक` *sārvajanik* | `सार्वजनिक` *sārvajanik* | `सार्वजनिक` *sārvajanik* |
| `module` / `mod` | `खण्ड` *khaṇḍa* | `मॉड्यूल` *mōḍyūla* | `मॉड्यूल` *mōḍyūla* |
| `use` | `उपयोग` *upayog* | `उपयोग` *upayog* | `उपयोग` *upayog* |
| `extern` | `बाह्य` *bāhya* | `बाह्य` *bāhya* | `बाह्य` *bāhya* |
| `interface` / `trait` | `संकेत` *saṅket* | `संकेत` *saṅket* | `संकेत` *saṅket* |
| `implement` / `impl` | `कार्यान्वित` *kāryānvit* | `कार्यान्वित` *kāryānvit* | `कार्यान्वित` *kāryānvit* |
| `where` | `यत्र` *yatra* | `जहाँ` *jahāṃ* | `जिथे` *jithe* |
| `is` | `अस्ति` *asti* | `है` *hai* | `आहे` *āhe* |

### Control flow

| English | Sanskrit | Hindi | Marathi |
|---------|----------|-------|---------|
| `return` / `give` | `पुनरागम` *punarāgama* | `लौटाओ` *lauṭāo* | `परत` *parat* |
| `if` | `यदि` *yadi* | `अगर` *agar* | `जर` *jar* |
| `else` | `अन्यथा` *anyathā* | `नहीं तो` *nahīṁ to* | `नाहीतर` *nāhītar* |
| `while` | `यावत्` *yāvat* | `जबतक` *jab tak* | `जोपर्यंत` *jopar­yaṃta* |
| `for` | `प्रति` *prati* | `के लिए` *ke liye* | `साठी` *sāṭhī* |
| `from` | `से` *se* | `से` *se* | `से` *se* |
| `to` | `तक` *tak* | `तक` *tak* | `तक` *tak* |
| `break` | `विराम` *virāma* | `रुको` *ruko* | `थांब` *thāmba* |
| `continue` | `अग्रे` *agre* | `आगे` *āge* | `पुढे` *puḍhe* |
| `match` | `मेल` *mela* | `मिलान` *milān* | `जुळवा` *juḷvā* |
| `then` | `तदा` *tadā* | `तो` *to* | `तर` *tar* |

### References and mutation

| English | Sanskrit | Hindi | Marathi |
|---------|----------|-------|---------|
| `ref` | `दृष्ट्या` *dṛṣṭyā* | `देखो` *dekho* | `पहा` *pahā* |
| `mut` | `परिवर्तनीय` *parivartanīya* | `परिवर्तनीय` *parivartanīya* | `बदल` *badla* |

### Verification

| English | Sanskrit | Hindi | Marathi |
|---------|----------|-------|---------|
| `requires` | `अपेक्षित` *apekṣita* | `चाहिए` *cāhiye* | `पाहिजे` *pāhije* |
| `ensures` | `सुनिश्चयित` *sunishcayita* | `निश्चित` *nishcit* | `निश्चित` *nishcit* |
| `prove` | `प्रमाण` *pramāṇa* | `सिद्ध करो` *siddha karo* | `सिद्ध करा` *siddha karā* |
| `assert` | `सिद्धम्` *siddham* | `सुनिश्चित` *sunishcit* | `खात्री` *khātrī* |
| `invariant` | `अपरिवर्तनीय` *aparivartanīya* | `अपरिवर्तनीय` | `अपरिवर्तनीय` |

### I/O

| English | Sanskrit | Hindi | Marathi |
|---------|----------|-------|---------|
| `print` | `लिख` *likha* | `लिखो` *likho* | `लिहा` *lihā* |
| `eprint` | `त्रुटिलिख` *truṭilikha* | `त्रुटिलिखो` *truṭilikho* | `दोषलिहा` *doṣalihā* |

`eprint`'s dialect coverage shipped 2026-08-10 (BUG-166) -- until
then only the bare English spelling existed anywhere in the lexer.

### Concurrency

| English | Sanskrit | Hindi | Marathi |
|---------|----------|-------|---------|
| `parallel` | `समानांतर` *samānāntara* | `समानांतर` *samānāntara* | `समानांतर` *samānāntara* |
| `reduce` | `संक्षेप` *saṁkṣepa* | `संक्षेप` *saṁkṣepa* | `संक्षेप` *saṁkṣepa* |
| `task` | `नियोग` *niyog* | `नियोग` *niyog* | `नियोग` *niyog* |
| `join` | `संयोजन` *saṁyojan* | `संयोजन` *saṁyojan* | `संयोजन` *saṁyojan* |

### Devanagari type names

| English type | Devanagari | Romanization |
|-------------|-----------|--------------|
| `i64` | `पूर्णांक` | *pūrṇāṃka* |
| `f64` | `दशांश` | *daśāṃśa* |
| `bool` | `तर्क` | *tarka* |
| `Vec` | `सूची` | *sūcī* |
| `i8`/`i16`/`i32` | `पूर्णांक८`/`१६`/`३२` | width-explicit |
| `u8`…`u64` | `अहस्ताक्षरित८`…`६४` | unsigned |

Integer and float literals accept Devanagari digits `०–९` (U+0966–U+096F).
`५ * २` parses as `5 * 2`; `३.१४` as the f64 `3.14`.

### SOV (verb-final) statement shapes

For Sanskrit / Hindi / Marathi, the parser accepts **verb-at-end order**
alongside keyword-first:

| Construct | Keyword-first | SOV form |
|-----------|--------------|----------|
| `let` | `माना x: i64 = 5;` | `x: i64 = 5 माना;` |
| `return` | `पुनरागम x;` | `x पुनरागम;` |
| `print` | `लिख x;` | `x लिख;` |
| `prove` | `प्रमाण expr;` | `expr प्रमाण;` |
| range `for` | — | `i प्रति 0 से 3 तक { … }` |

Top-level `fn` / `struct` / `enum` declarations remain keyword-first (SOV
there would feel forced). `match` SOV is available inside SOV-let.

---

## Types

### Scalar types

| Type | Width | Notes |
|------|-------|-------|
| `i8` `i16` `i32` `i64` | 8–64 bit signed | `i64` is the default integer |
| `u8` `u16` `u32` `u64` | 8–64 bit unsigned | |
| `f32` `f64` | 32/64-bit float | |
| `bool` | 1 bit logical | `true` / `false` |

### Compound types

| Type | Syntax | Notes |
|------|--------|-------|
| Fixed array | `[T; N]` | stack-allocated, Copy |
| Vector | `Vec<T>` | heap-allocated, affine |
| SIMD 128-bit | `vec128<T>` | 4×f32, 2×f64, 16×i8, … |
| SIMD 256-bit | `vec256<T>` | 8×f32, 4×f64, … (AVX2/SVE/RVV) |
| Tuple | `(T, U)` | positional fields |
| String (borrowed) | `Str` | `&str` equivalent; `len()` |
| String (owned) | `OwnedStr` | heap, affine |
| Optional | `Opt<T>` | `Opt.Some(x)` / `Opt.None` |
| Result | `Result<T, E>` | `Result.Ok(x)` / `Result.Err(e)` |
| Box | `Box<T>` | heap pointer, affine |
| Interface object | `dyn Iface` | fat pointer, heap |

### Casts

```vani
let x: i64 = 3;
let y: f64 = x as f64;
let z: i32 = y as i32;   // truncates
```

**Implicit conversions are lossless only.** A number converts without a
cast exactly when the destination holds every value of the source type:

- integer -> wider integer that covers its whole range (`u8 -> u16`,
  `u32 -> i64`); never narrowing (`i64 -> u32`) or sign-changing
  (`i32 -> u32`);
- integer -> float when the float represents every value exactly: `f32`
  holds integers to 2^24 (`u8`, `i16`, `u16`), `f64` to 2^53 (also `i32`,
  `u32`); `i32 -> f32` and `i64 -> f64` need `as` (they can round);
- an integer constant -> float when that constant is exact (`16777216` is
  an `f32`, `16777217` is not);
- `f32 -> f64`.

Everything else needs an explicit `as`, so every conversion that can lose
information is visible where it happens. (Before 2026-12-22 any integer
converted to a float implicitly; code doing `let f: f64 = n_i64;` now writes
`n_i64 as f64`.)

**Integer literals** take the type their context needs when the value
fits, and are rejected when it does not:

```vani
let b: u8 = wrapping_add(a_u8, 10);      // 10 is a u8 here
let y: i32 = wrapping_mul(x_i32, -2228); // so is -2228 (an i32)
let m: u64 = 1 << 63;                    // literal op literal: folded exactly
let n: i64 = 1 << 63;                    // error: does not fit in i64
let t: [u8; 3] = [1, 2, 300];            // error: 300 is not a u8
let r: u64 = if p > n { 0 } else { n - p }; // 0 takes the other branch's type (u64)
```

An operator on two literals is folded at full precision, then typed like a
single literal of that value (`i64` if it fits, else `u64`). Each element of
an array literal follows the same lossless rule as a `let`: a literal that
does not fit, or a variable whose type would narrow, is an error rather than
a silent truncation. (Before 2026-12-24, `[u8; 3] = [1, 2, 300]` stored 44.)


### Constants

`const NAME: T = expr;` at module level. `T` is an integer, float or
`bool` type. The initializer is evaluated at compile time and may use:

- literals and other consts, in any declaration order (a const may
  refer to one declared later, or in a later `use`d module; a cycle is
  an error);
- integer arithmetic `+ - * / %`, bitwise operators `& | ^` and shifts
  `<< >>`;
- `as` casts between integer types.

```vani
const TICK_HZ: i64 = 1000;
const SCHED_TICK_US: u32 = (1000000 / TICK_HZ) as u32;
const IRQ_TIMER3: u32 = (1 as u32) << (3 as u32);
```

**Range rules.**

- Every intermediate result must fit its type. An operation that would
  trap at run time is a compile error instead: overflow, division by
  zero, a shift amount of at least the type's width, or a left shift
  that pushes set bits out.
- A cast must not truncate.
- An operand of another integer type must be cast explicitly.

**Not constant:** function calls, `static`s (their address is fixed at
link time), strings, and anything else that needs the program to run.

The error names the reason at the failing sub-expression. For example:
`const 'SMALL': initializer must be a compile-time constant -- 300 does
not fit in u8 (a const cast never truncates)`.

---

## Ownership and references

vāṇī uses **affine ownership** — a value is consumed at most once.

```vani
let a: Vec<i64> = vec(1, 2, 3);
let b: Vec<i64> = a;          // a is moved; a is no longer accessible
```

**References** are second-class (cannot be stored past the call).

```vani
fn sum(xs: ref Vec<i64>) -> i64 { … }   // shared borrow
fn fill(xs: mut ref Vec<i64>) { … }     // mutable borrow

let xs: Vec<i64> = vec(1, 2, 3);
let s: i64 = sum(ref xs);
```

**Smart pointers**

| Type | Semantics |
|------|-----------|
| `Box<T>` | unique heap pointer; drops on scope exit |
| `Arc<T>` | shared heap pointer; ref-counted |
| `Mutex<T>` / `Guard<T>` | mutual exclusion; RAII unlock |
| `RwLock<T>` / `ReadGuard<T>` / `WriteGuard<T>` | reader-writer lock |

### Reference coercion and reference returns

`mut ref T` coerces to `ref T`. Giving up write access is
always safe; the reverse direction is rejected. A function may return a
reference with no reference parameter, but only to storage that outlives
every call, such as a `static` or a fixed address. Returning a ref to a local
or to a by-value parameter is rejected. With exactly one ref parameter, the
returned `ref` or `mut ref` is treated as borrowing from it at the call site.
With two or more ref parameters, a ref return is rejected as ambiguous.

### No aliasing in one call

A buffer passed as `mut ref` cannot appear again in the same call, whether
as another `mut ref`, a `ref`, a by-value argument or an overlapping
slice. This is a compile error (`argument list aliases 'b'`). Disjoint
constant sub-slices of one buffer may still go to one call, and
`copy_within` moves data inside one buffer.

The compiler uses this. A `ref`/`mut ref` Vec parameter, and any other
reference parameter that every caller fills from its own storage, is
marked non-aliasing (LLVM `noalias`), so its contents can stay in
registers across writes to other buffers. A reference built from an
address (`addr_ref`, `addr_bytes`, `addr_slice`), a static, or a
`#[no_mangle]` / address-taken function's parameters never get this, since
the checker cannot see where those point.

---

## Control flow

```vani
// if / else
if x > 0 { … } else { … }

// while
while cond { … }

// for over range -- half-open. `to` ascends [0, n);
// `downto` descends and excludes its lower bound the same way
// (English dialect only for now). `step k` sets the stride (sequential
// loops only, not `parallel for`).
for i from 0 to n { … }
for i from n downto 0 { … }
for i from 0 to n step 3 { … }      // 0, 3, 6, ...
// `step` is a keyword only right after the range's end (or, in SOV
// dialects, after the `to` postposition); anywhere else it is an
// ordinary name: `let step: i64 = 2; for i from 0 to n step step { … }`

// for over collection
for x in ref xs { … }

// named labels
outer: for i from 0 to n {
    inner: while true {
        break outer;
    }
}

// match
match opt {
    Opt.Some(v) then { … }
    Opt.None    then { … }
}
```

---

## Functions and closures

```vani
fn add(a: i64, b: i64) -> i64 { return a + b; }

// function pointer
let f: fn(i64, i64) -> i64 = add;

// closure (captures by ref or move)
let mul: fn(i64) -> i64 = fn(x: i64) -> i64 { return x * 2; };

// higher-order
let doubled: Vec<i64> = vec_map(ref xs, fn(x: i64) -> i64 { return x * 2; });
```

---

## Structs, enums, and generics

```vani
struct Point { x: f64, y: f64 }

enum Shape {
    Circle(f64),
    Rect(f64, f64),
}

struct Pair<T, U> { first: T, second: U }

interface Drawable {
    fn draw(self: ref Self) -> i64;
}

implement Drawable for Point {
    fn draw(self: ref Self) -> i64 { … }
}
```

---

## Collections

| Builtin | Signature | Notes |
|---------|-----------|-------|
| `vec(a, b, …)` | `-> Vec<T>` | literal |
| `vec_fill(n, val)` | `-> Vec<T>` | bulk init; `val` must be Copy (clone owned values in a loop); `n <= 0` gives an empty Vec |
| `vec_with_capacity(n)` | `-> Vec<T>` | pre-alloc |
| `push(mut ref xs, val)` | `-> ()` | append (bare builtin, not `vec_push`) |
| `len(xs)` | `-> u64` | length; also callable as `xs.len()` method-call sugar, same builtin either way |
| `vec_sum/min/max/mean` | `-> T` | `Vec<i64>` and `Vec<f64>` |
| `vec_fold/map/filter` | HOF | `Vec<i64>` and `Vec<f64>` |
| `vec_dot(ref a, ref b)` | `-> T` | `Vec<i64>→i64`, `Vec<f64>→f64` |
| `sort(mut ref xs)` | in-place | `Vec<i64>` and `Vec<f64>` |
| `sort_by(mut ref xs, cmp)` | in-place | `cmp` is `fn(T, T) -> i64` (three-way) or `fn(T, T) -> bool` (less-than) |
| `vec_kth_smallest(ref xs, k)` | `-> T` | returns -1 / qNaN on OOB |
| `HashMap<K, V>` | | `hashmap_new/insert/get/contains_key/remove`; `HashMap<Str, V>` means the `OwnedStr`-keyed map, and plain `Str` keys work in every call (copied on insert) |
| `HashSet<T>` | | `hashset_new/insert/contains/remove` |
| `BTreeMap<K, V>` | | sorted map; `btreemap_range_keys/values` |
| `BTreeSet<T>` | | sorted set; range queries |
| `BinaryHeap<T>` | | `binary_heap_new/push/pop/peek`; min-heap (pop/peek give the smallest). (`heap_push`/`heap_pop`/`heap_peek` are a separate, older API operating on a raw `Vec<i64>`, not this wrapper type — don't mix the two families.) |
| `Deque<T>` | | ring buffer; `deque_push_front/push_back/pop_front/pop_back` |
| `Graph` | | weighted directed; BFS/DFS/Dijkstra/A*/topo/Kruskal/Prim |
| `Bst<T>` | | AVL self-balancing BST; `bst_insert/remove/contains` |
| `SkipList<T>` | | probabilistic sorted list; `skiplist_insert/remove/max` |
| `UnionFind` | | path-compression + union-by-rank; `union_find_new/union/find` |
| `BloomFilter` | | probabilistic membership; `bloom_filter_insert/contains` |

### Slices

`ref [T]` / `mut ref [T]` is a view of a run of `T` with a run-time length
(integer, float or `bool` elements). A `ref`/`mut ref` to `[T; N]` or
`Vec<T>` converts to it implicitly; `mut ref [T]` needs a `mut ref` source.
`len(s)` is its length (`u64`); `s[i]` and `s[i] = v` are checked against it
(elided when proven); `for x in s { ... }` visits each element in order. `slice(r, lo, hi)` is elements `lo..hi` of an array,
Vec or slice reference, keeping its mutability, and traps unless
`lo <= hi <= len(r)`. A slice is a borrow of its source for aliasing and
escape purposes: two sub-slices of one buffer may be passed to the same call
(one of them mutable) only when their bounds are constants and the ranges do
not overlap, e.g. `f(slice(ref s, 0, 32), slice(mut ref s, 32, 64))`.
`addr_slice(a, n) -> mut ref [u8]` is `n` bytes at the address `a` (a
`static`, an MMIO window): the address is trusted, every access is checked
against `n`. `copy_within(buf, src_lo, dst_lo, n) -> i64` moves `n` elements
inside one `mut ref` array, Vec or slice (overlap-safe, like `memmove`) and
traps unless both ranges fit. See the tutorial "Slices: one function for every buffer
size" and docs/slices_design.md.

---

## Strings

```vani
let s: Str = "hello";
let n: u64  = len(s);
let t: OwnedStr = s + " world";
let i: Option<i64> = str_index_of(s, "ell");   // None if absent
```

A `Str` is NUL-terminated, so a `\0` inside a literal ends the string there
(`len("a\0bc")` is 1).

String literals support these backslash escapes:

| Escape | Meaning |
|--------|---------|
| `\"` | double quote |
| `\\` | backslash |
| `\n` / `\t` / `\r` | newline / tab / carriage return |
| `\0` | NUL byte |
| `\xHH` | a byte by its 2-digit hex value, `00`-`7f` only (ASCII range -- `Str` is UTF-8 text with no separate byte-string form, so higher values are a compile error). `\x1b` is the ANSI ESC byte, useful for terminal color codes: `"\x1b[31mred\x1b[0m"`. |

A string literal cannot span multiple lines.

---

## Error handling

```vani
fn parse(s: Str) -> Result<i64, Str> { … }

// match as a statement (block arms) or as an expression
match parse("x") {
    Result.Ok(v)  then { print v; }
    Result.Err(e) then { eprint e; }
}
let n: i64 = match parse("42") { Result.Ok(v) then v, Result.Err(e) then 0 };

// try propagates the empty case upward -- Option-shaped enums only
// for now (one payloaded + one payload-less variant):
fn first_plus_one(xs: ref Vec<i64>) -> Option<i64> {
    let v: i64 = try vec_first(xs);
    return Option.Some(v + 1);
}
```

`try` on a `Result<T, E>` (whose `Err` also carries a payload) is not
implemented yet; propagate an `Err` with a `match` as above. See the
tutorial "Result and try primer".

---

## Modules and visibility

```vani
module math {
    pub fn sqrt(x: f64) -> f64 { … }          // public API
    pub(kosh) fn helper() -> f64 { … }        // package-internal only
    fn internal() -> f64 { … }                // private to module
}

use math::sqrt;
let r: f64 = sqrt(2.0);
```

`kosh` (कोश) is Sanskrit for "repository" — `pub(kosh)` is Rust's
`pub(crate)` equivalent. **Enforced for external Kosh-package access**
(as of 2026-07-22): a `pub(kosh)` item called via `pkgname::item` from a
*different* project consuming it as a `[deps]` dependency is rejected —
verified directly. **Not yet enforced for same-project sibling modules**:
one module reaching into a different module's `pub(kosh)` item within the
*same* compile is currently *also* rejected (stricter than the intended
"visible within your whole project" design — real caller-identity
tracking to distinguish that case from a genuinely external consumer is
still open, see `docs/v1_limitations.md` L23). For now, prefer plain
`pub` for cross-module sharing within one project; reach for `pub(kosh)`
specifically to guard a Kosh package's own internal helpers from external
consumers.

### Kosh package dependencies use this same mechanism automatically

Every `[deps]` entry in `vani.toml` is compiled inside an implicit
`module <pkg_name> { ... }` — no `module` keyword needed in the
dependency's own source. Its functions (and any exported struct types)
are called as `pkgname::item`, exactly like an in-file module:

```vani
// vani.toml: [deps] matrix = { path = "./vendor/matrix" }
let y: Vec<f64> = matrix::mat_solve(ref a, ref b, n);
```

This is what makes two unrelated packages — or a package and a vāṇī
builtin — safe to share a function name: they live in different
namespaces and can never collide. See
[Kosh package namespacing design](kosh_namespacing_design.md) and
[the Kosh Packages tutorial](../tutorials/src/intermediate/16_packages.md)
for the full design and worked examples.

---

## Concurrency

```vani
// parallel for with reduction
let sum: i64 = 0;
parallel for i from 0 to n
reduce sum with +;
{
    sum = sum + xs[i];
}

// task (affine handle — forgetting to join is a compile error)
let t: Task<i64> = task expensive_work();
let result: i64 = join t;   // blocks until the task exits

// mutex
let m: Mutex<i64> = mutex_new(0);
{
  let g: Guard<i64> = mutex_lock(ref m);
  guard_set(mut ref g, guard_get(ref g) + 1);
}   // Guard drops here → unlock

// channel — bounded MPMC queue
let ch: Channel<i64, 16> = channel_new();
let _ = channel_send(ref ch, 42);   // blocks if full
let v: i64 = channel_recv(ref ch);  // blocks if empty
```

| Primitive | Use when |
|-----------|----------|
| `Atomic<T>` | Simple counter / flag with no-lock guarantee |
| `Mutex<T>` / `Guard<T>` | Guarded mutation of a value |
| `RwLock<T>` / `ReadGuard<T>` / `WriteGuard<T>` | Read-heavy shared state |
| `Channel<T, N>` | Producer-consumer queue; moves ownership across threads |
| `Condvar` | Wait until a non-trivial predicate is true |
| `Barrier` | All N threads reach a checkpoint before proceeding |

`print` is line-atomic: each `print` statement writes its whole line under
a recursive lock, so lines from concurrent tasks never interleave (a `print`
whose item calls a function that prints still works). `eprint` is not
locked.

When `main` returns while a detached task is still running, the process
ends there: printed output is flushed, no line is cut in half, and the task
stops wherever it was (it is not joined).

---

## Async / await

```vani
async fn fetch(url: Str) -> Result<OwnedStr, Str> { … }

async fn main_async() -> i64 {
    let body: OwnedStr = try await fetch("http://example.com");
    print body;
    return 0;
}
```

Compiles to a cooperative state machine. Backends: epoll (Linux),
kqueue (macOS), IOCP (Windows).

---

## SMT verification

```vani
fn divide(a: i64, b: i64) -> i64
  requires b != 0;
{
  return a / b;
}

fn count_to(n: i64) -> i64
requires n >= 0;
requires n < 1000;
ensures _return >= 0;
{
  let i: i64 = 0;
  while i < n
  invariant i >= 0;
  invariant i <= n;
  {
    i = i + 1;
  }
  prove i >= 0;
  return i;
}
```

`requires`/`ensures` clauses need a trailing `;` (they're statements,
not a header block); `_return` — not `result` — is the only valid
name for "the value being returned" inside an `ensures`/`prove`
clause; bounded loops use `for i from START to END { … }`, and
unbounded ones use `while COND invariant …; { … }` as shown above.

Backed by Z3. Three-stage pipeline: constant-fold → structural tautology →
full SMT solve. `--no-verify` skips SMT for fast iteration.

**Recursion and reentrancy**: every call — including a function calling
itself, mutual recursion, or a call back into a function currently being
checked — is verified against the callee's `requires`/`ensures`
*signature* only; the checker never re-descends into a callee's body (not
even its own). This means a self-recursive call is proven exactly like any
other call: the caller's `requires` is discharged against the callee's
declared precondition, and the callee's `ensures` is assumed as a fact for
the result. No separate recursion-handling code path or depth tracking
exists, and none is needed — the checker's own control flow never
recurses across the call graph, so mutual/self recursion cannot make it
loop. Practical effect: an `ensures` clause on a recursive function acts
as an induction hypothesis (the recursive call's `ensures` is assumed
while proving the current call's `ensures`), so recursive functions need
a tight enough `ensures` to make that induction step provable — see
[Sec.12 SMT deep-dive](../tutorials/src/intermediate/12_smt_deepdive.md#recursive-and-reentrant-calls)
for a worked example. `#[no_recursion]` (below) rejects recursion
outright instead of verifying it, via an unrelated call-graph cycle
check.

**Complexity**: fact generation is a single linear walk per function
over its own AST; nothing re-walks a callee's body, so cost doesn't
scale with recursion depth. Each proof obligation issues one Z3 query
capped at a 5s timeout, with queries cached by exact text to skip
repeats.

---

## Safety attributes

| Attribute | Effect |
|-----------|--------|
| `#[no_heap]` | Rejects any heap allocation transitively |
| `#[no_float]` | Rejects any floating-point operation |
| `#[no_nan]` | Rejects builtins with NaN-as-error-sentinel (`f64_nan`, `vec_kth_smallest<f64>`) |
| `#[no_recursion]` | Rejects recursive calls |
| `#[wcet(cycles=N)]` | Enforces worst-case execution time bound |
| `#[bounded_stack(bytes=N)]` | Enforces stack frame bound |
| `#[deterministic_timing]` | Rejects timing-variant operations |
| `#[interrupt(priority=N)]` | ISR declaration; priority-inversion checked |
| `#[asil_d]` | ISO 26262 ASIL-D (implies no_heap + no_float + no_nan + no_recursion + wcet + deterministic_timing) |
| `#[do178c_level_a]` | DO-178C DAL A (same implications as asil_d) |
| `#[iec_61508_sil3]` / `#[sil4]` | IEC 61508 SIL-3/4 (implies no_nan) |
| `#[misra_c_2012]` | MISRA C 2012 rule set |

See [tutorials/src/advanced/12_safety_standards.md](../tutorials/src/advanced/12_safety_standards.md)
for the full compliance matrix.

`#[wcet]` estimates come from a conservative static cycle model. Calls are
followed into their bodies, a callee with its own `#[wcet]` costs its
budget, and an `if` (statement or expression) or `match` costs its costliest
branch. Since 2026-12-01, calls inside `if`/`match`/block *expressions* are
counted; they used to be charged a flat 5 cycles. Since 2026-12-04,
`wrapping_add`/`wrapping_sub`/`wrapping_mul` cost the bare operation (2/2/4
cycles, no overflow guard), not the 10-cycle unknown-builtin default. A `while` loop is
unbounded to the model; use a `for` with constant bounds (`break` works).
An `#[inline]` callee is charged its body only, with no call overhead, because
every backend always inlines it: `alwaysinline` in LLVM (needs an inlining
pass, which `vanic build`'s `opt -O3` provides) and
`__attribute__((always_inline))` in C. To see every function's estimate, set
`VANIC_WCET_DUMP=1` while compiling; the list goes to stderr.

---

## SIMD and vectorization

```vani
fn dot(a: ref Vec<f32>, b: ref Vec<f32>, n: i64) -> f32 {
    let acc: vec256<f32> = simd256_splat(0.0 as f32);
    let i: i64 = 0;
    while i + 8 <= n {
        acc = simd256_add(acc, simd256_mul(simd256_load(a, i),
                                           simd256_load(b, i)));
        i = i + 8;
    }
    return simd256_reduce_add(acc);
}
```

| Type | Lanes (f32) | x86-64 | AArch64 | RISC-V |
|------|------------|--------|---------|--------|
| `vec128<T>` | 4 | `xmm` (SSE) | NEON `v` | RVV VLEN=128 |
| `vec256<T>` | 8 | `ymm` (AVX2) | 2× NEON | RVV VLEN=256 |

`#[vectorize]` hints LLVM to auto-vectorize a loop.

---

## File I/O

```vani
let fh: FileHandle = file_open("data.txt", "r", true);
if file_is_ok(ref fh) {
    let line: OwnedStr = file_read_line(mut ref fh);
    file_write(mut ref fh, "written\n");
    file_close(fh);           // affine — compile error to use after close
}
let input: OwnedStr = stdin_read_line();
```

---

## Bare-metal and cross-compilation

```bash
# Cross-compile for ARM Cortex-M (no libc)
vanic build firmware.vani --target=thumbv7em-none-eabihf --no-std -o firmware.elf

# Cross-compile for AArch64 + QEMU test
vanic build prog.vani --target=aarch64-unknown-linux-gnu -o prog_arm
qemu-aarch64-static prog_arm

# LLVM IR for your own opt/llc pipeline (kernels, custom linkers)
vanic emit kernel.vani --backend=llvm --target=armv6-none-eabi -o kernel.ll
```

With `--target`, the emitted IR carries a `target triple` line, so `opt` and
`llc` use the target's datalayout (pointer width, alignments) instead of the
host's. This matters for performance on 32-bit targets: vanic's overflow checks
on address arithmetic can only be proven dead once `opt` knows pointers are
32 bits. Without `--target`, the IR has no triple and stays host-portable.

Attributes: `#[no_mangle]`, `#[link_section = ".vectors"]`.
MMIO: `mmio_read_u32(addr)` / `mmio_write_u32(addr, val)` (also u8/u16).

`#[mmio(size=N)]` on a top-level or module-scoped `const` declares that const's own
literal value as an MMIO region's base address, `N` bytes wide. The whole-program
checker collects every tagged const and rejects any pairwise address-range overlap at
compile time — a hardware-description primitive (DHDL v0.1), not just documentation:

```vani
#[mmio(size=4)]
const UART_DR: i64 = 0x20201000;
#[mmio(size=4)]
const UART_FR: i64 = 0x20201018;

fn uart_putc(c: i64) -> i64 {
    while true {
        let fr: u32 = mmio_read_u32(UART_FR);
        if (fr & (0x20 as u32)) == (0 as u32) { break; }
    }
    let _ = mmio_write_u8(UART_DR, c as u8);
    return 0;
}
```

A second const whose declared `[base, base+size)` range overlaps `UART_DR`'s above is a
compile error, not a silent bug:

```
error: MMIO region 'BAD' (0x20201000..0x20201004) overlaps region 'UART_DR' (0x20201000..0x20201004)
```

---

### Module-level storage and buffer addresses (2026-12-01)

`static NAME: [u8; N];` declares N bytes of zero-initialised, 16-byte-aligned
module-level storage. `NAME` evaluates to the storage's address (`i64`), used
with the MMIO builtins; it cannot be assigned or shadowed.

`ref_addr(r)` gives the address a `ref T` / `mut ref T` points at (`i64`);
`addr_ref(a)` gives a `mut ref i64` to address `a`. Together they let a
program hand out typed buffers from static storage and do byte-level work on
a buffer it was passed -- no C or assembly shim needed. They add no capability
the address-based MMIO builtins don't already have.

```vani
static COUNTERS: [u8; 64];
static ARENA: [u8; 4096];

fn bump(i: i64) -> u32 {
    let a: i64 = COUNTERS + i * 4;
    let v: u32 = mmio_read_u32(a) + (1 as u32);
    let _ = mmio_write_u32(a, v);
    return v;
}
fn scratch() -> mut ref i64 { return addr_ref(ARENA); }
fn first_byte(buf: mut ref i64) -> u32 { return mmio_read_u8(ref_addr(buf)) as u32; }
```

A static may have initial bytes, and may be exported:

- `static FONT: [u8; 4096] = [0x00, 0x18, ...];` gives the storage
  initial contents. Every element is an integer literal from 0 to 255.
  There can be at most N of them, and the rest stay zero.
- `#[align(N)] static NAME: [u8; M];` asks for N-byte alignment instead
  of the default 16. N is a power of two up to 4096; a BCM2835 DMA control
  block, for example, needs 32. It can be combined with `#[no_mangle]`.
- `#[no_mangle] static NAME: [u8; N];` emits the storage as a global
  symbol named exactly `NAME` instead of a private one. Assembly can
  then address vani-owned memory. One example is a fault handler that
  must clear a flag before any stack exists.

Typed byte-array views and string addresses:

- `addr_bytes(a, N)` gives a `mut ref [u8; N]` at address `a`. `addr_view(a, N)`
  gives the read-only `ref [u8; N]`. `N` must be a positive integer literal,
  because it becomes part of the type. Since `mut ref T` coerces to `ref T`,
  `addr_bytes` also works wherever a `ref` is expected.
- `str_addr(s)` gives the address of a `Str`'s first byte (`i64`).
- `atomic_cas_u32(a, expected, desired)` is an atomic compare-and-swap on
  the 32-bit word at `a`. It returns the old value, and the store happened
  exactly when that value equals `expected`. It is sequentially
  consistent: LLVM `cmpxchg` (an LDREX/STREX loop on ARMv6K and later) or
  C `__sync_val_compare_and_swap`.
- `f as i64` gives a function value's code address, and
  `a as fn(u32) -> i64` turns an address back into a callable function
  value. Together they let a freestanding program keep callbacks in
  `static` storage, such as driver tables and registries. The cast trusts
  the address: calling an address that is not a function with that exact
  signature is undefined. Only `i64` converts; other integer casts on
  function values are rejected.
- `memory_barrier()` is a full hardware memory barrier. In LLVM it is
  `fence seq_cst` (DMB); in C it is `__sync_synchronize()`. Use it to order
  MMIO and DMA-buffer accesses, for example around a mailbox call.

```vani
fn sd_half(i: i64) -> mut ref [u8; 256] { return addr_bytes(ARENA + i * 256, 256); }
fn view(base: mut ref i64, off: i64) -> ref [u8; 64] { return addr_view(ref_addr(base) + off, 64); }
```

A freestanding program may also define C-runtime symbols itself (`#[no_mangle]
fn strlen`, `memcpy`, `dprintf`, ...): the LLVM prelude drops its own
declaration of any symbol the program defines.

---

## Tooling reference

```bash
vanic build   prog.vani -o prog          # AOT native binary (LLVM → llc → cc)
vanic run     prog.vani                  # compile + run via lli
vanic check   prog.vani                  # type-check + SMT verify only
vanic check   prog.vani --no-verify      # skip SMT
vanic check   prog.vani --json           # JSON diagnostics
vanic emit    prog.vani                  # LLVM IR (default)
vanic emit    prog.vani --backend=c      # C output
vanic fmt     prog.vani                  # canonical formatting
vanic ast     prog.vani                  # parsed AST dump
vanic ir      prog.vani                  # typed IR dump
vanic tokens  prog.vani                  # token stream
vanic lsp                                # Language Server (stdio)
vanic coverage prog.vani                 # MC/DC coverage map
vanic safety-attrs prog.vani             # list active safety attributes

# Package manager (Kosh)
vanic add foo@^1.0                       # fetch from Kosh registry → vendor/foo/
vanic remove foo                         # remove dep + vendor dir
vanic vendor                             # copy all deps into vendor/
vanic search query                       # search registry by name
vanic update                             # re-resolve deps to latest compatible
vanic audit-safety prog.vani             # #[bounded_stack]/#[wcet] coverage where eligible
vanic publish                            # gates: audit-safety + the package's tests on both backends;
                                         # then tarball + GitHub Release with a "Tested" section
vanic publish --dry-run                  # run every gate, upload nothing (prints the release notes)
vanic publish --skip-tests "reason"      # tests cannot run here (e.g. need a GPU); reason recorded
```

**Diagnostic environment variables** (output on stderr):

| Variable | Shows |
|---|---|
| `VANIC_WCET_DUMP=1` | every function's WCET estimate, and which extern made one unbounded |
| `VANIC_SSA_TRACE=1` | whether `run`/`build`/`emit` took the SSA or the tree backend path, and why |
| `VANIC_PROFILE_FNS=1` | time spent checking each function (find slow-to-verify code) |
| `VANIC_INTERVAL_AUDIT=1` | cross-checks the interval pre-pass against z3 on every obligation |
| `VANIC_KEEP_IR=<path>` | `vanic build` copies the LLVM IR it compiled to `<path>` |
| `VANIC_DENY_WARNINGS=1` | treats warnings as errors |

**Editor integration:** Build `intent-lsp` (`cargo build --release --bin intent-lsp`)
and point your editor at the binary. Speaks LSP over stdio; supports hover types,
go-to-definition, find-references, rename, completion, and semantic highlighting.

Full per-editor setup (VS Code, Neovim/nvim-lspconfig, Emacs/eglot):
see [tutorials/src/installation.md — Editor integration (LSP)](../tutorials/src/installation.md#editor-integration-lsp).

---

## FFI and linking

```vani
extern "C" fn printf(fmt: Str, val: i64) -> i32;

fn main() -> i64 {
    printf("value = %ld\n", 42);
    return 0;
}
```

```bash
vanic build prog.vani --link-with libfoo.a -lfoo -o prog
```

The C backend (`--backend=c`) produces a `.c` file suitable for integration
into any existing build system without LLVM on the host.

---

## Glossary

| Term | Meaning |
|------|---------|
| **affine** | Used at most once; compile-time checked |
| **kosh** | Sanskrit for "repository"; used in `pub(kosh)` (≈ Rust `pub(crate)`) |
| **scrutinee** | The expression being matched in a `match` |
| **second-class reference** | A `ref` that cannot escape its scope; no lifetime annotations needed |
| **SMT** | Satisfiability Modulo Theories; Z3 is the solver |
| **vtable** | Fat pointer dispatch table for `dyn Iface` |
| **affine drop** | Deterministic destructor call at scope exit (no GC) |
| **MMIO** | Memory-mapped I/O; `mmio_read/write_u8/u16/u32`; regions declared/overlap-checked via `#[mmio(size=N)]` |
| **qNaN** | Quiet NaN; returned by `vec_kth_smallest<f64>` on out-of-bounds |
| **kosh** (package) | A single buildable project; defined by `vani.toml` |

Full glossary (60+ terms): see the previous [README.md history](https://github.com/enthusiasticgeek/vani-compiler/blob/v0.4.1/README.md#glossary).
