# Slices: one function for every buffer size

A **slice** is a view of a run of elements: a pointer plus a length known at
run time. `ref [T]` is a read-only slice, `mut ref [T]` a writable one. A
function that takes a slice works on a `[T; N]` of any `N`, on a `Vec<T>`,
or on any part of either, and every access is checked against the slice's
real length.

Before slices, a routine over "some bytes" had to be written once per array
size, or take a larger array plus an offset and a length that it had to
check by hand.

## Taking a slice

```vani
fn checksum(data: ref [u8]) -> i64 {
  let s: i64 = 0;
  let i: u64 = 0;
  while i < len(data) {
    s = s + data[i] as i64;
    i = i + 1;
  }
  return s;
}
```

`len(data)` is the slice's length (a `u64`), and `data[i]` is bounds-checked
against it. When the compiler can prove an index is in range, the check is
removed.

A `for` loop visits every element of a slice in order, so the same function
can be written without the index:

```vani
fn checksum2(data: ref [u8]) -> i64 {
  let s: i64 = 0;
  for b in data { s = s + b as i64; }
  return s;
}
```

`break` and `continue` work as in any loop.

## Passing arrays, Vecs and parts of them

A `ref` to an array or a Vec converts to a slice automatically: the slice
covers the whole thing. `slice(r, lo, hi)` is the part from `lo` up to (not
including) `hi`:

```vani
let small: [u8; 4] = [1, 2, 3, 4];
let big: [u8; 64] = [1; 64];
let v: Vec<u8> = vec(10 as u8, 20 as u8, 30 as u8);

print "small:", checksum(ref small);
print "big:", checksum(ref big);
print "vec:", checksum(ref v);
print "middle of small:", checksum(slice(ref small, 1, 3));

let header: ref [u8] = slice(ref big, 0, 8);
print "header length:", len(header) as i64;
```

`slice` traps at run time unless `lo <= hi <= len(r)`.

## Writing through a slice

```vani
fn fill(dst: mut ref [u8], v: u8) -> i64 {
  let i: u64 = 0;
  while i < len(dst) {
    dst[i] = v;
    i = i + 1;
  }
  return 0;
}

let buf: [u8; 8] = [0; 8];
let _ = fill(slice(mut ref buf, 2, 6), 255);
```

A `mut ref [T]` can only come from a `mut ref`; a `ref` gives a read-only
slice, and writing through it is a compile error.

## Running it

The full program is `examples/language/english/slices.vani`:

```console
$ vanic run examples/language/english/slices.vani
small: 10
big: 64
vec: 60
middle of small: 5
header length: 8
buf[1], buf[2], buf[5], buf[6]: 0 255 255 0
```

`--backend=c` prints the same.

## Moving data inside one buffer

`copy_within(buf, src_lo, dst_lo, n)` copies `n` elements starting at
`src_lo` to `dst_lo` in the same buffer, like C's `memmove`: the ranges may
overlap. `buf` is a `mut ref` to an array, Vec or slice. It traps unless both
ranges fit inside `buf`, and returns 0. This is how to shift a buffer in
place, since passing the buffer twice to a copy routine is rejected.

```vani
// Drop the first `n` bytes of a receive buffer, keeping the rest at the front.
fn consume(buf: mut ref [u8], used: u64, n: u64) -> u64 {
  let _ = copy_within(buf, n, 0, used - n);
  return used - n;
}
```

`examples/language/english/copy_within.vani` runs it on `[10, 11, 12, 13,
14, 15]` with `n = 2`:

```
$ vanic run examples/language/english/copy_within.vani
4
12
13
14
15
```

## Rules

- A slice never owns its elements; it is always behind `ref` or `mut ref`.
- Element types: integers, floats and `bool`.
- Converting `[T; N]` or `Vec<T>` to `[T]` needs the same `T`: a `[i32; 4]`
  is not a `ref [i64]`.
- A mutable slice is a mutable borrow of its source. Passing two mutable
  slices of one buffer to the same call is rejected, as is a `mut ref`
  argument next to another use of the same buffer.
- Two sub-slices of the same buffer can go to one call, one of them
  mutable, when their bounds are constants that do not overlap:
  `copy(slice(mut ref buf, 0, 16), slice(ref buf, 16, 32))`.
- Inside a function taking `b: mut ref [T; N]` (or a slice), `slice(ref b, lo, hi)`
  is a read-only part of `b`.
- `addr_slice(a, n)` is `n` bytes at a fixed address (a `static`, a device
  window) as a `mut ref [u8]`: the address is trusted, every access is
  checked against `n`.
- Each slice is two words (pointer and length): the stack-depth analysis
  counts 16 bytes per slice parameter.
- A slice held in a `let` keeps its source borrowed until the end of the
  enclosing block (see below).

## Copying a string into a byte buffer

`str_copy_to(dst, off, s)` writes the bytes of a `Str` into a `u8` array,
`Vec<u8>` or slice starting at `off`, and returns the byte count. It does
not write a terminator. It measures `s` once and checks the whole range
once, so it is the way to fill a buffer from a string. A loop over
`str_byte_at(s, i)` re-measures `s` on every call.

```vani
intent "copy a Str into a byte buffer in one call";

fn main() -> i64 {
  let buf: [u8; 16] = [0; 16];
  let n: u64 = str_copy_to(mut ref buf, 2, "hello");
  print n;              // 5
  print buf[2];         // 104 ('h')
  print buf[6];         // 111 ('o')
  print buf[7];         // 0 -- no terminator is written
  let m: u64 = str_copy_to(mut ref buf, 12, "world");   // 12 + 5 > 16: traps
  print m;
  return 0;
}
```

Output (both backends): `5`, `104`, `111`, `0`, then
`index out of bounds: 5, len 5` and exit code 3 (5 bytes do not fit in
the 4 left after offset 12). For a buffer at a fixed address, pass
`addr_slice(addr, size)` as `dst`. `str_copy_to` (like `copy_within`)
calls `memmove`, so a freestanding program must define it (see
[Attributes reference](../advanced/04c_attributes_reference.md)).

## A slice keeps its source borrowed

A slice points into its source's storage. Growing a `Vec` can move that
storage, so while a slice binding is live the source cannot be pushed to,
reassigned or written by index:

```vani
intent "a slice keeps its Vec borrowed";

fn main() -> i64 {
  let v: Vec<i64> = vec(1, 2, 3);
  let head: ref [i64] = slice(ref v, 0, 2);
  push(mut ref v, 4);     // rejected: `head` still points into v
  print head[0];
  return 0;
}
```

```
error: cannot mutably borrow 'v' -- it is already borrowed as shared by 'head'
  push(mut ref v, 4);     // rejected: `head` still points into v
               ^
```

The fix is to finish with the slice first. A slice that lives inside a
helper function ends when the call returns:

```vani
intent "finish with the slice, then grow the Vec";

fn first_byte(v: ref Vec<i64>) -> i64 {
  let head: ref [i64] = slice(v, 0, 2);
  return head[0];
}

fn main() -> i64 {
  let v: Vec<i64> = vec(1, 2, 3);
  print first_byte(ref v);   // 1 -- the slice ends with the call
  push(mut ref v, 4);        // fine now
  print len(v);              // 4
  return 0;
}
```

Output (both backends): `1` then `4`.

The same rule applies to a `for x in ref v` loop: the loop borrows `v` for
its whole body, so `push(mut ref v, ..)`, `v = ..` or `v[i] = ..` inside it
is rejected with "already borrowed as shared by the enclosing
`for .. in ref` loop". Collect into a second Vec and append after the
loop instead.

> Before 2026-12-26 a slice did not count as a borrow, and these programs
> compiled. The slice was then left pointing at freed memory after the
> Vec grew.

## Errors you may see

- `index out of bounds: 2, len 2`: an index equal to or past the slice's
  length, at run time.
- `cannot index-assign through reference to ...` / `must be assignable to
  mut ref [u8]`: writing through, or asking for, a writable slice of
  something borrowed read-only.
- `argument list aliases 'b'`: the same buffer passed twice where one use
  is mutable.
