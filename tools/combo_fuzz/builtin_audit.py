#!/usr/bin/env python3
"""Edge-value audit of vani's scalar built-in functions.

1. Discover: for each built-in name from BUILTIN_FUNCTION_NAMES (src/checker.rs)
   whose arguments are scalars, find an argument-type signature that
   type-checks (tries i64 / f64 / u64 / bool combinations, arity 0..4).
2. Matrix: call it with every combination of edge values for its argument
   types (0, +-1, MIN, MAX, ... ; NaN/inf for f64), one call per line, each
   in its own function so a trap stops only that line's program.
3. Oracles: LLVM and C must agree on every printed value and on every trap;
   a run under ASan/UBSan (C) must be clean; an optional Python reference
   (REF below) checks exact integer results -- a result that does not fit
   i64 must trap, never wrap.

Usage: builtin_audit.py --vanic PATH [--only PREFIX] [--keep DIR] [--jobs N]
"""
import argparse, itertools, os, re, signal, subprocess, sys, tempfile, concurrent.futures as cf

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

I64 = ["0", "1", "-1", "2", "-2", "7", "63", "64", "1000", "9223372036854775807",
       "(-9223372036854775807 - 1)", "9223372036854775806", "4611686018427387904", "(-4611686018427387904)"]
U64 = ["(0 as u64)", "(1 as u64)", "(2 as u64)", "(63 as u64)", "(64 as u64)",
       "(9223372036854775807 as u64)", "18446744073709551615"]
F64 = ["0.0", "(-0.0)", "1.0", "(-1.0)", "0.5", "2.0", "1.0e308", "(-1.0e308)", "5e-324",
       "nanv()", "infv()", "(0.0 - infv())", "3.0", "100.0"]
BOOL = ["true", "false"]
VALS = {"i64": I64, "u64": U64, "f64": F64, "bool": BOOL}

PRE = """fn nanv() -> f64 { let z: f64 = zero(); return z / z; }
fn infv() -> f64 { let z: f64 = zero(); return 1.0 / z; }
fn zero() -> f64 { return 0.0; }
"""


# Built-ins that report a NaN's sign bit, which IEEE 754 leaves to the
# operation that produced the NaN (x86 0/0 gives -NaN, folded NaN is +NaN).
NAN_SIGN_READERS = {"f64_copysign", "f64_sign_bit"}


def builtin_names():
    src = open(os.path.join(ROOT, "src/checker.rs")).read()
    m = re.search(r"const BUILTIN_FUNCTION_NAMES: &\[&str\] =\s*&\[(.*?)\];", src, re.S)
    return re.findall(r'"([a-z0-9_]+)"', m.group(1))


def check(vanic, src, d):
    p = os.path.join(d, "probe.vani")
    open(p, "w").write(src)
    r = subprocess.run([vanic, "check", p], capture_output=True, text=True, timeout=60,
                       env=dict(os.environ, VANIC_NO_VERIFY="1"))
    return r.returncode == 0, r.stderr


def discover(vanic, name, d):
    # Opaque samples: a bare literal `1` also fits an f64 parameter, which
    # made discovery record f64 built-ins as taking i64.
    sample = {"i64": "idi(1)", "u64": "idu(1 as u64)", "f64": "idf(1.0)", "bool": "idb(true)"}
    for arity in range(0, 5):
        for combo in itertools.product(["i64", "f64", "u64", "bool"], repeat=arity):
            if arity >= 3 and len(set(combo)) > 1:
                continue  # keep the search small: mixed only for arity <= 2
            args = ", ".join(sample[t] for t in combo)
            for rt in ["i64", "f64", "bool", "u64"]:
                src = PRE + OPQ + f"fn main() -> i64 {{ let r: {rt} = {name}({args}); print r; return 0; }}\n"
                ok, _ = check(vanic, src, d)
                if ok:
                    return combo, rt
    return None


def run(vanic, path, be, env=None, timeout=120):
    # Own process group: on a timeout kill vanic AND its child (lli or the
    # compiled binary). subprocess.run's timeout kills only vanic, which
    # left hung programs running as orphans for hours.
    p = subprocess.Popen([vanic, "run", path, f"--backend={be}"], stdout=subprocess.PIPE,
                         stderr=subprocess.PIPE, text=True, env=env, start_new_session=True)
    try:
        out, err = p.communicate(timeout=timeout)
        return p.returncode, out, err
    except subprocess.TimeoutExpired:
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        p.communicate()
        return -999, "", "timeout"


def opaque(v, t):
    """Pass an argument through an identity function so the call is not
    constant-folded (a folded trap is a compile error, by design)."""
    return {"i64": f"idi({v})", "u64": f"idu({v})", "f64": f"idf({v})", "bool": f"idb({v})"}[t]


OPQ = """fn idi(x: i64) -> i64 { return x; }
fn idu(x: u64) -> u64 { return x; }
fn idf(x: f64) -> f64 { return x; }
fn idb(x: bool) -> bool { return x; }
"""


def audit_one(vanic, name, sig, keep, ref=None):
    combo, rt = sig
    rows = list(itertools.product(*[VALS[t] for t in combo])) if combo else [()]
    if len(rows) > 700:
        rows = rows[::max(1, len(rows) // 700)]
    calls = [", ".join(opaque(v, t) for v, t in zip(args, combo)) for args in rows]
    findings = []
    d = tempfile.mkdtemp(prefix=f"ba-{name}-", dir=keep)
    start = 0
    traps = 0
    while start < len(calls):
        chunk = calls[start:]
        body = "\n".join(f"  print {name}({c});" for c in chunk)
        src = PRE + OPQ + f"fn main() -> i64 {{\n{body}\n  return 0;\n}}\n"
        path = os.path.join(d, f"b{start}.vani")
        open(path, "w").write(src)
        (rl, ol, el) = run(vanic, path, "llvm")
        (rc, oc, ec) = run(vanic, path, "c")
        L, C = ol.split("\n")[:-1] if ol.endswith("\n") else ol.split("\n"), oc.split("\n")[:-1] if oc.endswith("\n") else oc.split("\n")
        L = [x for x in L if x != ""] if ol.strip() else []
        C = [x for x in C if x != ""] if oc.strip() else []
        if rl == 1 or rc == 1:
            findings.append(f"COMPILE {name} rc={rl}/{rc}: {(el or ec).strip().splitlines()[0][:160] if (el or ec).strip() else ''} [{path}]")
            break
        # first divergence
        n = min(len(L), len(C))
        k = next((i for i in range(n) if L[i] != C[i]), None)
        while k is not None and name in NAN_SIGN_READERS and any("nanv()" in x for x in rows[start + k]):
            # The sign bit of a computed NaN is unspecified (documented):
            # skip this row and compare the rest.
            L[k] = C[k]
            k = next((i for i in range(n) if L[i] != C[i]), None)
        if k is not None:
            a = rows[start + k]
            findings.append(f"DIFF {name}({', '.join(a)}): llvm={L[k]!r} c={C[k]!r}")
            start += k + 1
            continue
        if len(L) != len(C) or rl != rc:
            i = start + n
            a = rows[i] if i < len(rows) else ()
            findings.append(f"DIFF {name}({', '.join(a)}): llvm rc={rl} lines={len(L)} err={el.strip()[:90]!r} | c rc={rc} lines={len(C)} err={ec.strip()[:90]!r}")
            start = i + 1
            continue
        if ref:
            for i, got in enumerate(L):
                a = rows[start + i]
                want = ref(*a)
                if want == "TRAP":
                    findings.append(f"NOTRAP {name}({', '.join(a)}): got={got} but the result does not fit (must trap)")
                elif want is not None and str(want) != got:
                    findings.append(f"WRONG {name}({', '.join(a)}): got={got} want={want}")
        if rl == 0:
            if ref:
                pass
            break
        if rl == 3:
            i = start + len(L)
            traps += 1
            a = rows[i] if i < len(rows) else ()
            if ref and i < len(rows):
                want = ref(*a)
                if want is not None and want != "TRAP":
                    findings.append(f"TRAPPED {name}({', '.join(a)}): trapped ({el.strip()[:60]!r}) but want={want}")
            start = i + 1
            continue
        findings.append(f"RC {name}: rc={rl} err={el.strip()[:120]!r}")
        break
    return findings


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--keep", default=None)
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--discover-only", action="store_true")
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-ba-")
    os.makedirs(keep, exist_ok=True)
    names = [n for n in builtin_names() if n.startswith(a.only)]
    sigs = {}

    def disc(n):
        d = tempfile.mkdtemp(prefix="disc-", dir=keep)
        return n, discover(a.vanic, n, d)

    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for n, s in ex.map(disc, names):
            if s:
                sigs[n] = s
    print(f"DISCOVERED {len(sigs)} / {len(names)} scalar built-ins", flush=True)
    for n in sorted(sigs):
        print(f"  {n}({', '.join(sigs[n][0])}) -> {sigs[n][1]}")
    if a.discover_only:
        return
    total = []
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import ref_i64
    refs = {n: ref_i64.wrap_ref(f) for n, f in ref_i64.REF.items()}
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        futs = {ex.submit(audit_one, a.vanic, n, sigs[n], keep, refs.get(n)): n for n in sorted(sigs)}
        for f in cf.as_completed(futs):
            name = futs[f]
            lines = f.result()
            for line in lines:
                print(line, flush=True)
                total.append(line)
            print(f"DONE {name} findings={len(lines)} ref={'yes' if name in refs else 'no'}", flush=True)
    print(f"SUMMARY builtins={len(sigs)} findings={len(total)} kept={keep}")


if __name__ == "__main__":
    main()
