# Benchmark Results — vāṇī vs Rust vs C vs C++

*Generated: 2027-01-01 08:51 — 5 timing run(s) per benchmark, median reported.*
*C/C++ flags: `-O3 -march=native`. Rust flags: `-C opt-level=3 -C target-cpu=native`.*
*vāṇī uses LLVM backend with `opt -O3 --mcpu=native` + `llc -O3 -mcpu=native`.*

## System
```
OS       : Linux 6.12.118+deb13-rt-amd64 x86_64
Python   : 3.13.5
vanic    : /home/virgo/source/vani-compiler/target/release/vanic
CC       : /usr/bin/gcc
CXX      : /usr/bin/g++
rustc    : /home/virgo/.cargo/bin/rustc
```

## Summary

| Benchmark | vani         | c            | cpp          | rs           | rs_ikj       | cpp_idx      | cpp_weak     | omp_c        | omp_cpp      | rs_par       | c_sse        |
|--------------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|--------------|
| Fibonacci(42) — re |   1.223  s   |   618.7 ms   |   626.3 ms   |   924.9 ms   | —            | —            | —            | —            | —            | —            | —            |
| Sieve of Eratosthe |     8.4 ms   |     6.7 ms   |    11.2 ms   |     7.6 ms   | —            | —            | —            | —            | —            | —            | —            |
| Matrix multiplicat |    13.9 ms   |    16.4 ms   |    17.0 ms   |    29.2 ms   |     9.8 ms   | —            | —            | —            | —            | —            | —            |
| Sort 1 000 000 int |    28.9 ms   |   142.5 ms   |    78.5 ms   |    32.3 ms   | —            | —            | —            | —            | —            | —            | —            |
| Graph BFS — index  |     6.9 ms   |     5.9 ms   | —            |     9.0 ms   | —            |    17.3 ms   |    22.7 ms   | —            | —            | —            | —            |
| Parallel sum — 50  | no compiler  |   256.6 ms   |   293.8 ms   |   217.3 ms   | —            | —            | —            | —            | —            | —            | —            |
| HashMap — 500 000  |    39.6 ms   |    47.3 ms   |    43.3 ms   |    95.8 ms   | —            | —            | —            | —            | —            | —            | —            |
| Linked list — 1 00 |    11.0 ms   |    10.8 ms   |    12.0 ms   |    14.8 ms   | —            | —            | —            | —            | —            | —            | —            |
| Allocation stress  |     8.1 ms   |     7.4 ms   |     8.2 ms   |     8.1 ms   | —            | —            | —            | —            | —            | —            | —            |
| Array statistics — | no compiler  |    59.0 ms   |    73.1 ms   |    58.2 ms   | —            | —            | —            |    66.0 ms   |    79.8 ms   |    60.4 ms   | —            |
| SIMD dot product — |    25.8 ms   |    30.2 ms   |    35.4 ms   |    26.6 ms   | —            | —            | —            | —            | —            | —            |    28.6 ms   |
| SIMD-256 dot produ |    23.8 ms   | —            | —            | —            | —            | —            | —            | —            | —            | —            | —            |

## Per-benchmark charts

> Bars are proportional to wall-clock time — **shorter is faster**.

### Fibonacci(42) — recursive

*Classic recursive fib(42). Tests raw function-call throughput.*

```
  vani           ████████████████████████████████████    1.223  s    baseline
  c              ██████████████████░░░░░░░░░░░░░░░░░░    618.7 ms   49.4% faster
  cpp            ██████████████████░░░░░░░░░░░░░░░░░░    626.3 ms   48.8% faster
  rs             ███████████████████████████░░░░░░░░░    924.9 ms   24.4% faster
```

### Sieve of Eratosthenes — primes ≤ 2 000 000

*Boolean sieve with Vec-set inner loop. Tests dense random-access array writes.*

```
  vani           ███████████████████████████░░░░░░░░░      8.4 ms    baseline
  c              █████████████████████░░░░░░░░░░░░░░░      6.7 ms   20.8% faster
  cpp            ████████████████████████████████████     11.2 ms   33.0% slower
  rs             ████████████████████████░░░░░░░░░░░░      7.6 ms   10.2% faster
```

### Matrix multiplication 256×256 (i64)

*Naïve triple-loop matmul. Tests arithmetic-dense nested loops.*

```
  vani           █████████████████░░░░░░░░░░░░░░░░░░░     13.9 ms    baseline
  c              ████████████████████░░░░░░░░░░░░░░░░     16.4 ms   18.0% slower
  cpp            █████████████████████░░░░░░░░░░░░░░░     17.0 ms   22.3% slower
  rs (i-j-k)     ████████████████████████████████████     29.2 ms   110.0% slower
  rs (i-k-j)     ████████████░░░░░░░░░░░░░░░░░░░░░░░░      9.8 ms   29.8% faster
```

### Sort 1 000 000 integers

*vāṇī uses the built-in sort(mut ref xs); others use stdlib. Tests sort quality.*

```
  vani           ███████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░     28.9 ms    baseline
  c              ████████████████████████████████████    142.5 ms   393.4% slower
  cpp            ████████████████████░░░░░░░░░░░░░░░░     78.5 ms   171.8% slower
  rs             ████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░     32.3 ms   11.7% slower
```

### Graph BFS — index handles vs. weak_ptr

*KEY BENCHMARK: BFS on a 1 000-node random graph, repeated 1 000×.
  graph.vani / graph_index.{c,cpp,rs} — int-index adjacency list, zero ref-counting.
  graph_weakptr.cpp                   — shared_ptr children + weak_ptr back-edges.*

```
  vani           ███████████░░░░░░░░░░░░░░░░░░░░░░░░░      6.9 ms    baseline
  c              █████████░░░░░░░░░░░░░░░░░░░░░░░░░░░      5.9 ms   14.3% faster
  C++ (index)    ████████████████████████████░░░░░░░░     17.3 ms   150.5% slower
  C++ (weak_ptr) ████████████████████████████████████     22.7 ms   227.2% slower
  rs             ██████████████░░░░░░░░░░░░░░░░░░░░░░      9.0 ms   30.5% slower
```

### Parallel sum — 50 000 000 elements

*vāṇī: `parallel for … reduce total with +` (3 extra keywords).
C/C++: OpenMP (if available), else serial.
Rust: std::thread manual split.*

```
  c              ███████████████████████████████░░░░░    256.6 ms    baseline
  cpp            ████████████████████████████████████    293.8 ms   14.5% slower
  rs             ███████████████████████████░░░░░░░░░    217.3 ms   15.3% faster
```

<details><summary>Errors / skipped</summary>

- **vani**: compile failed — cc failed while linking:
/usr/bin/ld: /tmp/vanic-parsum-2826827-1798811485777853310.o: in function `fn_main':
vanic-parsum-2826827-1798811485777853310.ll:(.text+0x3d5f): undefined reference to `GOMP_parallel'
/usr/bin/ld: /tmp/vanic-parsum-2826827-1798811485777853310.o: in function `__intent_par_main_0':
vanic-parsum-2826827-1798811485777853310.ll:(.text+0x3e39): undefined reference to `omp_get_thread_num'
/usr/bin/ld: vanic-parsum-2826827-1798811485777853310.ll:(.text+0x3e40): undefined reference to `omp_get_num_threads'
collect2: error: ld returned 1 exit status

</details>

### HashMap — 500 000 insert + 500 000 lookup

*Tests open-addressing HashMap throughput.*

```
  vani           ███████████████░░░░░░░░░░░░░░░░░░░░░     39.6 ms    baseline
  c              ██████████████████░░░░░░░░░░░░░░░░░░     47.3 ms   19.5% slower
  cpp            ████████████████░░░░░░░░░░░░░░░░░░░░     43.3 ms    9.5% slower
  rs             ████████████████████████████████████     95.8 ms   141.9% slower
```

### Linked list — 1 000 000 nodes, index-based

*vāṇī/C index approach (no raw pointers): O(1) cache-friendly traversal.
C++/Rust use traditional pointer-linked nodes for comparison.*

```
  vani           ███████████████████████████░░░░░░░░░     11.0 ms    baseline
  c              ██████████████████████████░░░░░░░░░░     10.8 ms    2.1% faster
  cpp            █████████████████████████████░░░░░░░     12.0 ms    8.7% slower
  rs             ████████████████████████████████████     14.8 ms   34.2% slower
```

### Allocation stress — 500 000 struct alloc/free cycles

*Tests allocator throughput; vāṇī uses RAII affine drop.*

```
  vani           ████████████████████████████████████      8.1 ms    baseline
  c              ████████████████████████████████░░░░      7.4 ms    9.2% faster
  cpp            ████████████████████████████████████      8.2 ms    0.9% slower
  rs             ████████████████████████████████████      8.1 ms    0.5% faster
```

### Array statistics — mean + variance of 10 000 000 values

*vāṇī: two `parallel for … reduce` passes (OpenMP-backed).
Sequential baselines: C/C++/Rust stats.{c,cpp,rs}.
Fair parallel baselines: stats_omp.{c,cpp} + stats_threads.rs.*

```
  c (seq)        ███████████████████████████░░░░░░░░░     59.0 ms    baseline
  cpp (seq)      █████████████████████████████████░░░     73.1 ms   23.9% slower
  rs (seq)       ██████████████████████████░░░░░░░░░░     58.2 ms    1.4% faster
  c (OpenMP)     ██████████████████████████████░░░░░░     66.0 ms   11.8% slower
  cpp (OpenMP)   ████████████████████████████████████     79.8 ms   35.2% slower
  rs (threads)   ███████████████████████████░░░░░░░░░     60.4 ms    2.5% slower
```

<details><summary>Errors / skipped</summary>

- **vani**: compile failed — cc failed while linking:
/usr/bin/ld: /tmp/vanic-stats-2827313-1798811495840050042.o: in function `fn_main':
vanic-stats-2827313-1798811495840050042.ll:(.text+0x3dd2): undefined reference to `GOMP_parallel'
/usr/bin/ld: vanic-stats-2827313-1798811495840050042.ll:(.text+0x3e41): undefined reference to `GOMP_parallel'
/usr/bin/ld: /tmp/vanic-stats-2827313-1798811495840050042.o: in function `__intent_par_main_0':
vanic-stats-2827313-1798811495840050042.ll:(.text+0x3fb9): undefined reference to `omp_get_thread_num'
/usr/bin/ld: vanic-stats-2827313-1798811495840050042.ll:(.text+0x3fc0): undefined reference to `omp_get_num_threads'
/usr/bin/ld: /tmp/vanic-stats-2827313-1798811495840050042.o: in function `__intent_par_main_1':
vanic-stats-2827313-1798811495840050042.ll:(.text+0x40df): undefined reference to `omp_get_thread_num'
/usr/bin/ld: vanic-stats-2827313-1798811495840050042.ll:(.text+0x40e6): undefined reference to `omp_get_num_threads'
collect2: error: ld returned 1 exit status

</details>

### SIMD dot product — explicit vec128<f32> vs auto-vectorized (4 M elements)

*vāṇī: explicit vec128<f32> simd_mul + simd_reduce_add.
C/C++/Rust: scalar loop auto-vectorized by compiler.
c_sse: explicit __m128 SSE intrinsics — fair explicit-vs-explicit comparison.*

```
  vani           ██████████████████████████░░░░░░░░░░     25.8 ms    baseline
  c (auto-vec)   ███████████████████████████████░░░░░     30.2 ms   16.9% slower
  c (SSE expl)   █████████████████████████████░░░░░░░     28.6 ms   11.0% slower
  cpp (auto-vec) ████████████████████████████████████     35.4 ms   37.0% slower
  rs (auto-vec)  ███████████████████████████░░░░░░░░░     26.6 ms    3.0% slower
```

### SIMD-256 dot product — vec256<f32> vs vec128<f32> vs scalar (4 M elements)

*vani-only: vec256 (ymm/SVE) vs vec128 (xmm/NEON) vs auto-vectorized scalar.*

```
  vani           ████████████████████████████████████     23.8 ms    baseline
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
| Fibonacci(42) — recursive | 39.728 J | 24.042 J | 27.231 J | 41.929 J | 1.65 |
| Sieve of Eratosthenes — primes ≤ 2 000 000 | 0.411 J | 0.309 J | 0.512 J | 0.361 J | 1.33 |
| Matrix multiplication 256×256 (i64) | 0.656 J | 0.800 J | 0.781 J | 1.362 J | 0.82 |
| Sort 1 000 000 integers | 1.341 J | 6.267 J | 3.258 J | 1.458 J | 0.21 |
| Graph BFS — index handles vs. weak_ptr | 0.332 J | 0.274 J | — | 0.410 J | 1.21 |
| Parallel sum — 50 000 000 elements | — | 9.740 J | 10.369 J | 7.178 J | — |
| HashMap — 500 000 insert + 500 000 lookup | 1.277 J | 1.651 J | 1.715 J | 3.623 J | 0.77 |
| Linked list — 1 000 000 nodes, index-based | 0.495 J | 0.472 J | 0.459 J | 0.591 J | 1.05 |
| Allocation stress — 500 000 struct alloc/free cycles | 0.327 J | 0.365 J | 0.314 J | 0.341 J | 0.90 |
| Array statistics — mean + variance of 10 000 000 values | — | 2.117 J | 3.248 J | 2.233 J | — |
| SIMD dot product — explicit vec128<f32> vs auto-vectorized (4 M elements) | 1.171 J | 1.339 J | 1.582 J | 1.132 J | 0.87 |
| SIMD-256 dot product — vec256<f32> vs vec128<f32> vs scalar (4 M elements) | 0.903 J | — | — | — | — |
