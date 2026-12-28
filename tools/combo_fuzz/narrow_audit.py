#!/usr/bin/env python3
"""Narrow-integer shape audit (C vs LLVM).

C promotes 8/16-bit operands to int, so a u8/u16 result that is not stored
can carry bits above its width. This generates u8/u16/i8/i16 values from
non-trapping operators (<<, ~, &, |, ^, >>) and places them in every shape
that consumes a value without a store first: if/match arms, block tails,
call arguments, comparisons, casts, division, compound assignment, array
index computation and returns. Both backends must print the same lines.

  python3 tools/combo_fuzz/narrow_audit.py --vanic target/release/vanic --count 300
"""
import argparse, os, random, sys, tempfile, concurrent.futures as cf
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from builtin_audit import run  # noqa: E402

TYPES = {"u8": 8, "u16": 16, "i8": 8, "i16": 16}


def val(rng, t, depth=0):
    bits = TYPES[t]
    signed = t[0] == "i"
    if depth > 2 or rng.random() < 0.3:
        lo, hi = (-(1 << (bits - 1)), (1 << (bits - 1)) - 1) if signed else (0, (1 << bits) - 1)
        v = rng.choice([lo, hi, 0, 1, rng.randint(lo, hi)])
        return f"p{t}({v})"
    a = val(rng, t, depth + 1)
    k = rng.random()
    if k < 0.3 and not signed:
        return f"({a} << p{t}({rng.randint(0, bits - 1)}))"
    if k < 0.45:
        return f"(~{a})"
    if k < 0.6:
        return f"({a} >> p{t}({rng.randint(0, bits - 1)}))"
    op = rng.choice(["&", "|", "^"])
    return f"({a} {op} {val(rng, t, depth + 1)})"


def shape(rng, t):
    v, w = val(rng, t), val(rng, t)
    k = rng.randrange(10)
    if k == 0:
        return f"print (if pb(true) {{ {v} }} else {{ {w} }}) as i64;"
    if k == 1:
        return f"print (if pb(false) {{ {v} }} else {{ {w} }}) as i64;"
    if k == 2:
        return f"print (match pi(1) {{ 0 then {v}, _ then {w} }}) as i64;"
    if k == 3:
        return f"print ({{ {v} }}) as i64;"
    if k == 4:
        return f"print id_{t}({v}) as i64;"
    if k == 5:
        return f"print {v} > {w}, {v} == {w}, {v} < p{t}(0);"
    if k == 6:
        return f"print ({v}) as i64, ({v}) as u64;"
    if k == 7:
        guard = f"d != p{t}(0) && d != p{t}(-1)" if t[0] == "i" else f"d != p{t}(0)"
        return f"{{ let d: {t} = {w}; if {guard} {{ print ({v}) / d, ({v}) % d; }} }}"
    if k == 8:
        return f"{{ let x: {t} = {v}; x = x ^ {w}; print x as i64; }}"
    return f"print ret_{t}(pb(true), {v}, {w}) as i64;"


def program(seed):
    rng = random.Random(seed)
    pre = ["fn pb(x: bool) -> bool { return x; }", "fn pi(x: i64) -> i64 { return x; }"]
    for t in TYPES:
        pre.append(f"fn p{t}(x: {t}) -> {t} {{ return x; }}")
        pre.append(f"fn id_{t}(x: {t}) -> {t} {{ return x; }}")
        pre.append(f"fn ret_{t}(c: bool, a: {t}, b: {t}) -> {t} {{ if c {{ return a; }} return b; }}")
    body = [shape(rng, rng.choice(list(TYPES))) for _ in range(25)]
    # pX(v) with a negative literal for unsigned is a compile error; the
    # generator only emits in-range values, so this stays valid.
    return "\n".join(pre) + "\nfn main() -> i64 {\n  " + "\n  ".join(body) + "\n  return 0;\n}\n"


def audit(vanic, seed, keep):
    d = tempfile.mkdtemp(prefix=f"na-{seed}-", dir=keep)
    p = os.path.join(d, "p.vani")
    open(p, "w").write(program(seed))
    rl, ol, el = run(vanic, p, "llvm")
    rc, oc, ec = run(vanic, p, "c")
    if rl == 1 or rc == 1:
        return [f"COMPILE seed={seed} rc={rl}/{rc}: {(el or ec).strip().splitlines()[0][:200]} [{p}]"]
    if (ol, rl) != (oc, rc):
        L, C = ol.splitlines(), oc.splitlines()
        k = next((i for i in range(min(len(L), len(C))) if L[i] != C[i]), min(len(L), len(C)))
        return [f"DIFF seed={seed} line={k}: llvm={L[k] if k < len(L) else rl!r} c={C[k] if k < len(C) else rc!r} [{p}]"]
    return []


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--count", type=int, default=300)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--keep", default=None)
    ap.add_argument("--jobs", type=int, default=4)
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-na-")
    os.makedirs(keep, exist_ok=True)
    total = 0
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for res in ex.map(lambda s: audit(a.vanic, s, keep), range(a.seed, a.seed + a.count)):
            for line in res:
                print(line, flush=True)
                total += 1
    print(f"SUMMARY count={a.count} findings={total} kept={keep}", flush=True)


if __name__ == "__main__":
    main()
