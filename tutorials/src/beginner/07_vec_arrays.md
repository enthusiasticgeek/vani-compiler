# Beginner 7 -- Arrays and `Vec<T>` basics

> **Learning goal**: declare fixed-size arrays and heap-allocated
> `Vec<T>`s, iterate them with `while` + indexing, and pass them
> to functions by reference.

> **New to this?** Read [Beginner 7a -- Tuples and destructuring primer](07a_tuples_primer.md)
> and [Beginner 6b -- Heap and stack primer](06b_heap_vs_stack_primer.md) first.

An array is like a fixed-size egg carton: you declare it holds
exactly 4 eggs, and it always holds exactly 4 slots. A `Vec<T>`
is like a resizable shopping bag: you can push items in and it
grows as needed. Both hold items in order and let you access
any item by its position number (starting from 0). Arrays live
entirely on the stack; Vec keeps a small handle on the stack and
stores the actual items on the heap, which is how it grows.

## The program

Save this in `~/lesson7.vani`:

```vani
intent "Lesson 7 worked example -- arrays + Vec basics.";

fn sum_array(xs: ref [i64; 4]) -> i64 {
  let total: i64 = 0;
  for i from 0 to 4 {
    total = total + xs[i];
  }
  return total;
}

fn sum_vec(xs: ref Vec<i64>) -> i64 {
  let total: i64 = 0;
  let i: u64 = 0;
  while i < len(xs) {
    total = total + xs[i];
    i = i + 1;
  }
  return total;
}

fn count_positive(xs: ref Vec<i64>) -> i64 {
  let count: i64 = 0;
  let i: u64 = 0;
  while i < len(xs) {
    if xs[i] > 0 {
      count = count + 1;
    }
    i = i + 1;
  }
  return count;
}

fn main() -> i64 {
  let arr: [i64; 4] = [10, 20, 30, 40];
  print "sum_array =", sum_array(ref arr);

  let v: Vec<i64> = vec(1, 2, 3, 4, 5);
  print "sum_vec =", sum_vec(ref v);
  print "len(v) =", len(ref v);

  let mixed: Vec<i64> = vec(0 - 2, 5, 0 - 1, 7, 0);
  print "count_positive =", count_positive(ref mixed);
  return 0;
}
```

## Compile + run

```bash
vanic run ~/lesson7.vani
```

Expected output:

```
sum_array = 100
sum_vec = 15
len(v) = 5
count_positive = 2
```

## Why it works that way

- **Arrays have a fixed length in the type**. `[i64; 4]` is "an
  array of four `i64`s." The length is part of the type; passing
  an `[i64; 3]` where `[i64; 4]` is expected is a type error:

  <img class="manas" src="../images/mascot/manas_mascot_error.png" title="this code does not compile!"/>

  ```vani
  let arr: [i64; 3] = [10, 20, 30];
  print "sum_array =", sum_array(ref arr);   // sum_array expects ref [i64; 4]
  ```

  ```
  error: argument 1 to 'sum_array' must be assignable to ref [i64; 4], got ref [i64; 3]
  ```
- **`Vec<T>` is heap-allocated and grows**. It's the right
  default for variable-length collections. Construct one with
  `vec(...)` (varargs literal) or `vec()` (empty -- note this is
  a genuinely empty Vec; `vec(0)` is a *one-element* Vec `[0]`,
  not an empty one). Both emit the same `intent_vec_int64_t`
  runtime bundle in C.
- **Pass by reference with `ref`**. `xs: ref Vec<i64>` is a
  read-only borrow -- the function reads but doesn't free the
  Vec. If you passed by value, ownership would transfer and
  the caller couldn't use `xs` after the call (affine
  ownership -- Intermediate Sec.3). `ref` is what you want most of
  the time.
- **Index with `[i]`**. Both arrays and `Vec<T>` support `[i]`.
  The compiler proves at compile time that the index is in
  bounds when it can (SMT pass); otherwise a runtime bounds
  check fires. Out-of-bounds is a clean abort, never undefined
  behavior.
- **`len(arr)` is a compile-time constant**, `len(vec)` is a
  runtime value. Both have type `u64`. Mixing `u64` and `i64`
  needs an explicit cast -- that's the most common beginner
  speed-bump.
- **`xs.len()` is the same thing as `len(xs)`**, just written as
  a method call instead of a free function -- the compiler treats
  them identically. Both spellings show up in later chapters and
  examples; use whichever reads better at the call site.

  <img class="manas" src="../images/mascot/manas_mascot_caution.png" title="this code needs extra care"/>

  ```vani
  let v: Vec<i64> = vec(1, 2, 3);
  let n: u64 = len(ref v);
  let bad: u64 = n - 5;
  print "n =", n;
  print "bad =", bad;
  ```

  This compiles cleanly -- `n` is a runtime value, so the compiler
  can't constant-fold the subtraction and catch the underflow the
  way it would for a `let`-bound literal. `u64` has no negative
  values, so `n - 5` when `n` is `3` has no answer: the program
  stops at that line with

  ```
  integer overflow in uint64_t sub
  ```

  and exit code 3, before either `print` runs. Cast to `i64` first
  (`n as i64`) whenever a `len()`-derived value might go below the
  amount you're subtracting.
- **`vec(...)` of plain numbers takes the declared element type**, the
  same way a single literal does:

  ```vani
  intent "vec() literals take the declared element type";

  fn main() -> i64 {
    let bytes: Vec<u8> = vec(72, 105, 255);
    let deltas: Vec<i16> = vec(-5, 300);
    print len(bytes);     // 3
    print bytes[2];       // 255
    print deltas[0];      // -5
    return 0;
  }
  ```

  A number that does not fit (`vec(1, 256)` for `Vec<u8>`) is still an
  error. Before 2026-12-26 every `vec(...)` of literals was `Vec<i64>`
  and needed `as u8` on each element.
- **Iterating with `while`** is the most explicit form. The
  Intermediate track shows `for x in xs { ... }` once you're
  comfortable.

## Challenge

Write a `max_in_vec(xs: ref Vec<i64>) -> i64` that returns the
maximum element. Assume the Vec is non-empty (you'll add a
`requires` clause for this in Sec.9).

<details>
<summary>Solution</summary>

```vani
fn max_in_vec(xs: ref Vec<i64>) -> i64 {
  let best: i64 = xs[0];
  let i: u64 = 1;
  while i < len(xs) {
    if xs[i] > best {
      best = xs[i];
    }
    i = i + 1;
  }
  return best;
}
```

</details>

---

**Previous**: [Sec.7a -- Tuples and destructuring primer ->](07a_tuples_primer.md)
**Next**: [Sec.7b -- Type aliases primer ->](07b_type_aliases_primer.md)
