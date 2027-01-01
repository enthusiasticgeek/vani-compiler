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
  for x in xs {{ let v = try chk{k}(x); t = t + v; }}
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


TEMPLATES = [t_mixed_enum, t_box_list, t_grid, t_dyn, t_map, t_try, t_tuple_struct, t_whilelet, t_arith]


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
