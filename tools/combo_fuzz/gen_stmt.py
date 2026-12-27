#!/usr/bin/env python3
"""Statement-level feature-combination fuzzer with an exact oracle.

Random programs over a vani subset are built as a small AST, rendered to
vani source, and also executed by a Python interpreter with vani's
semantics (checked i64 arithmetic, bounds-checked indexing, pop on an empty
Vec traps; every trap is exit code 3). Features combined:

  i64 locals; a fixed array [i64; 4]; a Vec<i64>; a struct with an array
  field (`s.a[i] = v`); `for` (to / downto, step), `while`, `break`,
  `continue`; if / else; helper calls by value and by `ref`; a Copy-capture
  closure called directly and through a higher-order function.

The program must print exactly what the interpreter printed and exit 0, or
trap (exit 3) after the same output. Runs on the LLVM and C backends.

Usage: gen_stmt.py --vanic PATH --count N [--seed S] [--keep DIR]
"""
import argparse, os, random, subprocess, sys, tempfile

LO, HI = -(1 << 63), (1 << 63) - 1


class Trap(Exception):
    pass


class Brk(Exception):
    pass


class Cont(Exception):
    pass


def chk(v):
    if v < LO or v > HI:
        raise Trap()
    return v


VARS = ["x", "y", "z"]


class G:
    def __init__(self, r):
        self.r = r
        self.loop_depth = 0
        self.uid = 0

    def small(self):
        return self.r.choice([0, 1, 2, 3, 4, 5, -1, -2, 7, 10, 100])

    def idx_expr(self):
        # mostly in range 0..3, sometimes out of range
        r = self.r
        k = r.random()
        if k < 0.75:
            return ("lit", r.randint(0, 3))
        if k < 0.85:
            return ("id", r.choice([4, 5, -1]))   # runtime value: checked at run time
        return ("mod", self.expr(1), 4)   # ((e % 4) + 4) % 4 style -> in range

    def expr(self, d):
        r = self.r
        if d <= 0 or r.random() < 0.3:
            k = r.random()
            if k < 0.4:
                return ("lit", self.small())
            if k < 0.75:
                return ("var", r.choice(VARS))
            if k < 0.85:
                return ("arr", self.idx_expr())
            if k < 0.92:
                return ("sfield", self.idx_expr())
            return ("vlen",)
        k = r.random()
        if k < 0.55:
            return ("bin", r.choice(["+", "-", "*", "/", "%"]), self.expr(d - 1), self.expr(d - 1))
        if k < 0.70:
            return ("call_add", self.expr(d - 1), self.expr(d - 1))
        if k < 0.80:
            return ("call_sum",)            # helper over `ref` array
        if k < 0.84:
            return ("clos", self.expr(d - 1))
        if k < 0.87:
            c = r.random()
            if c < 0.5:
                return ("shape", "re", self.expr(d - 1), self.expr(d - 1))
            if c < 0.8:
                return ("shape", "sq", self.expr(d - 1))
            return ("shape", "nil")
        if k < 0.89:
            return ("opt", self.expr(d - 1))
        if k < 0.91:
            return ("u8x", self.expr(d - 1), self.expr(d - 1))
        if k < 0.92:
            return ("bcast", ("cmp", r.choice(["<", ">", "==", "!="]), self.expr(d - 1), self.expr(d - 1)))
        return ("ifx", ("cmp", r.choice(["<", ">", "==", "!="]), self.expr(d - 1), self.expr(d - 1)),
                self.expr(d - 1), self.expr(d - 1))

    def stmt(self, d):
        r = self.r
        k = r.random()
        if k < 0.22:
            return ("assign", r.choice(VARS), self.expr(2))
        if k < 0.32:
            return ("arrset", self.idx_expr(), self.expr(2))
        if k < 0.40:
            return ("sset", self.idx_expr(), self.expr(2))
        if k < 0.50:
            return ("push", self.expr(2))
        if k < 0.55:
            return ("pop", r.choice(VARS))
        if k < 0.65:
            return ("print", self.expr(2))
        if k < 0.75 and d > 0:
            return ("if", ("cmp", r.choice(["<", ">", "==", "!="]), self.expr(1), self.expr(1)),
                    self.block(d - 1), self.block(d - 1) if r.random() < 0.5 else [])
        if k < 0.85 and d > 0:
            lo, hi = r.randint(-2, 3), r.randint(-2, 6)
            step = r.choice([1, 1, 2, 3])
            down = r.random() < 0.25
            self.loop_depth += 1
            body = self.block(d - 1)
            self.loop_depth -= 1
            self.uid += 1
            return ("for", f"i{self.uid}", lo, hi, step, down, body)
        if k < 0.92 and d > 0:
            self.uid += 1
            self.loop_depth += 1
            body = self.block(d - 1)
            self.loop_depth -= 1
            return ("while", f"w{self.uid}", r.randint(0, 5), body)
        if self.loop_depth > 0 and k < 0.96:
            return ("break",) if r.random() < 0.5 else ("cont",)
        return ("print", self.expr(1))

    def block(self, d):
        out = []
        for _ in range(self.r.randint(1, 4)):
            st = self.stmt(d)
            out.append(st)
            if st[0] in ("break", "cont"):
                break   # code after break/continue is a compile error by design
            if st[0] == "if" and st[2] and st[3] and st[2][-1][0] in ("break", "cont") and st[3][-1][0] in ("break", "cont"):
                break   # both branches leave the loop: what follows is unreachable
        return out


# ---------------- rendering ----------------
def rx(e):
    t = e[0]
    if t == "lit":
        return f"({e[1]})" if e[1] < 0 else str(e[1])
    if t == "var":
        return e[1]
    if t == "arr":
        return f"a[{ri(e[1])}]"
    if t == "sfield":
        return f"s.a[{ri(e[1])}]"
    if t == "vlen":
        return "(len(v) as i64)"
    if t == "bin":
        rhs = rx(e[3])
        if e[1] in ("/", "%"):
            rhs = f"id({rhs})"   # a literal 0 divisor is a compile error by design
        return f"({rx(e[2])} {e[1]} {rhs})"
    if t == "call_add":
        return f"add({rx(e[1])}, {rx(e[2])})"
    if t == "call_sum":
        return "sum4(ref a)"
    if t == "clos":
        return f"apply(k, {rx(e[1])})"
    if t == "ifx":
        return f"(if {rx(e[1])} {{ {rx(e[2])} }} else {{ {rx(e[3])} }})"
    if t == "cmp":
        return f"({rx(e[2])} {e[1]} {rx(e[3])})"
    if t == "mod":
        return f"((({rx(e[1])} % 4) + 4) % 4)"
    if t == "id":
        return f"id({e[1]})" if e[1] >= 0 else f"id(0 - {-e[1]})"
    if t == "shape":
        if e[1] == "re":
            return f"area(Sh.Re({rx(e[2])}, {rx(e[3])}))"
        if e[1] == "sq":
            return f"area(Sh.Sq({rx(e[2])}))"
        return "area(Sh.Nil)"
    if t == "opt":
        return f"option_unwrap_or(half({rx(e[1])}), -1)"
    if t == "u8x":
        return f"((~(({rx(e[1])}) as u8) ^ (({rx(e[2])}) as u8)) as i64)"
    if t == "bcast":
        return f"({rx(e[1])} as i64)"
    raise ValueError(t)


def ri(e):
    # index expressions are i64 values; cast to u64 only when non-negative
    # literal; otherwise index with an i64 (vani accepts signed indices)
    return rx(e)


def rs(s, ind):
    p = "  " * ind
    t = s[0]
    if t == "assign":
        return [f"{p}{s[1]} = {rx(s[2])};"]
    if t == "arrset":
        return [f"{p}a[{ri(s[1])}] = {rx(s[2])};"]
    if t == "sset":
        return [f"{p}s.a[{ri(s[1])}] = {rx(s[2])};"]
    if t == "push":
        return [f"{p}v.push({rx(s[1])});"]
    if t == "pop":
        return [f"{p}{s[1]} = v.pop();"]
    if t == "print":
        return [f"{p}print {rx(s[1])};"]
    if t == "break":
        return [f"{p}break;"]
    if t == "cont":
        return [f"{p}continue;"]
    if t == "if":
        out = [f"{p}if {rx(s[1])} {{"]
        for b in s[2]:
            out += rs(b, ind + 1)
        if s[3]:
            out.append(f"{p}}} else {{")
            for b in s[3]:
                out += rs(b, ind + 1)
        out.append(f"{p}}}")
        return out
    if t == "for":
        _, v, lo, hi, step, down, body = s
        kw = "downto" if down else "to"
        a, b = (hi, lo) if down else (lo, hi)
        st = f" step {step}" if step != 1 else ""
        out = [f"{p}for {v} from {a} {kw} {b}{st} {{", f"{p}  x = x + {v};"]
        for bb in body:
            out += rs(bb, ind + 1)
        out.append(f"{p}}}")
        return out
    if t == "while":
        _, v, n, body = s
        out = [f"{p}let {v}: i64 = 0;", f"{p}while {v} < {n} {{", f"{p}  {v} = {v} + 1;"]
        for bb in body:
            out += rs(bb, ind + 1)
        out.append(f"{p}}}")
        return out
    raise ValueError(t)


PRELUDE = """struct S { a: [i64; 4], n: i64 }
fn add(p: i64, q: i64) -> i64 { return p + q; }
fn id(p: i64) -> i64 { return p; }
fn sum4(r: ref [i64; 4]) -> i64 { return r[0] + r[1] + r[2] + r[3]; }
fn apply(f: Closure(i64) -> i64, q: i64) -> i64 { return f(q); }
enum Sh { Re(i64, i64), Sq(i64), Nil }
fn area(s: Sh) -> i64 { return match s { Sh.Re(w, h) if w == h then w * 2, Sh.Re(a, b) then a * b, Sh.Sq(x) then x * x, Sh.Nil then 0 }; }
fn half(q: i64) -> Option<i64> { if q % 2 == 0 { return Option.Some(q / 2); } return Option.None; }
"""


def render(prog, kval):
    lines = [PRELUDE, "fn main() -> i64 {",
             "  let x: i64 = 1; let y: i64 = 2; let z: i64 = 3;",
             "  let a: [i64; 4] = [1, 2, 3, 4];",
             "  let s: S = S { a: [5, 6, 7, 8], n: 0 };",
             "  let v: Vec<i64> = vec(10, 20);",
             f"  let kk: i64 = {kval};",
             "  let k = fn(q: i64) -> i64 { return q * 2 + kk; };"]
    for st in prog:
        lines += rs(st, 1)
    lines.append("  return 0;\n}")
    return "\n".join(lines) + "\n"


# ---------------- interpreter ----------------
class St:
    def __init__(self, kval):
        self.env = {"x": 1, "y": 2, "z": 3}
        self.a = [1, 2, 3, 4]
        self.sa = [5, 6, 7, 8]
        self.v = [10, 20]
        self.kk = kval
        self.out = []


def idx(st, e, n):
    i = ex(st, e)
    if i < 0 or i >= n:
        raise Trap()
    return i


def ex(st, e):
    t = e[0]
    if t == "lit":
        return e[1]
    if t == "var":
        return st.env[e[1]]
    if t == "arr":
        return st.a[idx(st, e[1], 4)]
    if t == "sfield":
        return st.sa[idx(st, e[1], 4)]
    if t == "vlen":
        return len(st.v)
    if t == "bin":
        a = ex(st, e[2]); b = ex(st, e[3]); op = e[1]
        if op == "+": return chk(a + b)
        if op == "-": return chk(a - b)
        if op == "*": return chk(a * b)
        if b == 0: raise Trap()
        q = abs(a) // abs(b)
        if (a < 0) != (b < 0): q = -q
        if op == "/": return chk(q)
        if a == LO and b == -1: raise Trap()
        return a - q * b
    if t == "call_add":
        a = ex(st, e[1]); b = ex(st, e[2]); return chk(a + b)
    if t == "call_sum":
        s = 0
        for x in st.a:
            s = chk(s + x)
        return s
    if t == "clos":
        q = ex(st, e[1]); return chk(chk(q * 2) + st.kk)
    if t == "ifx":
        return ex(st, e[2]) if ex(st, e[1]) else ex(st, e[3])
    if t == "cmp":
        a = ex(st, e[2]); b = ex(st, e[3])
        return {"<": a < b, ">": a > b, "==": a == b, "!=": a != b}[e[1]]
    if t == "id":
        return e[1]
    if t == "shape":
        if e[1] == "re":
            a = ex(st, e[2]); b = ex(st, e[3])
            return chk(a * 2) if a == b else chk(a * b)
        if e[1] == "sq":
            x = ex(st, e[2]); return chk(x * x)
        return 0
    if t == "opt":
        q = ex(st, e[1])
        return q // 2 if q % 2 == 0 else -1
    if t == "u8x":
        a = ex(st, e[1]) & 0xFF; b = ex(st, e[2]) & 0xFF
        return ((~a) & 0xFF) ^ b
    if t == "bcast":
        return 1 if ex(st, e[1]) else 0
    if t == "mod":
        a = ex(st, e[1])
        r1 = a % 4 if a >= 0 else -((-a) % 4)   # vani % truncates
        return ((r1 + 4) % 4)
    raise ValueError(t)


def run_block(st, b):
    for s in b:
        run_stmt(st, s)


def run_stmt(st, s):
    t = s[0]
    if t == "assign":
        st.env[s[1]] = ex(st, s[2])
    elif t == "arrset":
        i = idx(st, s[1], 4); st.a[i] = ex(st, s[2])
    elif t == "sset":
        # value and index evaluated value-first (the desugaring)
        val = ex(st, s[2]); i = idx(st, s[1], 4); st.sa[i] = val
    elif t == "push":
        st.v.append(ex(st, s[1]))
    elif t == "pop":
        if not st.v: raise Trap()
        st.env[s[1]] = st.v.pop()
    elif t == "print":
        st.out.append(str(ex(st, s[1])))
    elif t == "break":
        raise Brk()
    elif t == "cont":
        raise Cont()
    elif t == "if":
        if ex(st, s[1]): run_block(st, s[2])
        else: run_block(st, s[3])
    elif t == "for":
        _, v, lo, hi, step, down, body = s
        i = hi if down else lo
        while (i > lo) if down else (i < hi):
            st.env["x"] = chk(st.env["x"] + i)
            try:
                run_block(st, body)
            except Brk:
                break
            except Cont:
                pass
            i = i - step if down else i + step
    elif t == "while":
        _, v, n, body = s
        c = 0
        while c < n:
            c += 1
            try:
                run_block(st, body)
            except Brk:
                break
            except Cont:
                pass


def run(vanic, path, be):
    try:
        p = subprocess.run([vanic, "run", path, f"--backend={be}"], capture_output=True, text=True, timeout=120)
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        return -999, "", "timeout"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--count", type=int, default=50)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--keep", default=None)
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-stmt-")
    os.makedirs(keep, exist_ok=True)
    bad = comp = 0
    for k in range(a.count):
        r = random.Random(a.seed * 7919 + k)
        g = G(r)
        prog = g.block(3) + g.block(2)
        kval = r.choice([0, 1, 5, -3])
        st = St(kval)
        trapped = False
        try:
            run_block(st, prog)
        except Trap:
            trapped = True
        src = render(prog, kval)
        path = os.path.join(keep, f"s{a.seed}_{k}.vani")
        open(path, "w").write(src)
        failed = False
        for be in ("llvm", "c"):
            rc, out, err = run(a.vanic, path, be)
            want_rc = 3 if trapped else 0
            if rc != want_rc or out.split() != st.out:
                failed = True
                if rc == 1 and "error" in err:
                    comp += 1
                    print(f"COMPILE {path} {be}: {[l for l in err.splitlines() if 'error' in l][:1]}")
                else:
                    bad += 1
                    print(f"MISMATCH {path} {be}: rc={rc} want={want_rc} got={out.split()[:10]} want={st.out[:10]} err={err.strip()[:150]}")
                break
        if not failed:
            os.remove(path)
    print(f"SUMMARY count={a.count} mismatch={bad} compile_error={comp} kept={keep}")
    sys.exit(1 if bad or comp else 0)


if __name__ == "__main__":
    main()
