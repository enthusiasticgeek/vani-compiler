#!/usr/bin/env python3
"""Feature-combination fuzzer (2026-12-31).

Each program joins several templates; each template mixes features that
interact through ownership, drops and borrows (mixed-payload enums, Box
chains, Vec<Vec<..>>, Vec<dyn>, HashMap values, tuples, closures, try,
while let, statement match with early returns, nested index assignment,
clone, saturating/wrapping arithmetic). Random knobs pick sizes, values,
access paths (ref / Box / clone / move), early exits and replacements.

Checks: both backends compile and print the same thing; with --sanitize,
the C output also runs under ASan+UBSan and the LLVM binary under valgrind.

  python3 tools/combo_fuzz/feature_combo.py --vanic target/exp2/release/vanic --count 200
"""
import argparse, os, random, subprocess, sys, tempfile, concurrent.futures as cf
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from builtin_audit import run  # noqa: E402


def t_mixed_enum(r, k):
    n = r.randint(2, 6)
    vals = []
    for i in range(n):
        c = r.randrange(4)
        vals.append([f"E{k}.S(\"s{i}\" + \"{'x' * r.randint(0, 3)}\")", f"E{k}.N({r.randint(-50, 50)})",
                     f"E{k}.V(vec({', '.join(str(r.randint(0, 9)) for _ in range(r.randint(1, 4)))}))",
                     f"E{k}.P({r.randint(0, 9)}, \"t{i}\" + \"\")"][c])
    early = r.random() < 0.5
    stop = r.randint(0, 60)
    replace = r.randrange(n)
    via_clone = r.random() < 0.5
    src = f"""enum E{k} {{ S(OwnedStr), N(i64), V(Vec<i64>), P(i64, OwnedStr) }}
fn w{k}(e: ref E{k}) -> i64 {{
  match e {{
    E{k}.S(s) then {{ return len(s) as i64; }}
    E{k}.N(v) then {{ {"if v > " + str(stop) + " { return 0 - 1; }" if early else ""} return v; }}
    E{k}.V(v) then {{ return vec_sum(ref v); }}
    E{k}.P(a, t) then {{ return a * 10 + (len(t) as i64); }}
  }}
}}
fn run{k}() -> i64 {{
  let xs: Vec<E{k}> = vec({', '.join(vals)});
  xs[{replace}] = E{k}.V(vec({r.randint(0, 9)}, {r.randint(0, 9)}));
  let ys = {"clone(xs)" if via_clone else "xs"};
  let t: i64 = 0;
  for e in ref ys {{ t = t + w{k}(ref e); }}
  return t;
}}
"""
    return src, f"run{k}()"


def t_box_list(r, k):
    vals = [r.randint(0, 20) for _ in range(r.randint(1, 6))]
    chain = f"L{k}.End"
    for v in reversed(vals):
        chain = f"L{k}.Node({v}, box({chain}))"
    cut = r.random() < 0.5
    src = f"""enum L{k} {{ End, Node(i64, Box<L{k}>) }}
fn sum{k}(l: ref L{k}) -> i64 {{
  match l {{ L{k}.End then {{ return 0; }} L{k}.Node(v, rest) then {{ return v + sum{k}(rest); }} }}
}}
fn len{k}(l: ref L{k}) -> i64 {{
  if let L{k}.Node(v, rest) = l {{ return 1 + len{k}(rest); }}
  return 0;
}}
fn run{k}() -> i64 {{
  let a: L{k} = {chain};
  let ls: Vec<L{k}> = vec(a, L{k}.End);
  let c = clone(ls);
  {f"ls[0] = L{k}.End;" if cut else ""}
  return sum{k}(ref c[0]) * 100 + len{k}(ref c[0]) * 10 + sum{k}(ref ls[0]);
}}
"""
    return src, f"run{k}()"


def t_grid(r, k):
    rows, cols = r.randint(1, 4), r.randint(1, 4)
    ops = []
    for _ in range(r.randint(1, 6)):
        i, j = r.randrange(rows), r.randrange(cols)
        ops.append(f"  g[{i}][{j}] = g[{i}][{j}] + {r.randint(1, 9)};")
        ops.append(f"  v[{i}][{j}] = v[{i}][{j}] * 2 + {r.randint(0, 5)};")
    brk = r.randint(0, rows * cols)
    src = f"""fn run{k}() -> i64 {{
  let g: [[i64; {cols}]; {rows}] = [[1; {cols}]; {rows}];
  let v: Vec<Vec<i64>> = vec_with_capacity(0);
  for i from 0 to {rows} {{ let row: Vec<i64> = vec_fill({cols}, i); push(mut ref v, row); }}
{chr(10).join(ops)}
  let t: i64 = 0;
  let c: i64 = 0;
  outer: for i from 0 to {rows} {{
    for j from 0 to {cols} {{
      c = c + 1;
      if c > {brk} {{ break outer; }}
      t = t + g[i][j] + v[i][j];
    }}
  }}
  return t;
}}
"""
    return src, f"run{k}()"


def t_dyn(r, k):
    n = r.randint(1, 5)
    items = []
    for i in range(n):
        if r.random() < 0.5:
            items.append(f"A{k} {{ n: {r.randint(0, 9)} }}")
        else:
            items.append(f"B{k} {{ s: \"b{i}\" + \"{'y' * r.randint(0, 3)}\", k: {r.randint(0, 9)} }}")
    clr = r.random() < 0.4
    src = f"""interface I{k} {{ fn val(self: ref Self) -> i64; }}
struct A{k} {{ n: i64 }}
struct B{k} {{ s: OwnedStr, k: i64 }}
implement I{k} for A{k} {{ fn val(self: ref A{k}) -> i64 {{ return self.n; }} }}
implement I{k} for B{k} {{ fn val(self: ref B{k}) -> i64 {{ return self.k + (len(self.s) as i64); }} }}
fn build{k}() -> Vec<dyn I{k}> {{
  let v: Vec<dyn I{k}> = vec({items[0]});
{chr(10).join(f"  push(mut ref v, {it});" for it in items[1:])}
  return v;
}}
fn run{k}() -> i64 {{
  let v = build{k}();
  let c = clone(v);
  {"clear(mut ref v);" if clr else ""}
  let t: i64 = 0;
  for x in ref c {{ t = t + x.val(); }}
  for x in ref v {{ t = t + x.val() * 100; }}
  return t;
}}
"""
    return src, f"run{k}()"


def t_map(r, k):
    ops = []
    keys = list(range(r.randint(1, 6)))
    for kk in keys:
        ops.append(f"  let _ = hashmap_insert(mut ref m, {kk}, \"v\" + i64_to_str({r.randint(0, 99)}));")
    rm = r.choice(keys)
    src = f"""fn run{k}() -> i64 {{
  let m: HashMap<i64, OwnedStr> = hashmap_new();
{chr(10).join(ops)}
  let _ = hashmap_insert(mut ref m, {keys[0]}, "again" + "");
  let _ = hashmap_remove(mut ref m, {rm});
  let t: i64 = hashmap_len(ref m) as i64;
  for kk from 0 to {len(keys) + 1} {{
    match hashmap_get(ref m, kk) {{ Option.Some(s) then {{ t = t * 3 + (len(s) as i64); }} Option.None then {{ t = t + 1; }} }}
  }}
  return t;
}}
"""
    return src, f"run{k}()"


def t_try(r, k):
    vals = [r.randint(-3, 12) for _ in range(r.randint(1, 6))]
    lim = r.randint(0, 10)
    src = f"""fn chk{k}(x: i64) -> Result<i64, Str> {{
  if x < 0 {{ return Result.Err("neg"); }}
  if x > {lim} {{ return Result.Err("big"); }}
  return Result.Ok(x * 2);
}}
fn all{k}(xs: ref Vec<i64>) -> Result<i64, Str> {{
  let t: i64 = 0;
  for x in ref xs {{ let v = try chk{k}(x); t = t + v; }}
  return Result.Ok(t);
}}
fn run{k}() -> i64 {{
  let xs: Vec<i64> = vec({', '.join(map(str, vals))});
  let errs: Vec<OwnedStr> = vec_with_capacity(0);
  for x in ref xs {{ match chk{k}(x) {{ Result.Ok(v) then {{ }} Result.Err(e) then {{ push(mut ref errs, e + "!"); }} }} }}
  let total: i64 = match all{k}(ref xs) {{ Result.Ok(v) then v, Result.Err(e) then 0 - (len(e) as i64) }};
  return total * 10 + (len(errs) as i64);
}}
"""
    return src, f"run{k}()"


def t_tuple_struct(r, k):
    n = r.randint(1, 4)
    mv = r.random() < 0.5
    src = f"""struct H{k} {{ name: OwnedStr, xs: Vec<i64>, tag: Option<i64> }}
fn mk{k}(i: i64) -> (OwnedStr, Vec<i64>) {{ return ("h" + i64_to_str(i), vec(i, i + 1)); }}
fn run{k}() -> i64 {{
  let hs: Vec<H{k}> = vec_with_capacity(0);
  for i from 0 to {n} {{
    let (nm, v) = mk{k}(i);
    push(mut ref hs, H{k} {{ name: nm, xs: v, tag: Option.Some(i) }});
  }}
  hs[0] = H{k} {{ name: "zz" + "", xs: vec(7), tag: Option.None }};
  let t: i64 = 0;
  for h in ref hs {{ t = t + (len(h.name) as i64) + vec_sum(ref h.xs) + option_unwrap_or(h.tag, 50); }}
  {"let moved = hs; t = t + (len(moved) as i64);" if mv else ""}
  return t;
}}
"""
    return src, f"run{k}()"


def t_whilelet(r, k):
    vals = [r.randint(0, 9) for _ in range(r.randint(0, 6))]
    stop = r.randint(0, 9)
    lit = "vec(" + ", ".join(f"Q{k}.A({v})" if v % 2 else f"Q{k}.B(\"w\" + i64_to_str({v}))" for v in vals) + ")" if vals else "vec_with_capacity(0)"
    src = f"""enum Q{k} {{ A(i64), B(OwnedStr) }}
fn run{k}() -> i64 {{
  let q: Vec<Q{k}> = {lit};
  let t: i64 = 0;
  let steps: i64 = 0;
  while steps < (len(q) as i64) {{
    let i: i64 = steps;
    steps = steps + 1;
    if let Q{k}.A(v) = ref q[i] {{ if v == {stop} {{ break; }} t = t + v; }}
    if let Q{k}.B(s) = ref q[i] {{ t = t + (len(s) as i64) * 10; }}
  }}
  return t * 100 + steps;
}}
"""
    return src, f"run{k}()"


def t_arith(r, k):
    a, b = r.randint(0, 255), r.randint(0, 255)
    c, d = r.randint(-128, 127), r.randint(-128, 127)
    sh = r.randint(0, 7)
    src = f"""fn run{k}() -> i64 {{
  let a: u8 = {a}; let b: u8 = {b};
  let c: i8 = {c}; let d: i8 = {d};
  let m: u32 = 4294967295;
  let x: u32 = m & ~(15 << {sh}) | (3 << {sh});
  return (saturating_add(a, b) as i64) + (wrapping_mul(a, b) as i64) * 3 + (saturating_sub(c, d) as i64) * 7
    + (saturating_mul(c, d) as i64) + ((x >> {sh}) & 15) as i64;
}}
"""
    return src, f"run{k}()"


def t_closures(r, k):
    n = r.randint(1, 5)
    adds = [r.randint(0, 9) for _ in range(n)]
    src = f"""fn mk{k}(a: i64) -> Closure(i64) -> i64 {{ return fn(x: i64) -> i64 {{ return x * 2 + a; }}; }}
fn run{k}() -> i64 {{
  let fs: Vec<Closure(i64) -> i64> = vec_with_capacity(0);
{chr(10).join(f"  push(mut ref fs, mk{k}({a}));" for a in adds)}
  let acc: i64 = {r.randint(0, 5)};
  for f in ref fs {{ acc = f(acc) % 100003; }}
  let pick: i64 = {r.randrange(n)};
  let g = fs[pick];
  return acc + g(1);
}}
"""
    return src, f"run{k}()"


def t_option_box(r, k):
    vals = [r.randint(0, 20) for _ in range(r.randint(1, 5))]
    chain = "Option.None"
    for v in reversed(vals):
        chain = f"Option.Some(box(N{k} {{ v: {v}, name: \"n{v}\" + \"\", next: {chain} }}))"
    src = f"""struct N{k} {{ v: i64, name: OwnedStr, next: Option<Box<N{k}>> }}
fn total{k}(o: ref Option<Box<N{k}>>) -> i64 {{
  match o {{ Option.Some(b) then {{ return b.v + (len(b.name) as i64) + total{k}(ref b.next); }} Option.None then {{ return 0; }} }}
}}
fn run{k}() -> i64 {{
  let head: Option<Box<N{k}>> = {chain};
  let t: i64 = total{k}(ref head);
  {"head = Option.None;" if r.random() < 0.5 else ""}
  return t * 10 + total{k}(ref head);
}}
"""
    return src, f"run{k}()"


def t_map_vec_enum(r, k):
    ops = []
    for i in range(r.randint(1, 5)):
        key = r.randint(0, 3)
        ops.append(f"  add{k}(mut ref m, {key}, {r.randint(0, 9)});")
    src = f"""enum G{k} {{ One(i64), Many(Vec<i64>) }}
fn add{k}(m: mut ref HashMap<i64, Vec<G{k}>>, key: i64, v: i64) {{
  let cur: Vec<G{k}> = vec_with_capacity(0);
  if hashmap_contains_key(m, key) {{
    match hashmap_remove(m, key) {{ Option.Some(old) then {{ cur = clone(old); }} Option.None then {{ }} }}
  }}
  if v % 2 == 0 {{ push(mut ref cur, G{k}.One(v)); }} else {{ push(mut ref cur, G{k}.Many(vec(v, v))); }}
  let _ = hashmap_insert(m, key, cur);
}}
fn run{k}() -> i64 {{
  let m: HashMap<i64, Vec<G{k}>> = hashmap_new();
{chr(10).join(ops)}
  let t: i64 = 0;
  for key from 0 to 4 {{
    match hashmap_get(ref m, key) {{
      Option.Some(gs) then {{ for g in ref gs {{ match g {{ G{k}.One(x) then {{ t = t + x; }} G{k}.Many(xs) then {{ t = t + vec_sum(ref xs) * 3; }} }} }} }}
      Option.None then {{ t = t + 100; }}
    }}
  }}
  return t;
}}
"""
    return src, f"run{k}()"


def t_vec_ops_enum(r, k):
    n = r.randint(2, 6)
    src = f"""enum C{k} {{ A(OwnedStr), B(i64) }}
fn run{k}() -> i64 {{
  let v: Vec<C{k}> = vec_with_capacity(0);
  for i from 0 to {n} {{ if i % 2 == 0 {{ push(mut ref v, C{k}.A("a" + i64_to_str(i))); }} else {{ push(mut ref v, C{k}.B(i)); }} }}
  insert(mut ref v, {r.randint(0, n)}, C{k}.A("ins" + ""));
  let gone = swap_remove(mut ref v, {r.randrange(n)});
  let t: i64 = match gone {{ C{k}.A(s) then len(s) as i64, C{k}.B(x) then x }};
  let p = pop(mut ref v);
  t = t + match p {{ C{k}.A(s) then (len(s) as i64) * 10, C{k}.B(x) then x * 10 }};
  for c in ref v {{ match c {{ C{k}.A(s) then {{ t = t + (len(s) as i64) * 100; }} C{k}.B(x) then {{ t = t + x * 100; }} }} }}
  return t + (len(v) as i64);
}}
"""
    return src, f"run{k}()"


def t_generic(r, k):
    a, b = r.randint(0, 50), r.randint(0, 50)
    src = f"""interface Cmp{k} {{ fn cmp(self: Self, other: Self) -> i64; }}
struct S{k} {{ v: i64 }}
implement Cmp{k} for S{k} {{ fn cmp(self: S{k}, other: S{k}) -> i64 {{ return self.v - other.v; }} }}
fn best{k}<T>(a: T, b: T) -> T where T is Cmp{k} {{ if a.cmp(b) >= 0 {{ return a; }} return b; }}
struct Pair{k}<T> {{ first: T, second: T }}
fn run{k}() -> i64 {{
  let x: S{k} = best{k}(S{k} {{ v: {a} }}, S{k} {{ v: {b} }});
  let p: Pair{k}<i64> = Pair{k} {{ first: {a}, second: {b} }};
  return x.v * 1000 + p.first + p.second;
}}
"""
    return src, f"run{k}()"


def t_tuple_sort(r, k):
    items = [(f"k{r.randint(0, 9)}", r.randint(-9, 9)) for _ in range(r.randint(1, 6))]
    lit = ", ".join(f"(\"{a}\" + \"\", {b})" for a, b in items)
    src = f"""fn by{k}(a: (OwnedStr, i64), b: (OwnedStr, i64)) -> bool {{ return a.1 < b.1; }}
fn run{k}() -> i64 {{
  let v: Vec<(i64, i64)> = vec({", ".join(f"({b}, {len(a)})" for a, b in items)});
  sort_by(mut ref v, fn(a: (i64, i64), b: (i64, i64)) -> bool {{ return a.0 < b.0; }});
  let t: i64 = 0;
  let i: i64 = 1;
  for p in ref v {{ t = t + p.0 * i + p.1; i = i + 1; }}
  return t;
}}
"""
    return src, f"run{k}()"


def t_rec_acc(r, k):
    depth = r.randint(0, 8)
    src = f"""fn walk{k}(n: i64, acc: mut ref Vec<OwnedStr>) -> i64 {{
  if n <= 0 {{ return 0; }}
  push(acc, "d" + i64_to_str(n));
  if n % 3 == 0 {{ return n + walk{k}(n - 2, acc); }}
  return n + walk{k}(n - 1, acc);
}}
fn run{k}() -> i64 {{
  let acc: Vec<OwnedStr> = vec_with_capacity(0);
  let s = walk{k}({depth}, mut ref acc);
  let t: i64 = 0;
  for a in ref acc {{ t = t + (len(a) as i64); }}
  return s * 100 + t;
}}
"""
    return src, f"run{k}()"


def t_field_path(r, k):
    n = r.randint(1, 4)
    i = r.randrange(n)
    src = f"""enum T{k} {{ Nil, Txt(OwnedStr) }}
struct R{k} {{ id: i64, tag: T{k}, s: OwnedStr }}
fn run{k}() -> i64 {{
  let v: Vec<R{k}> = vec_with_capacity(0);
  for j from 0 to {n} {{ push(mut ref v, R{k} {{ id: j, tag: T{k}.Txt("t" + i64_to_str(j)), s: "s" + "" }}); }}
  v[{i}].id = {r.randint(10, 99)};
  let t: i64 = 0;
  for x in ref v {{ t = t + x.id + (len(x.s) as i64); match x.tag {{ T{k}.Nil then {{ }} T{k}.Txt(q) then {{ t = t + (len(q) as i64) * 10; }} }} }}
  return t;
}}
"""
    return src, f"run{k}()"


# --- 2027-01-01: statement-bearing if-expressions, fns passed as closures,
# owned values through closure calls and `break`. Each template computes the
# expected value in Python and prints MISMATCH when the program disagrees, so
# a bug that is wrong the same way on both backends is still caught.

def t_if_stmt_expr(r, k):
    x = r.randint(-5, 25)
    a, b = sorted(r.sample(range(-3, 20), 2))
    m = r.randint(1, 4)
    def ref(x):
        if x > b:
            return sum(range(0, x)) % 1000
        elif x > a:
            return x * m + 1
        return -1
    pos = r.choice(["let", "ret", "arg", "assign"])
    ife = (f"if x > {b} {{ let t: i64 = 0; for i from 0 to x {{ t = t + i; }} t % 1000 }} "
           f"else if x > {a} {{ let u: i64 = x * {m}; u + 1 }} else {{ 0 - 1 }}")
    if pos == "let":
        body = f"  let y: i64 = {ife};\n  return y;"
    elif pos == "ret":
        body = f"  return {ife};"
    elif pos == "arg":
        body = f"  return id{k}({ife});"
    else:
        body = f"  let y: i64 = 0;\n  y = {ife};\n  return y;"
    sx = r.randint(0, 9)
    src = f"""fn id{k}(v: i64) -> i64 {{ return v; }}
fn ife{k}(x: i64) -> i64 {{
{body}
}}
fn lab{k}(x: i64) -> OwnedStr {{
  let s: OwnedStr = if x % 2 == 0 {{ let p: OwnedStr = "e" + ""; p + i64_to_str(x) }} else {{ "o" + i64_to_str(x) }};
  return s;
}}
fn chk{k}() -> i64 {{
  let r: i64 = ife{k}({x});
  if r != {ref(x)} {{ print "MISMATCH ife{k}", r; }}
  let s: OwnedStr = lab{k}({sx});
  if str_len_bytes(s) != {len(("e" if sx % 2 == 0 else "o") + str(sx))} {{ print "MISMATCH lab{k}"; }}
  return r;
}}
"""
    return src, f"chk{k}()"


def t_fn_closure(r, k):
    c = r.randint(1, 9)
    v = r.randint(0, 50)
    lit_mul = r.randint(2, 5)
    cap = r.randint(0, 9)
    def ref():
        t = v * c + 1           # apply(named)
        t = t * lit_mul         # apply(capture-free literal)
        t = t + cap             # apply(capturing literal)
        t = (t + t) % 100003    # fold2(named)
        return t
    src = f"""fn nm{k}(x: i64) -> i64 {{ return x * {c} + 1; }}
fn add{k}(a: i64, b: i64) -> i64 {{ return (a + b) % 100003; }}
fn bang{k}(s: OwnedStr) -> OwnedStr {{ return s + "!"; }}
fn ap{k}(f: Closure(i64) -> i64, v: i64) -> i64 {{ return f(v); }}
fn f2{k}(f: Closure(i64, i64) -> i64, a: i64, b: i64) -> i64 {{ return f(a, b); }}
fn so{k}(f: Closure(OwnedStr) -> OwnedStr, s: OwnedStr) -> OwnedStr {{ return f(s); }}
fn chk{k}() -> i64 {{
  let cap: i64 = {cap};
  let t: i64 = ap{k}(nm{k}, {v});
  t = ap{k}(fn(x: i64) -> i64 {{ return x * {lit_mul}; }}, t);
  t = ap{k}(fn(x: i64) -> i64 {{ return x + cap; }}, t);
  t = f2{k}(add{k}, t, t);
  if t != {ref()} {{ print "MISMATCH fncl{k}", t; }}
  let s: OwnedStr = so{k}(bang{k}, "w" + i64_to_str({v}));
  if str_len_bytes(s) != {len("w" + str(v)) + 1} {{ print "MISMATCH so{k}"; }}
  return t;
}}
"""
    return src, f"chk{k}()"


def t_break_owned(r, k):
    n = r.randint(1, 6)
    lim = r.randint(0, 8)
    def ref():
        tot = 0
        i = 0
        while True:
            if i >= lim:
                vec = [i] * n
                break
            i += 1
        tot += sum(vec)
        tot += (lim * 3 + 2)
        return tot
    src = f"""struct Pr{k} {{ a: i64, b: Vec<i64> }}
fn chk{k}() -> i64 {{
  let i: i64 = 0;
  let v: Vec<i64> = while true {{ if i >= {lim} {{ let w: Vec<i64> = vec_fill({n}, i); break w; }} i = i + 1; }};
  let p: Pr{k} = while true {{ break Pr{k} {{ a: {lim} * 3, b: vec_fill(2, 1) }}; }};
  let s: OwnedStr = while true {{ let q: OwnedStr = "x" + ""; break q + "y"; }};
  let tot: i64 = 0;
  for e in ref v {{ tot = tot + e; }}
  tot = tot + p.a + (len(p.b) as i64) + str_len_bytes(s) - 2;
  if tot != {ref()} {{ print "MISMATCH brk{k}", tot; }}
  return tot;
}}
"""
    return src, f"chk{k}()"


TEMPLATES = [t_mixed_enum, t_box_list, t_grid, t_dyn, t_map, t_try, t_tuple_struct, t_whilelet, t_arith,
             t_closures, t_option_box, t_map_vec_enum, t_vec_ops_enum, t_generic, t_tuple_sort, t_rec_acc, t_field_path,
             t_if_stmt_expr, t_fn_closure, t_break_owned]


def program(seed):
    r = random.Random(seed)
    picks = [r.choice(TEMPLATES) for _ in range(r.randint(2, 5))]
    parts, calls = [], []
    for k, t in enumerate(picks):
        src, call = t(r, k)
        parts.append(src)
        calls.append(call)
    body = "\n".join(f"  print {c};" for c in calls)
    return "\n".join(parts) + f"\nfn main() -> i64 {{\n{body}\n  return 0;\n}}\n", [t.__name__ for t in picks]


def sanitize(vanic, path, d):
    notes = []
    c = os.path.join(d, "p.c")
    if subprocess.run(["timeout", "60", vanic, "emit-c", path, "-o", c], capture_output=True).returncode == 0:
        a = os.path.join(d, "p_asan")
        if subprocess.run(["gcc", "-fsanitize=address,undefined", "-g", c, "-o", a, "-lm", "-lpthread"], capture_output=True).returncode == 0:
            r = subprocess.run(["timeout", "60", a], capture_output=True, text=True)
            if "ERROR: AddressSanitizer" in r.stderr or "ERROR: LeakSanitizer" in r.stderr or "runtime error" in r.stderr:
                notes.append("ASAN " + next(l for l in r.stderr.splitlines() if "ERROR" in l or "runtime error" in l)[:160])
    b = os.path.join(d, "p_llvm")
    if subprocess.run(["timeout", "120", vanic, "build", path, "-o", b], capture_output=True).returncode == 0:
        r = subprocess.run(["timeout", "120", "valgrind", "--leak-check=full", "--error-exitcode=9", b], capture_output=True, text=True)
        if r.returncode == 9:
            notes.append("VALGRIND " + next((l for l in r.stderr.splitlines() if "Invalid" in l or "definitely lost" in l), "errors")[:160])
    return notes


def audit(vanic, seed, keep, san):
    d = tempfile.mkdtemp(prefix=f"fc-{seed}-", dir=keep)
    p = os.path.join(d, "p.vani")
    src, names = program(seed)
    open(p, "w").write(src)
    rl, ol, el = run(vanic, p, "llvm")
    rc, oc, ec = run(vanic, p, "c")
    tag = "+".join(names)
    if rl != 0 or rc != 0:
        msg = (el or ec).strip().splitlines()
        first = next((l for l in msg if "error" in l.lower()), msg[0] if msg else "")
        return [f"FAIL seed={seed} rc={rl}/{rc} [{tag}]: {first[:220]} [{p}]"]
    if "MISMATCH" in ol or "MISMATCH" in oc:
        bad = next(l for l in (ol + oc).splitlines() if "MISMATCH" in l)
        return [f"WRONG seed={seed} [{tag}]: {bad[:200]} [{p}]"]
    if ol != oc:
        L, C = ol.splitlines(), oc.splitlines()
        k = next((i for i in range(min(len(L), len(C))) if L[i] != C[i]), min(len(L), len(C)))
        return [f"DIFF seed={seed} line={k} [{tag}]: llvm={L[k] if k < len(L) else None!r} c={C[k] if k < len(C) else None!r} [{p}]"]
    if san:
        return [f"SAN seed={seed} [{tag}]: {n} [{p}]" for n in sanitize(vanic, p, d)]
    return []


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--count", type=int, default=100)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--jobs", type=int, default=3)
    ap.add_argument("--sanitize", action="store_true")
    ap.add_argument("--keep", default=None)
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-fc-")
    os.makedirs(keep, exist_ok=True)
    total = 0
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for res in ex.map(lambda s: audit(a.vanic, s, keep, a.sanitize), range(a.seed, a.seed + a.count)):
            for line in res:
                print(line, flush=True)
                total += 1
    print(f"SUMMARY count={a.count} findings={total} kept={keep}", flush=True)


if __name__ == "__main__":
    main()
