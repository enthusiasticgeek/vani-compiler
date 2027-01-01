# Growth with input size

Each benchmark at 1x, 2x and 4x its default size; median of 3 runs. k is the fitted exponent in time ~ n^k (log-log least squares over the three points); an n log n algorithm shows k slightly above 1.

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
```

| Benchmark | expected | vanic static bound | vani k | c k | cpp k | rs k | vani time at 4x (ms) | c | cpp | rs |
|---|---|---|---|---|---|---|---|---|---|---|
| 02_sieve (prime sieve up to n) | n log log n | O(n²) | 1.20 | 1.25 | 0.96 | 1.33 | 43.4 | 35.8 | 40.7 | 40.8 |
| 03_matrix_mul (n x n matrices) | n^3 | O(n³) | 3.03 | 3.93 | 3.76 | 4.12 | 880.4 | 3999.2 | 3203.6 | 8669.4 |
| 04_sorting (sort n integers) | n log n | O(n log n) | 1.47 | 0.86 | 1.01 | 1.03 | 247.6 | 930.4 | 330.9 | 126.9 |
| 07_hashmap (n inserts + n lookups) | n | O(n) | 1.32 | — | 0.97 | 1.21 | 277.4 | — | 156.4 | 390.9 |

Process start-up (about 1 ms) is included in every time, which pulls k slightly below the true exponent for the fastest runs.

Notes on this run (2027-01-01, Linux, Intel Xeon E3-1220 v3, shared machine):

- Timings are the median of 3 runs on a machine with other load, so single
  points are noisy (C++ sort reads 330 ms at both 2x and 4x). A follow-up
  sweep of vani's sort alone from 1M to 8M elements gave a flat 1.0-1.2 ns
  per n log2 n, i.e. clean n log n; the k = 1.47 above is noise.
- Matrix multiply: vani's source uses the cache-friendly i-k-j loop order,
  the C / C++ / Rust sources use i-j-k, so that row compares loop orders more
  than compilers (see RESULTS.md).
- The C hashmap reference timed out at 4x (2M keys): its table does not grow
  enough, a bug in the C baseline, not in vani.
- The sieve's static bound O(n²) is a nested-loop upper bound; the true cost
  is n log log n.
