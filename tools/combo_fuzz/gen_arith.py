#!/usr/bin/env python3
"""Typed integer-expression fuzzer with an exact oracle.

Generates random vani programs whose body is a set of typed integer
expressions (all eight widths; + - * / % << >> & | ^ ~, casts, comparisons,
if-expressions). A Python reference evaluator implements vani's checked
semantics: + - * overflow, / % by zero or MIN/-1, and an out-of-range shift
trap (exit 3); `as` casts between integer types wrap; ~ flips every bit.

Each expression is computed twice:
  * from literal operands (exercises compile-time constant folding), and
  * from the same values passed through function parameters (runtime).
Both must print the oracle's value, or both must trap at the first
trapping expression. Programs run on the LLVM and C backends.

Usage: gen_arith.py --vanic PATH --count N [--seed S] [--keep DIR]
Prints one line per mismatch and a summary; exit 1 if any mismatch.
"""
import argparse, os, random, subprocess, sys, tempfile

TYPES = {
    "i8": (8, True), "i16": (16, True), "i32": (32, True), "i64": (64, True),
    "u8": (8, False), "u16": (16, False), "u32": (32, False), "u64": (64, False),
}


class Trap(Exception):
    pass


def rng_of(t):
    bits, signed = TYPES[t]
    return (-(1 << (bits - 1)), (1 << (bits - 1)) - 1) if signed else (0, (1 << bits) - 1)


def wrap(v, t):
    bits, signed = TYPES[t]
    v &= (1 << bits) - 1
    if signed and v >= 1 << (bits - 1):
        v -= 1 << bits
    return v


def check(v, t):
    lo, hi = rng_of(t)
    if v < lo or v > hi:
        raise Trap()
    return v


def interesting(t, r):
    lo, hi = rng_of(t)
    pool = [0, 1, 2, 3, 7, lo, hi, hi - 1, lo + 1, hi // 2, (hi + 1) // 2]
    if lo < 0:
        pool += [-1, -2, -3, -7]
    if r.random() < 0.6:
        return r.choice(pool)
    return r.randint(lo, hi)


class E:
    """Expression node: kind, type, children, value(s)."""

    def __init__(self, kind, ty, kids=(), val=None, op=None):
        self.kind, self.ty, self.kids, self.val, self.op = kind, ty, list(kids), val, op


def gen(t, depth, r, leaves):
    if depth <= 0 or r.random() < 0.25:
        v = interesting(t, r)
        leaves.append((t, v))
        return E("leaf", t, val=v)
    k = r.random()
    if k < 0.55:
        op = r.choice(["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>"])
        if op in ("<<", ">>"):
            bits, _ = TYPES[t]
            # shift amount: mostly in range, sometimes out of range
            amt_t = t
            a = gen(t, depth - 1, r, leaves)
            if r.random() < 0.85:
                sv = r.randint(0, bits - 1)
            else:
                sv = r.choice([bits, bits + 1, -1]) if TYPES[t][1] else r.choice([bits, bits + 3])
                lo, hi = rng_of(t)
                if sv < lo or sv > hi:
                    sv = bits
            leaves.append((amt_t, sv))
            b = E("leaf", amt_t, val=sv)
            return E("bin", t, [a, b], op=op)
        return E("bin", t, [gen(t, depth - 1, r, leaves), gen(t, depth - 1, r, leaves)], op=op)
    if k < 0.65:
        return E("not", t, [gen(t, depth - 1, r, leaves)])
    if k < 0.70 and TYPES[t][1]:
        return E("neg", t, [gen(t, depth - 1, r, leaves)])
    if k < 0.85:
        src = r.choice(list(TYPES))
        return E("cast", t, [gen(src, depth - 1, r, leaves)])
    # if-expression on a comparison
    ct = r.choice(list(TYPES))
    cmpop = r.choice(["<", "<=", ">", ">=", "==", "!="])
    c = E("cmp", "bool", [gen(ct, depth - 1, r, leaves), gen(ct, depth - 1, r, leaves)], op=cmpop)
    return E("if", t, [c, gen(t, depth - 1, r, leaves), gen(t, depth - 1, r, leaves)])


def ev(e):
    """Evaluate with vani semantics; raise Trap on a trap. Left-to-right."""
    t = e.ty
    if e.kind == "leaf":
        return e.val
    if e.kind == "not":
        return wrap(~ev(e.kids[0]), t)
    if e.kind == "neg":
        return check(-ev(e.kids[0]), t)
    if e.kind == "cast":
        return wrap(ev(e.kids[0]), t)
    if e.kind == "cmp":
        a, b = ev(e.kids[0]), ev(e.kids[1])
        return {"<": a < b, "<=": a <= b, ">": a > b, ">=": a >= b, "==": a == b, "!=": a != b}[e.op]
    if e.kind == "if":
        c = ev(e.kids[0])
        return ev(e.kids[1]) if c else ev(e.kids[2])
    a = ev(e.kids[0])
    b = ev(e.kids[1])
    op = e.op
    bits, signed = TYPES[t]
    if op == "+":
        return check(a + b, t)
    if op == "-":
        return check(a - b, t)
    if op == "*":
        return check(a * b, t)
    if op in ("/", "%"):
        if b == 0:
            raise Trap()
        q = abs(a) // abs(b)
        if (a < 0) != (b < 0):
            q = -q
        if op == "/":
            return check(q, t)
        if signed and a == rng_of(t)[0] and b == -1:
            raise Trap()  # MIN % -1 traps in vani (C UB)
        return a - q * b
    if op in ("<<", ">>"):
        if b < 0 or b >= bits:
            raise Trap()
        if op == "<<":
            return wrap(a << b, t)
        return a >> b  # arithmetic for signed (Python), logical for unsigned (a >= 0)
    if op == "&":
        return wrap(a & b, t)
    if op == "|":
        return wrap(a | b, t)
    if op == "^":
        return wrap(a ^ b, t)
    raise ValueError(op)


def folds_cleanly(e):
    """The checker folds every literal subexpression, taken branch or not
    (like Rust's arithmetic_overflow lint), so a literal-only expression is
    rejected at compile time if ANY subexpression traps."""
    try:
        ev(e)
    except Trap:
        return False
    return all(folds_cleanly(k) for k in e.kids)


def lit(v, t):
    # A typed literal: negative values as (0 - n) is a runtime op; use a cast
    # of an i64 literal instead so the literal is exact for every width.
    lo, hi = rng_of(t)
    if t == "i64" and v == lo:
        return "(-9223372036854775807 - 1)"
    if t == "u64" and v > (1 << 63) - 1:
        return f"({v} as u64)" if False else str(v)
    if v < 0:
        return f"((-{-v}) as {t})" if v != -(1 << 63) else "(-9223372036854775807 - 1)"
    # Always typed: a bare i64 literal is an exact "flexible" integer, so
    # `4611686018427387903 << 2` is (by design) a compile error rather than
    # the wrapped runtime value the oracle expects.
    return f"({v} as {t})"


def render(e, mode, names):
    """mode 'lit': literal leaves; 'param': leaves read from parameters."""
    if e.kind == "leaf":
        if mode == "lit":
            return lit(e.val, e.ty)
        return names.pop(0)
    if e.kind == "not":
        return f"(~{render(e.kids[0], mode, names)})"
    if e.kind == "neg":
        return f"(-{render(e.kids[0], mode, names)})"
    if e.kind == "cast":
        return f"({render(e.kids[0], mode, names)} as {e.ty})"
    if e.kind == "cmp":
        a = render(e.kids[0], mode, names)
        b = render(e.kids[1], mode, names)
        return f"({a} {e.op} {b})"
    if e.kind == "if":
        c = render(e.kids[0], mode, names)
        a = render(e.kids[1], mode, names)
        b = render(e.kids[2], mode, names)
        return f"(if {c} {{ {a} }} else {{ {b} }})"
    a = render(e.kids[0], mode, names)
    b = render(e.kids[1], mode, names)
    return f"({a} {e.op} {b})"


def program(r, n_exprs):
    fns, calls, expect = [], [], []
    trapped = False
    for i in range(n_exprs):
        t = r.choice(list(TYPES))
        leaves = []
        e = gen(t, r.randint(1, 4), r, leaves)
        try:
            v = ev(e)
            res = ("val", v)
        except Trap:
            res = ("trap", None)
        params = [f"p{j}: {lt}" for j, (lt, _) in enumerate(leaves)]
        names = [f"p{j}" for j in range(len(leaves))]
        body_param = render(e, "param", list(names))
        body_lit = render(e, "lit", [])
        fns.append(f"fn r{i}({', '.join(params)}) -> {t} {{ return {body_param}; }}")
        # A literal-only expression that always traps is a compile error by
        # design, so only the non-trapping ones get a constant-folded twin.
        lit_ok = res[0] == "val" and folds_cleanly(e)
        if lit_ok:
            fns.append(f"fn c{i}() -> {t} {{ return {body_lit}; }}")
        args = ", ".join(lit(v, lt) for lt, v in leaves)
        if not trapped:
            calls.append(f"  print r{i}({args});")
            if res[0] == "trap":
                trapped = True
            else:
                expect.append(str(res[1]))
                if lit_ok:
                    calls.append(f"  print c{i}();")
                    expect.append(str(res[1]))
    src = "\n".join(fns) + "\nfn main() -> i64 {\n" + "\n".join(calls) + "\n  return 0;\n}\n"
    return src, expect, trapped


def run(vanic, path, backend):
    # shared runner: kills the whole process group on a timeout
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from builtin_audit import run as _run
    return _run(vanic, path, backend)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--count", type=int, default=50)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--exprs", type=int, default=6)
    ap.add_argument("--keep", default=None)
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-arith-")
    os.makedirs(keep, exist_ok=True)
    bad = 0
    compile_err = 0
    for k in range(a.count):
        r = random.Random(a.seed * 100003 + k)
        src, expect, trapped = program(r, a.exprs)
        path = os.path.join(keep, f"a{a.seed}_{k}.vani")
        open(path, "w").write(src)
        for be in ("llvm", "c"):
            rc, out, err = run(a.vanic, path, be)
            got = out.split()
            ok_rc = 3 if trapped else 0
            if rc != ok_rc or got != expect:
                if "error:" in err and rc == 1:
                    compile_err += 1
                    print(f"COMPILE {path} {be}: {err.strip().splitlines()[0][:200]}")
                else:
                    bad += 1
                    print(f"MISMATCH {path} {be}: rc={rc} want_rc={ok_rc} got={got[:8]} want={expect[:8]} err={err.strip()[:160]}")
                break
        else:
            os.remove(path)
    print(f"SUMMARY count={a.count} mismatch={bad} compile_error={compile_err} kept={keep}")
    sys.exit(1 if bad or compile_err else 0)


if __name__ == "__main__":
    main()
