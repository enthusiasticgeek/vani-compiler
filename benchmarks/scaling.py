#!/usr/bin/env python3
"""Empirical growth check: run four benchmarks at 1x, 2x and 4x their input
size in every language and fit the exponent k in  time ~ n^k.

Compares the measured growth with the expected complexity and with vanic's
own static bound (`vanic check --big-o=force`). Uses the same compilers and
flags as run_benchmarks.py.

    python3 benchmarks/scaling.py            # writes results/SCALING.md
"""
import math
import re
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).parent
sys.path.insert(0, str(HERE))
import run_benchmarks as rb  # noqa: E402

# (dir, files per language, pattern of the size literal, base n, expected, note)
CASES = [
    ("02_sieve", {"vani": "sieve.vani", "c": "sieve.c", "cpp": "sieve.cpp", "rs": "sieve.rs"},
     r"\b2_?000_?000(?![0-9_])", 2_000_000, "n log log n", "prime sieve up to n"),
    ("03_matrix_mul", {"vani": "matmul.vani", "c": "matmul.c", "cpp": "matmul.cpp", "rs": "matmul.rs"},
     r"(?<=[=\s])256\b(?!\s*[x×])", 256, "n^3", "n x n matrices"),
    ("04_sorting", {"vani": "sort.vani", "c": "sort.c", "cpp": "sort.cpp", "rs": "sort.rs"},
     r"\b1_?000_?000(?![0-9_])", 1_000_000, "n log n", "sort n integers"),
    ("07_hashmap", {"vani": "hash.vani", "c": "hash.c", "cpp": "hash.cpp", "rs": "hash.rs"},
     r"\b500_?000(LL)?\b", 500_000, "n", "n inserts + n lookups"),
]
SCALES = [1, 2, 4]
RUNS = 3


def scaled_source(text: str, pattern: str, base: int, scale: int, lang: str) -> str:
    n = base * scale
    def rep(m):
        suffix = m.group(1) if m.groups() and m.group(1) else ""
        return f"{n}{suffix}"
    new, count = re.subn(pattern, rep, text)
    if count == 0:
        raise SystemExit(f"size literal not found ({pattern}) in a {lang} source")
    return new


def compile_one(lang: str, src: Path, exe: Path, compilers) -> bool:
    if lang == "vani":
        ok, msg = rb.compile_vani(src, exe, compilers)
    elif lang == "c":
        ok, msg = rb.compile_c(src, exe, compilers)
    elif lang == "cpp":
        ok, msg = rb.compile_cpp(src, exe, compilers)
    else:
        ok, msg = rb.compile_rust(src, exe, compilers)
    if not ok:
        print(f"  compile failed ({lang} {src.name}): {msg[:300]}", file=sys.stderr)
    return ok


def static_bound(vanic: str, src: Path) -> str:
    r = subprocess.run([vanic, "check", "--big-o=force", str(src)], capture_output=True, text=True, timeout=120)
    m = re.search(r"fn main: (O\([^)]*\))", r.stdout + r.stderr)
    return m.group(1) if m else "?"


def main():
    compilers = rb.detect_compilers()
    tmp = Path(tempfile.mkdtemp(prefix="vani-scaling-"))
    lines = ["# Growth with input size", "",
             f"Each benchmark at 1x, 2x and 4x its default size; median of {RUNS} runs. "
             "k is the fitted exponent in time ~ n^k (log-log least squares over the three points); "
             "an n log n algorithm shows k slightly above 1.", "",
             "## System", "```", *rb._sysinfo(compilers), "```", "",
             "| Benchmark | expected | vanic static bound | vani k | c k | cpp k | rs k | vani time at 4x (ms) | c | cpp | rs |",
             "|---|---|---|---|---|---|---|---|---|---|---|"]
    for d, files, pat, base, expected, note in CASES:
        print(f"== {d}", flush=True)
        ks, t4 = {}, {}
        for lang, fname in files.items():
            src_text = (HERE / d / fname).read_text()
            pts = []
            for sc in SCALES:
                src = tmp / f"{d}_{sc}_{fname}"
                src.write_text(scaled_source(src_text, pat, base, sc, lang))
                exe = tmp / f"{d}_{sc}_{lang}"
                if not compile_one(lang, src, exe, compilers):
                    break
                med, out, ok = rb.time_run(exe, RUNS)
                if not ok:
                    print(f"  run failed ({lang} x{sc}): {out[:200]}", file=sys.stderr)
                    break
                pts.append((base * sc, med))
                print(f"  {lang:4} x{sc}: {med * 1000:8.1f} ms", flush=True)
            if len(pts) == len(SCALES):
                xs = [math.log(n) for n, _ in pts]
                ys = [math.log(t) for _, t in pts]
                mx, my = sum(xs) / len(xs), sum(ys) / len(ys)
                k = sum((x - mx) * (y - my) for x, y in zip(xs, ys)) / sum((x - mx) ** 2 for x in xs)
                ks[lang], t4[lang] = f"{k:.2f}", f"{pts[-1][1] * 1000:.1f}"
        sb = static_bound(compilers["vanic"], HERE / d / files["vani"])
        row = [f"{d} ({note})", expected, sb] + [ks.get(l, "—") for l in ("vani", "c", "cpp", "rs")] \
              + [t4.get(l, "—") for l in ("vani", "c", "cpp", "rs")]
        lines.append("| " + " | ".join(row) + " |")
    lines += ["", "Process start-up (about 1 ms) is included in every time, which pulls k "
              "slightly below the true exponent for the fastest runs."]
    out = HERE / "results" / "SCALING.md"
    out.write_text("\n".join(lines) + "\n")
    print("\n".join(lines))
    print(f"\nwritten to {out}")


if __name__ == "__main__":
    main()
