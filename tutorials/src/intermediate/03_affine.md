# Intermediate 3 -- Affine ownership: `ref` / `mut ref`

> **Learning goal**: borrow a struct by `ref` (read-only) or
> `mut ref` (exclusive read-write), and understand how vāṇī's
> affine ownership keeps borrows safe at compile time.

> **New to this?** Read [Beginner 6c -- Ownership and move](../beginner/06c_ownership_primer.md)
> first for the analogy, then [Intermediate 3b -- Affine deeper pass](03b_affine_deeper_primer.md)
> for the precise mechanics. This chapter is the code surface.

Imagine a hotel room. You have the key (ownership). You can lend
a friend a read-only pass (`ref` -- they can look, not move
furniture). Or you give a cleaner a full key (`mut ref` -- they can
rearrange), but only one cleaner can hold the key at a time so
they don't conflict. When done, the key returns to you. That's
the borrow model.

## Borrow checker: yes, but smaller than Rust's

If you're coming from Rust (or asking "why doesn't vāṇī have a
borrow checker like Rust?"), the premise is off: vāṇī has one.
`ref` / `mut ref` above IS the borrow checker -- it enforces the
same core rule Rust does, "many shared borrows XOR one exclusive
mutable borrow, never both," and it rejects use-after-move and
dangling references at compile time. It's built directly into
the affine type system rather than living in a separate named
pass, but the guarantee is the same class of guarantee.

What's smaller than Rust's version:

| | Rust | vāṇī v1 |
|---|---|---|
| Shared-XOR-mutable borrows | ✓ enforced | ✓ enforced |
| Use-after-move rejected | ✓ | ✓ |
| Partial moves (move one struct field) | ✓ | ✓ |
| Dangling-reference-return rejected | ✓ | ✓ |
| Lifetime syntax (`'a`) | explicit, user-written | **none -- always elided** |
| Fn returning `ref T` with 2+ ref params | ✓ (annotate which lifetime) | [x] rejected -- restructure to one ref param |
| Struct holding refs with independent lifetimes | ✓ | [x] rejected -- use one shared lifetime or restructure |
| Closures capturing a ref that outlives the closure | ✓ | [x] deferred to a later version |
| `Rc<T>` / `Weak<T>` for cyclic data (trees, doubly-linked lists) | ✓ | [x] no equivalent -- use index handles into a `Vec`/`Pool` instead |

**What you'd lose with no borrow checker at all** (i.e. plain
C-style pointers): silent use-after-free, double-free, data
races from aliased mutable pointers, and dangling references
returned from functions -- all of them runtime bugs that show up
far from their cause, sometimes only under load or with specific
inputs. vāṇī's borrow checker turns every one of those into a
compile error at the call site.

**What the smaller (elided-only) design costs you**, versus
Rust's explicit lifetimes: a few advanced shapes don't compile
as-written and need a mechanical workaround --

- A function taking two `ref` parameters can't return a `ref`
  derived from just one of them (Rust: annotate `<'a>`; vāṇī:
  split into narrower functions, or make the unused param a
  value instead of a ref). See [Intermediate 3e -- lifetimes
  primer](03e_lifetimes_primer.md).
- Cyclic data (a tree node with a parent pointer, a
  doubly-linked list, an observer pattern) can't use owning
  pointers in either direction -- there's no `Rc`/`Weak`. The
  fix is to store the structure as indices into a flat `Vec`
  instead of a graph of pointers. See [Intermediate 3d --
  cyclic references primer](03d_cyclic_references_primer.md)
  for the full rewrite, plus the rare cases (third-party plugin
  callbacks, DOM-like shared graphs) where an `unsafe(reason =
  "...")` escape hatch is the honest answer instead.

The design bet, stated in [Intermediate 3e](03e_lifetimes_primer.md#why-this-design):
elide the easy 90% for free, reject the remaining 10% with a
loud diagnostic and a mechanical workaround, rather than exposing
`'a` syntax to every user for the sake of the 10%.

## The program

```vani
intent "Intermediate 3 worked example -- affine ownership and borrows.";

struct Pair { a: i64, b: i64 }

// `ref` = read-only borrow. The caller keeps ownership; this
// function can read fields but not free the struct.
fn sum_pair(p: ref Pair) -> i64 {
  return p.a + p.b;
}

// `mut ref` = exclusive read-write borrow. The function can
// write fields through it; the caller can't access `p` while
// the borrow is live.
fn double_pair(p: mut ref Pair) -> i64 {
  p.a = p.a * 2;
  p.b = p.b * 2;
  return p.a + p.b;
}

fn main() -> i64 {
  let pair: Pair = Pair { a: 3, b: 4 };
  let s1: i64 = sum_pair(ref pair);
  print "sum =", s1;

  let p2: Pair = Pair { a: 5, b: 7 };
  let doubled_sum: i64 = double_pair(mut ref p2);
  print "doubled_sum =", doubled_sum;
  print "p2.a =", p2.a;
  print "p2.b =", p2.b;
  return 0;
}
```

## Compile + run

```bash
vanic run ~/int3.vani
```

Output:

```
sum = 7
doubled_sum = 24
p2.a = 10
p2.b = 14
```

## Why it works that way

- **`ref Type`** in a parameter says "I borrow this read-only."
  The call site uses `ref name` to opt into the borrow:
  `sum_pair(ref pair)`.
- **`mut ref Type`** is the read-write borrow. Call site form:
  `double_pair(mut ref p2)`.
- **Affine ownership** means each binding has exactly one
  owner. Passing by value (no `ref`) transfers ownership; the
  caller can't use the variable afterward. Passing by `ref` /
  `mut ref` is a non-owning borrow that keeps the caller's
  binding intact.
- **There is no `let mut` in v1** ([L5 in v1_limitations.md](https://github.com/enthusiasticgeek/vani-compiler/blob/main/docs/v1_limitations.md)).
  A regular `let` binding is sufficient for an inner `mut ref`
  borrow to work, as shown above. This is one of the
  intentional surface-syntax simplifications relative to Rust.
- **No two `mut ref` borrows can coexist**. The exclusivity is
  enforced at compile time via the affine type system.

## When to use which

| Use case | Borrow form |
|---|---|
| Read fields | `ref T` |
| Write fields, then return | `mut ref T` |
| Move ownership out | pass by value (no `ref`) |
| Pass a `Vec<T>` to a function for reading | `ref Vec<T>` |

## Handing a `mut ref` to a function that only reads

A `mut ref T` can be passed wherever a `ref T` is expected. Giving up
write access is always safe, so the compiler converts it for you:

```vani
intent "Intermediate 3 -- a mut ref can be passed where a ref is expected.";

struct Pair { a: i64, b: i64 }

fn sum_pair(p: ref Pair) -> i64 {
  return p.a + p.b;
}

// Takes write access, doubles both fields, then hands the same borrow on
// to a function that only needs to read: `mut ref Pair` -> `ref Pair`.
fn double_and_sum(p: mut ref Pair) -> i64 {
  p.a = p.a * 2;
  p.b = p.b * 2;
  return sum_pair(p);
}

fn main() -> i64 {
  let pair: Pair = Pair { a: 3, b: 4 };
  print "doubled sum =", double_and_sum(mut ref pair);
  print "pair.a =", pair.a;
  return 0;
}
```

```
doubled sum = 14
pair.a = 6
```

The other direction is rejected, because a read-only borrow must never
turn into a writable one:

```vani
fn bump(p: mut ref Pair) -> i64 { p.a = p.a + 1; return p.a; }
fn read_then_bump(p: ref Pair) -> i64 { return bump(p); }
// error: argument 1 to 'bump' must be assignable to mut ref Pair, got ref Pair
```

**Returning a reference.** A function may return a `ref` or `mut ref`
when the compiler can tell what it borrows from:

- **One reference parameter:** the result borrows from it, so the
  caller can't use that argument again while the result is alive.
- **Two or more reference parameters:** rejected as ambiguous.
- **A reference to a local or a by-value parameter:** rejected, because
  it would outlive what it points at.
- **No reference parameter at all:** allowed only for storage that
  outlives every call, such as a `static` buffer (see
  [Advanced 4](../advanced/04_embedded.md#module-level-storage-raw-buffers-and-callback-tables)).

## A third option: copying instead of moving or borrowing

Move and borrow (`ref`/`mut ref`) cover most cases, but sometimes
you genuinely want a second, independent copy of a non-Copy value --
not a borrow (which can't outlive the original) and not a move
(which empties the original). `clone`/`clone_at` are the explicit,
visible-cost way to do that:

```vani
intent "clone and clone_at";

struct Point { x: i64, y: i64 }

fn main() -> i64 {
  // clone(xs): deep-copy a WHOLE Vec. Note the call syntax --
  // no `ref` -- but unlike every other by-value builtin argument,
  // `clone` is special-cased to NOT move-consume `xs`: it stays
  // usable afterward.
  let xs: Vec<i64> = vec(1, 2, 3);
  let ys: Vec<i64> = clone(xs);
  let _ = push(mut ref ys, 4);   // mutating the clone...
  print "xs untouched:", xs[0], xs[1], xs[2];     // 1 2 3
  print "ys has the push:", ys[0], ys[3];          // 1 4

  // clone_at(ref xs, i): deep-copy just ONE element, by index.
  // This is the answer to "how do I read xs[i] when the element
  // type is non-Copy" -- plain indexing (`xs[i]`) is rejected for
  // those (see the sibling primer on Vec<T>/HashMap for why:
  // it would alias the owner's slot and double-free on drop).
  let names: Vec<OwnedStr> = vec("alice" + "", "bob" + "");
  let first: OwnedStr = clone_at(ref names, 0);
  print "clone_at OwnedStr:", first;               // alice

  let pts: Vec<Point> = vec(Point { x: 1, y: 2 }, Point { x: 3, y: 4 });
  let p0: Point = clone_at(ref pts, 0);
  print "clone_at struct field:", p0.x;             // 1

  return 0;
}
```

| Builtin | Signature | Description |
|---|---|---|
| `clone(xs)` | `Vec<T> -> Vec<T>` | deep-copy an entire `Vec`; does NOT consume `xs` (a deliberate exception to normal by-value move semantics) |
| `clone_at(ref xs, i)` | `ref Vec<T> \| ref [T; N], i64 -> T` | deep-copy just element `i`, by value, out of a `Vec` or fixed-size array |

`clone_at` supports `Copy` element types (redundant there, but
legal), `Vec<T>`, `OwnedStr`, structs, enums, and tuples. It does
**not** yet support other owning, non-Copy element types nested
inside a `Vec`/array -- `Box<T>`, `Mutex<T>`, `HashMap<K,V>`, and
similar -- the checker rejects those with a clear diagnostic rather
than let either backend's codegen see an element type it can't
safely deep-clone (a naive bitwise copy of, say, `Box<T>` would
alias the same heap allocation and double-free it).

## What the compiler catches

### Passing by value where `ref` is expected

If you forget the `ref` keyword at the call site, the compiler
rejects the call because you're trying to move a value into a
parameter slot that expects only a borrow:

<img class="manas" src="../images/mascot/manas_mascot_error.png" title="this code does not compile!"/>

```vani
fn sum_pair(p: ref Pair) -> i64 { return p.a + p.b; }

fn main() -> i64 {
  let pair: Pair = Pair { a: 3, b: 4 };
  let _ = sum_pair(pair);   // wrong: passes by value, not by ref
  return 0;
}
```

```
error: argument 1 to 'sum_pair' must be assignable to ref Pair, got Pair
  let _ = sum_pair(pair);
                   ^^^^
  help: The value has type `Pair`, but the slot expects `ref Pair`.
```

**Fix**: write `sum_pair(ref pair)`.

<img class="manas" src="../images/mascot/manas_mascot_success.png" title="this is the correct, working version"/>

```vani
fn sum_pair(p: ref Pair) -> i64 { return p.a + p.b; }

fn main() -> i64 {
  let pair: Pair = Pair { a: 3, b: 4 };
  let _ = sum_pair(ref pair);
  return 0;
}
```

### Using a heap-owning value after it was moved

Structs that contain heap-owning fields (like `OwnedStr`,
`Vec<T>`, or another struct with such fields) are **affine**:
ownership transfers on each pass-by-value. Using the binding
after the move is a compile error:

<img class="manas" src="../images/mascot/manas_mascot_error.png" title="this code does not compile!"/>

```vani
struct Named { name: OwnedStr, val: i64 }

fn consume(n: Named) -> i64 { return n.val; }

fn main() -> i64 {
  let x: Named = Named { name: "alice" + "", val: 42 };
  let _ = consume(x);   // ownership of x transfers to consume()
  let _ = consume(x);   // error: x was already moved
  return 0;
}
```

```
error: value 'x' was moved; cannot use after move
  let _ = consume(x);   // error: x was already moved
                  ^
note: 'x' was moved here
  let _ = consume(x);   // ownership of x transfers to consume()
                  ^
  help: borrow with `ref x` for read-only access, or call `clone(x)` if the type supports it
```

**Fix**: use `consume(ref x)` if `consume` can accept a borrow,
or restructure so the second use happens before the move.

<img class="manas" src="../images/mascot/manas_mascot_success.png" title="this is the correct, working version"/>

```vani
struct Named { name: OwnedStr, val: i64 }

fn consume(n: ref Named) -> i64 { return n.val; }

fn main() -> i64 {
  let x: Named = Named { name: "alice" + "", val: 42 };
  let _ = consume(ref x);   // borrow, doesn't move
  let _ = consume(ref x);   // fine: x is still owned by main
  return 0;
}
```

> **Note**: structs whose fields are all scalar (`i64`, `bool`,
> `Str`, etc.) are automatically **Copy** — they can be passed
> by value multiple times without a move error. The affine rule
> only applies to heap-owning types.

### Moving a struct field on only one branch of an `if`/`else`

A field moved out on just one arm — while the other arm only reads
it — is fine. The compiler tracks the field's move state through
both arms and reconciles them: after the `if`/`else`, the field is
correctly considered moved either way, and using it again is a
compile error, not a runtime hazard:

<img class="manas" src="../images/mascot/manas_mascot_success.png" title="this is the correct, working version"/>

```vani
struct Pair { a: Vec<i64>, b: Vec<i64> }
fn consume(v: Vec<i64>) -> i64 { return len(ref v) as i64; }

fn main() -> i64 {
  let p: Pair = Pair { a: vec(1, 2, 3), b: vec(4, 5, 6) };
  if some_condition() {
    let n: i64 = consume(p.a);   // moves p.a on this arm only
    print n;
  } else {
    print len(ref p.b) as i64;   // p.a untouched here
  }
  print len(ref p.b) as i64;     // fine: b was never moved
  return 0;
}
```

Using `p.a` again after the merge — on either arm's outcome — is
correctly rejected, the same "was moved" diagnostic as the plain
whole-value case above.

**The one place this pattern isn't allowed**: inside a loop body.
Moving a field on only one path through a `while`/`for` body would
mean the field's ownership state differs from one iteration to the
next, which the loop-balance check already rejects for whole-value
moves — and now rejects for field moves the same way:

<img class="manas" src="../images/mascot/manas_mascot_error.png" title="this code does not compile!"/>

```vani
struct Pair { a: Vec<i64>, b: Vec<i64> }
fn consume(v: Vec<i64>) -> i64 { return len(ref v) as i64; }

fn main() -> i64 {
  let p: Pair = Pair { a: vec(1, 2, 3), b: vec(4, 5, 6) };
  let i: i64 = 0;
  while i < 3 {
    if i == 1 {
      let n: i64 = consume(p.a);   // moves p.a on some iterations only
      print n;
    } else {
      print len(ref p.b) as i64;
    }
    i = i + 1;
  }
  return 0;
}
```

```
error: loop body changes the move state: 'p.a' is in a different move state
than at loop start; consume or rebind it consistently before this point
```

**Fix**: move the field consistently on every path through the loop
body, or move it out before the loop entirely.

---

## Challenge

Write a `swap_pair(p: mut ref Pair)` that swaps `p.a` and `p.b`.
Call it on a `Pair { a: 1, b: 2 }` and verify the fields are
swapped after the call.

<details>
<summary>Solution</summary>

```vani
fn swap_pair(p: mut ref Pair) -> i64 {
  let tmp: i64 = p.a;
  p.a = p.b;
  p.b = tmp;
  return 0;
}

fn main() -> i64 {
  let p: Pair = Pair { a: 1, b: 2 };
  let _ = swap_pair(mut ref p);
  print "a =", p.a, "b =", p.b;  // a = 2 b = 1
  return 0;
}
```

</details>

---

**Previous**: [Sec.3e -- Lifetimes and reference returns primer ->](03e_lifetimes_primer.md)
**Next**: [Sec.4a -- What's a `dyn Iface`? primer ->](04a_dyn_iface_primer.md)
