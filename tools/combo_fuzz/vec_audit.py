#!/usr/bin/env python3
"""Differential audit of the Vec / Str built-ins (the non-scalar families).

Discovery: for each built-in, try argument-kind combinations (ref/mut ref/
owned Vec<i64> and Vec<f64>, Str, i64, u64, f64) and call it as
`let r: bool = f(...)`. A clean check means the call fits and returns bool;
the single error "must be assignable to bool, got T" means it fits and
returns T. Anything else means the combination does not fit.

Audit: every fitting signature is called over edge-case vectors and scalars
on the C and LLVM backends; the outputs (result, plus the vector after a
`mut ref` call) must agree line for line, including where a trap happens.
Each row starts with a `#` line, so a trap is attributed to its row.

  python3 tools/combo_fuzz/vec_audit.py --vanic target/release/vanic \
      --only vec_ --jobs 6 > log 2>&1      # grep SUMMARY log
"""
import argparse, itertools, os, re, subprocess, sys, tempfile, concurrent.futures as cf

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from builtin_audit import builtin_names, run  # noqa: E402

MIN = "(-9223372036854775807 - 1)"
MAX = "9223372036854775807"
VI = [[], ["0"], [MIN], [MAX], ["3", "1", "2"], ["5", "5", "5"], [MAX, "1"], [MIN, "-1"],
      ["-7", "0", "7", "-7", "3", "9", "1", "1", "2"], [str((i * 37) % 23 - 11) for i in range(40)]]
VF = [[], ["0.0"], ["(-0.0)", "0.0"], ["nanv()", "1.0"], ["infv()", "(0.0 - infv())"],
      ["1.0e308", "1.0e308"], ["3.5", "(-2.25)", "1.0", "1.0"]]
SI = ["0", "1", "-1", "2", "3", "9", "100", MIN, MAX]
SU = ["(0 as u64)", "(1 as u64)", "(3 as u64)", "18446744073709551615"]
SF = ["0.0", "(-0.0)", "1.0", "(-1.5)", "nanv()", "infv()", "1.0e308"]
SS = ['""', '"a"', '"abc"', '"a,b,,c"', '"  x  "', '"h\\x41llo"', '"aaaa"']

PRE = """fn nanv() -> f64 { let z: f64 = zero(); return z / z; }
fn infv() -> f64 { let z: f64 = zero(); return 1.0 / z; }
fn zero() -> f64 { return 0.0; }
fn idi(x: i64) -> i64 { return x; }
fn idu(x: u64) -> u64 { return x; }
fn idf(x: f64) -> f64 { return x; }
fn pv(xs: ref Vec<i64>) { print "["; for x in ref xs { print x; } print "]"; }
fn pf(xs: ref Vec<f64>) { print "["; for x in ref xs { print x; } print "]"; }
fn dbl(x: i64) -> i64 { return x * 2; }
fn ident(x: i64) -> i64 { return x; }
fn negx(x: i64) -> i64 { return 0 - x; }
fn is_even(x: i64) -> bool { return x % 2 == 0; }
fn is_pos(x: i64) -> bool { return x > 0; }
fn add2(a: i64, b: i64) -> i64 { return a + b; }
fn sub2(a: i64, b: i64) -> i64 { return a - b; }
fn max2(a: i64, b: i64) -> i64 { if a > b { return a; } return b; }
fn halff(x: f64) -> f64 { return x / 2.0; }
fn sqf(x: f64) -> f64 { return x * x; }
fn isposf(x: f64) -> bool { return x > 0.0; }
fn addf(a: f64, b: f64) -> f64 { return a + b; }
fn mulf(a: f64, b: f64) -> f64 { return a * b; }
fn popt(o: Option<i64>) { print option_is_some(o); print option_unwrap_or(o, 0); }
fn pvr(xs: ref Vec<ref Vec<i64>>) { print "[r"; for x in ref xs { pv(x); } print "r]"; }
fn pos(xs: ref Vec<OwnedStr>) { print "[s"; for x in ref xs { print x; } print "s]"; }
fn poptb(o: Option<bool>) { let k: i64 = match o { Option.Some(v) then (if v { 1 } else { 0 }), Option.None then -1 }; print k; }
fn poptf(o: Option<f64>) { let isn: bool = match o { Option.Some(v) then false, Option.None then true }; if isn { print "none"; } else { let v: f64 = match o { Option.Some(x) then x, Option.None then 0.0 }; print v; } }
fn pbuf(b: ref [u8; 8]) { print "[b"; for x in ref b { print x; } print "b]"; }
fn pu(xs: ref Vec<u64>) { print "["; for x in ref xs { print x; } print "]"; }
fn ps(xs: ref Vec<Str>) { print "["; for x in ref xs { print x; } print "]"; }
fn pvv(xs: ref Vec<Vec<i64>>) { print "[["; for x in ref xs { pv(ref x); } print "]]"; }
"""

# kind -> (argument text, sample-value list or None)
KINDS = ["rs", "mb", "b", "rv", "mv", "ov", "rf", "mf", "of", "s", "i", "u", "f", "g1", "gp", "g2", "h1", "hp", "h2"]
FNK = {"g1": ["dbl", "ident", "negx"], "gp": ["is_even", "is_pos"], "g2": ["add2", "sub2", "max2"],
       "h1": ["halff", "sqf"], "hp": ["isposf"], "h2": ["addf", "mulf"]}
ARG = {"rs": "ref s{n}", "mb": "mut ref b{n}", "b": "{x}", "rv": "ref v{n}", "mv": "mut ref v{n}", "ov": "v{n}", "rf": "ref w{n}", "mf": "mut ref w{n}",
       "of": "w{n}", "s": "{x}", "i": "idi({x})", "u": "idu({x})", "f": "idf({x})",
       **{k: "{x}" for k in FNK}}
PRINT = {"i64": "print r;", "u64": "print r;", "f64": "print r;", "bool": "print r;", "Str": "print r;",
         "OwnedStr": "print r;", "Vec<i64>": "pv(ref r);", "Vec<f64>": "pf(ref r);",
         "Vec<Vec<i64>>": "pvv(ref r);", "Vec<u64>": "pu(ref r);", "Vec<Str>": "ps(ref r);", "Vec<OwnedStr>": "pos(ref r);", "Option__i64": "popt(r);", "Option__bool": "poptb(r);", "Option__f64": "poptf(r);", "Option<i64>": "popt(r);",
         "Vec<ref Vec<i64>>": "pvr(ref r);", "()": ""}


VS = [[], ['""'], ['"a"', '"b"'], ['"x,y"', '""', '"zz"']]


def decl(kind, n, vals):
    if kind == "rs":
        return " ".join([f"let s{n}: Vec<OwnedStr> = vec_with_capacity(0);"] + [f"push(mut ref s{n}, {x} + \"\");" for x in vals])
    if kind == "mb":
        return f"let b{n}: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 0];"
    ty = "i64" if kind in ("rv", "mv", "ov") else "f64"
    lines = [f"let {'v' if ty == 'i64' else 'w'}{n}: Vec<{ty}> = vec_with_capacity(0);"]
    for x in vals:
        lines.append(f"push(mut ref {'v' if ty == 'i64' else 'w'}{n}, {x if ty == 'f64' else f'idi({x})'});")
    return " ".join(lines)


def sample(kind):
    return {"rs": ['"a"'], "mb": [], "b": "true", "rv": ["3", "1"], "mv": ["3", "1"], "ov": ["3", "1"], "rf": ["1.0"], "mf": ["1.0"], "of": ["1.0"],
            "s": '"ab"', "i": "1", "u": "(1 as u64)", "f": "1.0", **{k: v[0] for k, v in FNK.items()}}[kind]


def call_text(name, combo, vals):
    decls, args = [], []
    for n, (k, x) in enumerate(zip(combo, vals)):
        if k in ("rs", "mb", "rv", "mv", "ov", "rf", "mf", "of"):
            decls.append(decl(k, n, x))
            args.append(ARG[k].format(n=n))
        else:
            args.append(ARG[k].format(x=x))
    return " ".join(decls), f"{name}({', '.join(args)})"


def check(vanic, src, d):
    p = os.path.join(d, "probe.vani")
    open(p, "w").write(src)
    r = subprocess.run([vanic, "check", p], capture_output=True, text=True, timeout=60)
    return r.returncode, r.stderr


def discover(vanic, name, d):
    sigs = []
    fnk = set(FNK)
    for arity in range(1, 5):
        for combo in itertools.product(KINDS, repeat=arity):
            # function kinds only after a vector; arity 4 only for
            # (vector, scalar/function...) shapes like vec_map_filter_fold
            if any(k in fnk for k in combo) and combo[0] not in ("rv", "rf", "mv", "mf", "ov", "of"):
                continue
            if arity == 4 and (combo[0] not in ("rv", "rf") or any(k not in fnk | {"i", "f"} for k in combo[1:])):
                continue
            # at most one owned vector, and owned/mut kinds only in front
            if sum(k in ("ov", "of") for k in combo) > 1:
                continue
            if arity == 3 and any(k in ("ov", "of", "mv", "mf") for k in combo[1:]):
                continue
            decls, call = call_text(name, combo, [sample(k) for k in combo])
            src = PRE + f"fn main() -> i64 {{ {decls} let r: bool = {call}; print r; return 0; }}\n"
            rc, err = check(vanic, src, d)
            errs = [l for l in err.splitlines() if ": error:" in l]
            if rc == 0:
                sigs.append((combo, "bool"))
            elif len(set(errs)) == 1:
                m = re.search(r"must be assignable to bool, got (.+)$", errs[0])
                if m:
                    sigs.append((combo, m.group(1).strip()))
                elif "returns ()" in errs[0] or "got ()" in errs[0] or "unit" in errs[0]:
                    sigs.append((combo, "()"))
        if sigs:
            break
    return sigs


def rows_for(combo):
    pools = []
    for k in combo:
        pools.append({"rs": VS, "mb": [[]], "b": ["true", "false"], "rv": VI, "mv": VI, "ov": VI, "rf": VF, "mf": VF, "of": VF,
                      "s": SS, "i": SI, "u": SU, "f": SF, **FNK}[k])
    rows = list(itertools.product(*pools))
    if len(rows) > 500:
        rows = rows[::max(1, len(rows) // 500)]
    return rows


# Results that legitimately differ between runs/backends (addresses).
NONDET = {"str_addr"}


def audit_sig(vanic, name, combo, rt, keep):
    if name in NONDET:
        return [f"SKIP {name}{combo} -> {rt} (nondeterministic: an address)"]
    if rt not in PRINT:
        return [f"SKIP {name}{combo} -> {rt} (no printer)"]
    rows = rows_for(combo)
    d = tempfile.mkdtemp(prefix=f"va-{name}-", dir=keep)
    findings, start = [], 0
    while start < len(rows):
        body = []
        # at most 60 rows per program: a trap re-runs the rest, so an
        # unbounded chunk made trap-heavy signatures quadratic
        for vals in rows[start:start + 60]:
            decls, call = call_text(name, combo, vals)
            after = " ".join(("pv" if k == "mv" else "pf") + f"(ref {'v' if k == 'mv' else 'w'}{n});"
                             for n, k in enumerate(combo) if k in ("mv", "mf"))
            after += " ".join(f" pbuf(ref b{n});" for n, k in enumerate(combo) if k == "mb")
            if rt == "()":
                body.append(f'  {{ print "#"; {decls} {call}; {after} }}')
            else:
                ann = rt.replace("Option__i64", "Option<i64>").replace("Option__bool", "Option<bool>").replace("Option__f64", "Option<f64>")
                body.append(f'  {{ print "#"; {decls} let r: {ann} = {call}; {PRINT[rt]} {after} }}')
        src = PRE + "fn main() -> i64 {\n" + "\n".join(body) + "\n  return 0;\n}\n"
        path = os.path.join(d, f"b{start}.vani")
        open(path, "w").write(src)
        rl, ol, el = run(vanic, path, "llvm")
        rc, oc, ec = run(vanic, path, "c")
        if rl == 1 or rc == 1:
            msg = (el or ec).strip().splitlines()
            findings.append(f"COMPILE {name}{combo} rc={rl}/{rc}: {msg[0][:200] if msg else ''} [{path}]")
            break
        L, C = ol.splitlines(), oc.splitlines()
        n = min(len(L), len(C))
        k = next((i for i in range(n) if L[i] != C[i]), None)
        if k is None and (len(L) != len(C) or rl != rc):
            k = n
        if k is not None:
            row = start + max(0, L[:k + 1].count("#") - 1)
            findings.append(f"DIFF {name}{combo} row={rows[row] if row < len(rows) else '?'}: "
                            f"llvm={L[k] if k < len(L) else ('rc=%d %s' % (rl, el.strip()[:80]))!r} "
                            f"c={C[k] if k < len(C) else ('rc=%d %s' % (rc, ec.strip()[:80]))!r} [{path}]")
            start = row + 1
            continue
        if rl == 0:
            start += 60
            continue
        if rl == 3:
            start = start + max(1, L.count("#"))
            continue
        findings.append(f"RC {name}{combo}: rc={rl} err={el.strip()[:160]!r} [{path}]")
        break
    return findings


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--only", default="vec_")
    ap.add_argument("--keep", default=None)
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--discover-only", action="store_true")
    ap.add_argument("--shard", default="0/1", help="i/n: audit every n-th built-in starting at i")
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-va-")
    os.makedirs(keep, exist_ok=True)
    prefixes = a.only.split(",")
    names = [n for n in builtin_names() if any(n.startswith(p) for p in prefixes)]
    si, sn = (int(x) for x in a.shard.split("/"))
    names = names[si::sn]

    def disc(n):
        return n, discover(a.vanic, n, tempfile.mkdtemp(prefix="disc-", dir=keep))

    sigs = {}
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for n, s in ex.map(disc, names):
            if s:
                sigs[n] = s
            else:
                print(f"UNDISCOVERED {n}", flush=True)
    print(f"DISCOVERED {len(sigs)} / {len(names)}", flush=True)
    for n in sorted(sigs):
        for combo, rt in sigs[n]:
            print(f"  {n}({', '.join(combo)}) -> {rt}", flush=True)
    if a.discover_only:
        return
    total = 0
    jobs = [(n, c, rt) for n in sorted(sigs) for c, rt in sigs[n]]
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        futs = {ex.submit(audit_sig, a.vanic, n, c, rt, keep): (n, c) for n, c, rt in jobs}
        for f in cf.as_completed(futs):
            for line in f.result():
                print(line, flush=True)
                total += not line.startswith("SKIP")
            print(f"DONE {futs[f][0]}{futs[f][1]}", flush=True)
    print(f"SUMMARY sigs={len(jobs)} findings={total} kept={keep}", flush=True)


if __name__ == "__main__":
    main()
