# Benchmark Results — vāṇī vs Rust vs C vs C++

*Generated: 2027-01-01 10:31 — 5 timing run(s) per benchmark, median reported.*
*C/C++ flags: `-O3 -march=native`. Rust flags: `-C opt-level=3 -C target-cpu=native`.*
*vāṇī uses LLVM backend with `opt -O3 --mcpu=native` + `llc -O3 -mcpu=native`.*

## System
```
CPU      : Intel(R) Xeon(R) CPU E3-1220 v3 @ 3.10GHz (4 logical CPUs)
Memory   : 11.6 GiB
Governor : performance
OS       : Debian GNU/Linux 13 (trixie), Linux 6.12.118+deb13-rt-amd64 x86_64
CC ver   : gcc (Debian 14.2.0-19) 14.2.0
CXX ver  : g++ (Debian 14.2.0-19) 14.2.0
rustc ver: rustc 1.97.1 (8bab26f4f 2026-07-14)
LLVM ver : Debian LLVM version 19.1.7
Python   : 3.13.5
vanic    : /home/virgo/source/vani-compiler/target/release/vanic
CC       : /usr/bin/gcc
CXX      : /usr/bin/g++
rustc    : /home/virgo/.cargo/bin/rustc
```

## Summary

| Benchmark | vani         | c            | cpp          | rs           | rs_ikj       | cpp_idx      | cpp_weak     | omp_c        | omp_cpp      | rs_par       | c_sse        |
|--------------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|
| Fibonacci(42) — re |   1.311  s   |   662.9 ms   |   659.5 ms   |   972.6 ms   | —            | —            | —            | —            | —            | —            | —            |
| Sieve of Eratosthe |     8.6 ms   |     6.6 ms   |    11.3 ms   |     6.9 ms   | —            | —            | —            | —            | —            | —            | —            |
| Matrix multiplicat |    14.0 ms   |    16.5 ms   |    17.2 ms   |    31.6 ms   |    10.0 ms   | —            | —            | —            | —            | —            | —            |
| Sort 1 000 000 int |    28.8 ms   |   139.9 ms   |    81.7 ms   |    31.9 ms   | —            | —            | —            | —            | —            | —            | —            |
| Graph BFS — index  |     7.1 ms   |     6.0 ms   | —            |     9.2 ms   | —            |    17.9 ms   |    24.0 ms   | —            | —            | —            | —            |
| Parallel sum — 50  |   217.6 ms   |   248.3 ms   |   292.8 ms   |   214.9 ms   | —            | —            | —            | —            | —            | —            | —            |
| HashMap — 500 000  |    37.2 ms   |    47.9 ms   |    43.4 ms   |    77.9 ms   | —            | —            | —            | —            | —            | —            | —            |
| Linked list — 1 00 |    11.2 ms   |    10.6 ms   |    11.8 ms   |    14.7 ms   | —            | —            | —            | —            | —            | —            | —            |
| Allocation stress  |     7.8 ms   |     7.2 ms   |     8.2 ms   |     7.9 ms   | —            | —            | —            | —            | —            | —            | —            |
| Array statistics — |    61.5 ms   |    57.4 ms   |    68.9 ms   |    56.0 ms   | —            | —            | —            |    57.2 ms   |    70.2 ms   |    56.9 ms   | —            |
| SIMD dot product — |    24.0 ms   |    29.2 ms   |    33.6 ms   |    25.3 ms   | —            | —            | —            | —            | —            | —            |    27.7 ms   |
| SIMD-256 dot produ |    22.8 ms   | —            | —            | —            | —            | —            | —            | —            | —            | —            | —            |

## Per-benchmark charts

> Bars are proportional to wall-clock time — **shorter is faster**.

### Fibonacci(42) — recursive

*Classic recursive fib(42). Tests raw function-call throughput.*

```
  vani           ████████████████████████████████████    1.311  s    baseline
  c              ██████████████████░░░░░░░░░░░░░░░░░░    662.9 ms   49.4% faster
  cpp            ██████████████████░░░░░░░░░░░░░░░░░░    659.5 ms   49.7% faster
  rs             ███████████████████████████░░░░░░░░░    972.6 ms   25.8% faster
```

### Sieve of Eratosthenes — primes ≤ 2 000 000

*Boolean sieve with Vec-set inner loop. Tests dense random-access array writes.*

```
  vani           ███████████████████████████░░░░░░░░░      8.6 ms    baseline
  c              █████████████████████░░░░░░░░░░░░░░░      6.6 ms   22.6% faster
  cpp            ████████████████████████████████████     11.3 ms   31.8% slower
  rs             ██████████████████████░░░░░░░░░░░░░░      6.9 ms   19.5% faster
```

### Matrix multiplication 256×256 (i64)

*Naïve triple-loop matmul. Tests arithmetic-dense nested loops.*

```
  vani           ████████████████░░░░░░░░░░░░░░░░░░░░     14.0 ms    baseline
  c              ███████████████████░░░░░░░░░░░░░░░░░     16.5 ms   17.9% slower
  cpp            ████████████████████░░░░░░░░░░░░░░░░     17.2 ms   22.9% slower
  rs (i-j-k)     ████████████████████████████████████     31.6 ms   125.4% slower
  rs (i-k-j)     ███████████░░░░░░░░░░░░░░░░░░░░░░░░░     10.0 ms   28.5% faster
```

### Sort 1 000 000 integers

*vāṇī uses the built-in sort(mut ref xs); others use stdlib. Tests sort quality.*

```
  vani           ███████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░     28.8 ms    baseline
  c              ████████████████████████████████████    139.9 ms   386.4% slower
  cpp            █████████████████████░░░░░░░░░░░░░░░     81.7 ms   184.3% slower
  rs             ████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░     31.9 ms   10.9% slower
```

### Graph BFS — index handles vs. weak_ptr

*KEY BENCHMARK: BFS on a 1 000-node random graph, repeated 1 000×.
  graph.vani / graph_index.{c,cpp,rs} — int-index adjacency list, zero ref-counting.
  graph_weakptr.cpp                   — shared_ptr children + weak_ptr back-edges.*

```
  vani           ███████████░░░░░░░░░░░░░░░░░░░░░░░░░      7.1 ms    baseline
  c              █████████░░░░░░░░░░░░░░░░░░░░░░░░░░░      6.0 ms   15.2% faster
  C++ (index)    ███████████████████████████░░░░░░░░░     17.9 ms   152.1% slower
  C++ (weak_ptr) ████████████████████████████████████     24.0 ms   237.7% slower
  rs             ██████████████░░░░░░░░░░░░░░░░░░░░░░      9.2 ms   28.9% slower
```

### Parallel sum — 50 000 000 elements

*vāṇī: `parallel for … reduce total with +` (3 extra keywords).
C/C++: OpenMP (if available), else serial.
Rust: std::thread manual split.*

```
  vani           ███████████████████████████░░░░░░░░░    217.6 ms    baseline
  c              ███████████████████████████████░░░░░    248.3 ms   14.1% slower
  cpp            ████████████████████████████████████    292.8 ms   34.5% slower
  rs             ██████████████████████████░░░░░░░░░░    214.9 ms    1.2% faster
```

### HashMap — 500 000 insert + 500 000 lookup

*Tests open-addressing HashMap throughput.*

```
  vani           █████████████████░░░░░░░░░░░░░░░░░░░     37.2 ms    baseline
  c              ██████████████████████░░░░░░░░░░░░░░     47.9 ms   28.9% slower
  cpp            ████████████████████░░░░░░░░░░░░░░░░     43.4 ms   16.6% slower
  rs             ████████████████████████████████████     77.9 ms   109.5% slower
```

### Linked list — 1 000 000 nodes, index-based

*vāṇī/C index approach (no raw pointers): O(1) cache-friendly traversal.
C++/Rust use traditional pointer-linked nodes for comparison.*

```
  vani           ████████████████████████████░░░░░░░░     11.2 ms    baseline
  c              ██████████████████████████░░░░░░░░░░     10.6 ms    5.4% faster
  cpp            █████████████████████████████░░░░░░░     11.8 ms    5.2% slower
  rs             ████████████████████████████████████     14.7 ms   30.8% slower
```

### Allocation stress — 500 000 struct alloc/free cycles

*Tests allocator throughput; vāṇī uses RAII affine drop.*

```
  vani           ██████████████████████████████████░░      7.8 ms    baseline
  c              ███████████████████████████████░░░░░      7.2 ms    8.7% faster
  cpp            ████████████████████████████████████      8.2 ms    4.7% slower
  rs             ███████████████████████████████████░      7.9 ms    1.3% slower
```

### Array statistics — mean + variance of 10 000 000 values

*vāṇī: two `parallel for … reduce` passes (OpenMP-backed).
Sequential baselines: C/C++/Rust stats.{c,cpp,rs}.
Fair parallel baselines: stats_omp.{c,cpp} + stats_threads.rs.*

```
  vani           ████████████████████████████████░░░░     61.5 ms    baseline
  c (seq)        █████████████████████████████░░░░░░░     57.4 ms    6.8% faster
  cpp (seq)      ███████████████████████████████████░     68.9 ms   12.0% slower
  rs (seq)       █████████████████████████████░░░░░░░     56.0 ms    9.0% faster
  c (OpenMP)     █████████████████████████████░░░░░░░     57.2 ms    7.0% faster
  cpp (OpenMP)   ████████████████████████████████████     70.2 ms   14.0% slower
  rs (threads)   █████████████████████████████░░░░░░░     56.9 ms    7.5% faster
```

### SIMD dot product — explicit vec128<f32> vs auto-vectorized (4 M elements)

*vāṇī: explicit vec128<f32> simd_mul + simd_reduce_add.
C/C++/Rust: scalar loop auto-vectorized by compiler.
c_sse: explicit __m128 SSE intrinsics — fair explicit-vs-explicit comparison.*

```
  vani           ██████████████████████████░░░░░░░░░░     24.0 ms    baseline
  c (auto-vec)   ███████████████████████████████░░░░░     29.2 ms   21.8% slower
  c (SSE expl)   ██████████████████████████████░░░░░░     27.7 ms   15.4% slower
  cpp (auto-vec) ████████████████████████████████████     33.6 ms   40.3% slower
  rs (auto-vec)  ███████████████████████████░░░░░░░░░     25.3 ms    5.7% slower
```

### SIMD-256 dot product — vec256<f32> vs vec128<f32> vs scalar (4 M elements)

*vani-only: vec256 (ymm/SVE) vs vec128 (xmm/NEON) vs auto-vectorized scalar.*

```
  vani           ████████████████████████████████████     22.8 ms    baseline
```

## Key insight: index handles vs. `weak_ptr`

Benchmark `05_graph_bfs` is the most architecture-revealing comparison.
vāṇī has no `weak_ptr` equivalent — its **affine ownership model** means
pointers cannot be aliased without explicit `ref`/`mut ref` borrows, which
makes cyclic references impossible to express directly. Instead, cyclic
graphs are stored as **integer indices** into a contiguous `Vec<T>`.

| Approach | Heap allocs | Atomic ops | Cache friendly |
|----------|-------------|------------|----------------|
| C++ `weak_ptr` | one per node | `lock()` ≥ 2 per access | poor (pointer chase) |
| vāṇī / C++ index | zero (flat Vec) | none | excellent (contiguous) |


## Energy (package, Intel RAPL)

Median joules per run for the whole CPU package, idle power included.
Lower is better. Ratio is relative to C.

| Benchmark | vani | c | cpp | rs | vani / c |
|---|---|---|---|---|---|
| Fibonacci(42) — recursive | 40.219 J | 18.225 J | 18.302 J | 26.886 J | 2.21 |
| Sieve of Eratosthenes — primes ≤ 2 000 000 | 0.314 J | 0.187 J | 0.290 J | 0.188 J | 1.68 |
| Matrix multiplication 256×256 (i64) | 0.385 J | 0.451 J | 0.469 J | 0.876 J | 0.85 |
| Sort 1 000 000 integers | 0.792 J | 4.381 J | 2.157 J | 0.863 J | 0.18 |
| Graph BFS — index handles vs. weak_ptr | 0.195 J | 0.156 J | — | 0.265 J | 1.25 |
| Parallel sum — 50 000 000 elements | 6.145 J | 6.791 J | 10.066 J | 7.849 J | 0.90 |
| HashMap — 500 000 insert + 500 000 lookup | 1.295 J | 1.415 J | 1.489 J | 2.553 J | 0.91 |
| Linked list — 1 000 000 nodes, index-based | 0.382 J | 0.354 J | 0.450 J | 0.491 J | 1.08 |
| Allocation stress — 500 000 struct alloc/free cycles | 0.274 J | 0.246 J | 0.281 J | 0.276 J | 1.12 |
| Array statistics — mean + variance of 10 000 000 values | 2.131 J | 2.133 J | 2.423 J | 1.758 J | 1.00 |
| SIMD dot product — explicit vec128<f32> vs auto-vectorized (4 M elements) | 0.839 J | 0.763 J | 0.933 J | 0.702 J | 1.10 |
| SIMD-256 dot product — vec256<f32> vs vec128<f32> vs scalar (4 M elements) | 0.713 J | — | — | — | — |
