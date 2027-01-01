# Beginner 4 -- `if` / `else`

> **Learning goal**: branch on a `bool` condition, chain
> `else if` arms, combine conditions with `&&` and `||`.

`if` / `else` is the program making a decision. It's the same
as everyday reasoning: "IF it's raining, take an umbrella;
ELSE IF it's cold, take a coat; ELSE just go." The computer
evaluates the condition (is it raining?), picks the matching
branch, and runs only that one. All other branches are skipped
entirely -- the program doesn't wonder what would have happened
if it had rained.

## The program

Save this in `~/lesson4.vani`:

```vani
intent "Lesson 4 worked example -- if / else / nested branches.";

fn sign(n: i64) -> i64 {
  if n > 0 {
    return 1;
  } else if n < 0 {
    return -1;
  } else {
    return 0;
  }
}

fn grade(score: i64) -> Str {
  if score >= 90 {
    return "A";
  } else if score >= 80 {
    return "B";
  } else if score >= 70 {
    return "C";
  } else {
    return "F";
  }
}

fn main() -> i64 {
  print "sign(7) =", sign(7);
  print "sign(0) =", sign(0);
  print "sign(-3) =", sign(-3);

  print "grade(95) =", grade(95);
  print "grade(82) =", grade(82);
  print "grade(60) =", grade(60);

  let x: i64 = 5;
  if x > 0 && x < 10 {
    print "x is a single-digit positive";
  } else {
    print "x is out of single-digit range";
  }
  return 0;
}
```

## Compile + run

```bash
vanic run ~/lesson4.vani
```

Expected output:

```
sign(7) = 1
sign(0) = 0
sign(-3) = -1
grade(95) = A
grade(82) = B
grade(60) = F
x is a single-digit positive
```

## Why it works that way

- **The condition is a `bool`**, not "anything truthy". `if 5 {...}`
  is a type error. vāṇī has no "0 is false, anything else is
  true" coercion -- write the comparison you mean (`if x != 0`).
- **`else if` chains as deeply as you need**. Each arm must
  produce the same type if the `if` is used as an expression
  (you'll see expression-form `if` in Intermediate Sec.1); as
  statements they're independent.
- **Unary minus works on any expression, literals included**.
  `-1`, `-x`, and `0 - 1` all parse and all give the same result
  -- pick whichever reads better at the call site.
- **`&&` short-circuits**, so does `||`. If the left side of `&&`
  is `false`, the right side never executes -- useful when the
  right side would otherwise divide by zero or call into a
  function that depends on the left being true.

## Literal branches take the declared type

A bare number like `250` fits any integer type it is assigned to. The
same goes for an `if` expression whose branches are all plain numbers
(nested `if`s too), as long as every one of them fits:

```vani
intent "an if-expression of literals takes the declared type";

fn level(loud: bool) -> u8 {
  let v: u8 = if loud { 250 } else { 40 };
  return v;
}

fn main() -> i64 {
  print level(true);    // 250
  print level(false);   // 40
  return 0;
}
```

Output (both backends): `250` then `40`. A branch like `256` or `-1`
does not fit `u8`, so `let v: u8 = if loud { 256 } else { 40 };` is
still an error (`let initializer must be assignable to u8, got i64`).

## A v1 caveat

The single-arm form is two-arm by default:

```vani
if x > 0 {
  print "positive";
}
// no else -- this works, but...
```

When you use `if` as an *expression* (binding its result to a
`let`), you **must** have an `else` arm -- otherwise the expression
has no value when the condition is false. The statement form
above is allowed without `else`; the expression form below is
not:

<img class="manas" src="../images/mascot/manas_mascot_error.png" title="this code does not compile!"/>

```vani
// expression form -- missing else does NOT compile:
let label: Str = if x > 0 { "positive" };
```

```
error: expected 'else' (if-expression)
```

<img class="manas" src="../images/mascot/manas_mascot_success.png" title="this is the correct, working version"/>

```vani
// statement form -- no else required:
if x > 0 { print "positive"; }

// expression form -- else required:
let label: Str = if x > 0 { "positive" } else { "non-positive" };
```

A branch of an `if` expression can also run statements before it
produces its value; the value is the last expression in the branch,
written without a `;`:

```vani
fn main() -> i64 {
  let n: i64 = 5;
  let total: i64 = if n > 3 {
    let t: i64 = 0;
    for i from 0 to n { t = t + i; }
    t
  } else {
    0
  };
  print total;   // 10
  return 0;
}
```

This works wherever a value is expected: in a `let`, a `return`, an
assignment, or a function argument.

## Challenge

Write a `min3(a: i64, b: i64, c: i64) -> i64` function using only
`if` / `else` (no `match` yet) that returns the smallest of the
three arguments. Print `min3(7, 3, 5)` from `main`.

<details>
<summary>Solution</summary>

```vani
fn min3(a: i64, b: i64, c: i64) -> i64 {
  if a <= b && a <= c {
    return a;
  } else if b <= c {
    return b;
  } else {
    return c;
  }
}
```

</details>

---

**Previous**: [Sec.3 -- Functions and the four return aliases ->](03_functions.md)
**Next**: [Sec.5 -- `while` and `for` loops ->](05_loops.md)
