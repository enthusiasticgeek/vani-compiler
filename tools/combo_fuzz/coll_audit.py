#!/usr/bin/env python3
"""Collections audit: random operation sequences on the built-in collections.

Each program applies a random sequence of operations to one collection and
prints every result. It runs on the C and LLVM backends; the two outputs
must agree line for line (DIFF), and must match a small Python model of the
collection (WRONG). Keys mix a small range (so operations hit existing
entries), extremes (i64::MIN/MAX, 0, -1), and collision-prone values
(multiples of 2^32), and some sequences are long enough to force resizes.

  python3 tools/combo_fuzz/coll_audit.py --vanic target/release/vanic \
      --seeds 40 --jobs 6 > log 2>&1          # grep SUMMARY log
"""
import argparse, os, random, subprocess, sys, tempfile, concurrent.futures as cf

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from builtin_audit import run  # noqa: E402

MIN, MAX = -(2 ** 63), 2 ** 63 - 1
PRE = """fn idi(x: i64) -> i64 { return x; }
fn popt(o: Option<i64>) { if option_is_some(o) { print option_unwrap_or(o, 0); } else { print "none"; } }
"""


def lit(x):
    return "(-9223372036854775807 - 1)" if x == MIN else f"idi({x})"


def key(rng):
    r = rng.random()
    if r < 0.6:
        return rng.randint(-10, 10)
    if r < 0.75:
        return rng.choice([MIN, MAX, 0, -1, MIN + 1, MAX - 1])
    if r < 0.9:
        return rng.randint(-4, 4) << 32
    return rng.randint(-10 ** 12, 10 ** 12)


def opt(v):
    return "none" if v is None else str(v)


# Each collection: (declaration, ops). An op is (weight, make(rng, model) ->
# (vani statement, expected output lines or None if the model can't say)).
def hashmap_ops(kind):
    sorted_ = kind == "btreemap"
    p = kind

    def ins(rng, m):
        k, v = key(rng), key(rng)
        old = m.get(k)
        m[k] = v
        return f"popt({p}_insert(mut ref c, {lit(k)}, {lit(v)}));", [opt(old)]

    def get(rng, m):
        k = key(rng)
        return f"popt({p}_get(ref c, {lit(k)}));", [opt(m.get(k))]

    def rem(rng, m):
        k = key(rng)
        return f"popt({p}_remove(mut ref c, {lit(k)}));", [opt(m.pop(k, None))]

    def has(rng, m):
        k = key(rng)
        return f"print {p}_contains_key(ref c, {lit(k)});", ["true" if k in m else "false"]

    def ln(rng, m):
        return f"print {p}_len(ref c);", [str(len(m))]

    def clr(rng, m):
        if rng.random() < 0.9:
            return "print 0;", ["0"]
        m.clear()
        return f"{p}_clear(mut ref c);", []

    ops = [(30, ins), (20, get), (12, rem), (10, has), (6, ln), (1, clr)]
    if sorted_:
        def mn(rng, m):
            return "popt(btreemap_min_key(ref c));", [opt(min(m) if m else None)]

        def mx(rng, m):
            return "popt(btreemap_max_key(ref c));", [opt(max(m) if m else None)]
        ops += [(4, mn), (4, mx)]
    return f"let c: {'BTreeMap' if sorted_ else 'HashMap'}<i64, i64> = {p}_new();", ops, dict


def set_ops(kind):
    p = kind
    tname = {"hashset": "HashSet<i64>", "btreeset": "BTreeSet<i64>", "bst": "Bst<i64>",
             "skiplist": "SkipList"}[kind]
    has_name = "contains"

    def ins(rng, s):
        k = key(rng)
        new = k not in s
        s.add(k)
        return f"print {p}_insert(mut ref c, {lit(k)});", ["true" if new else "false"]

    def has(rng, s):
        k = key(rng)
        return f"print {p}_{has_name}(ref c, {lit(k)});", ["true" if k in s else "false"]

    def rem(rng, s):
        k = key(rng)
        was = k in s
        s.discard(k)
        return f"print {p}_remove(mut ref c, {lit(k)});", ["true" if was else "false"]

    def ln(rng, s):
        return f"print {p}_len(ref c);", [str(len(s))]

    def clr(rng, s):
        if rng.random() < 0.9:
            return "print 0;", ["0"]
        s.clear()
        return f"{p}_clear(mut ref c);", []

    ops = [(30, ins), (20, has), (12, rem), (6, ln), (1, clr)]
    if kind != "hashset":
        def mn(rng, s):
            return f"popt({p}_min(ref c));", [opt(min(s) if s else None)]

        def mx(rng, s):
            return f"popt({p}_max(ref c));", [opt(max(s) if s else None)]
        ops += [(4, mn), (4, mx)]
    return f"let c: {tname} = {p}_new();", ops, set


def deque_ops():
    def pb(rng, d):
        k = key(rng)
        d.append(k)
        return f"deque_push_back(mut ref c, {lit(k)});", []

    def pf(rng, d):
        k = key(rng)
        d.insert(0, k)
        return f"deque_push_front(mut ref c, {lit(k)});", []

    def ob(rng, d):
        return "popt(deque_pop_back(mut ref c));", [opt(d.pop() if d else None)]

    def of(rng, d):
        return "popt(deque_pop_front(mut ref c));", [opt(d.pop(0) if d else None)]

    def kb(rng, d):
        return "popt(deque_peek_back(ref c));", [opt(d[-1] if d else None)]

    def kf(rng, d):
        return "popt(deque_peek_front(ref c));", [opt(d[0] if d else None)]

    def ln(rng, d):
        return "print deque_len(ref c);", [str(len(d))]

    def clr(rng, d):
        if rng.random() < 0.9:
            return "print 0;", ["0"]
        d.clear()
        return "deque_clear(mut ref c);", []
    return "let c: Deque<i64> = deque_new();", [(20, pb), (20, pf), (12, ob), (12, of), (5, kb), (5, kf),
                                                  (5, ln), (1, clr)], list


def heap_ops():
    def push(rng, h):
        k = key(rng)
        h.append(k)
        return f"binary_heap_push(mut ref c, {lit(k)});", []

    def pop(rng, h):
        if not h:
            return "popt(binary_heap_pop(mut ref c));", ["none"]
        m = min(h)  # min-heap (documented)
        h.remove(m)
        return "popt(binary_heap_pop(mut ref c));", [str(m)]

    def peek(rng, h):
        return "popt(binary_heap_peek(ref c));", [opt(min(h) if h else None)]

    def ln(rng, h):
        return "print binary_heap_len(ref c);", [str(len(h))]

    def clr(rng, h):
        if rng.random() < 0.9:
            return "print 0;", ["0"]
        h.clear()
        return "binary_heap_clear(mut ref c);", []
    return "let c: BinaryHeap<i64> = binary_heap_new();", [(30, push), (20, pop), (6, peek), (5, ln),
                                                           (1, clr)], list


def skey(rng):
    n = rng.choice([0, 1, 1, 2, 2, 3, 5, 12])
    return "".join(rng.choice("ab\x7a") for _ in range(n))


def trie_ops():
    def ins(rng, t):
        k = skey(rng)
        new = k not in t
        t.add(k)
        return f'print trie_insert(mut ref c, "{k}");', ["true" if new else "false"]

    def has(rng, t):
        k = skey(rng)
        return f'print trie_contains(ref c, "{k}");', ["true" if k in t else "false"]

    def pre(rng, t):
        k = skey(rng)
        return f'print trie_starts_with(ref c, "{k}");', ["true" if any(w.startswith(k) for w in t) else "false"]

    def dele(rng, t):
        k = skey(rng)
        was = k in t
        t.discard(k)
        return f'print trie_delete(mut ref c, "{k}");', ["true" if was else "false"]

    def ln(rng, t):
        return "print trie_len(ref c);", [str(len(t))]
    return "let c: Trie = trie_new();", [(30, ins), (20, has), (10, pre), (12, dele), (6, ln)], set


class UF:
    def __init__(self, n):
        self.p = list(range(n))

    def find(self, x):
        while self.p[x] != x:
            x = self.p[x]
        return x


def uf_ops():
    N = 40

    def uni(rng, u):
        a, b = rng.randrange(N), rng.randrange(N)
        ra, rb = u.find(a), u.find(b)
        merged = ra != rb
        if merged:
            u.p[ra] = rb
        return f"print union_find_union(mut ref c, {a}, {b});", ["true" if merged else "false"]

    def con(rng, u):
        a, b = rng.randrange(N), rng.randrange(N)
        return f"print union_find_connected(mut ref c, {a}, {b});", ["true" if u.find(a) == u.find(b) else "false"]

    def cnt(rng, u):
        return "print union_find_count(ref c);", [str(len({u.find(i) for i in range(N)}))]
    return f"let c: UnionFind = union_find_new({N});", [(20, uni), (20, con), (5, cnt)], lambda: UF(N)


def bloom_ops():
    def ins(rng, f):
        k = key(rng)
        f.add(k)
        return f"let _i{len(f)}_{rng.randrange(10**9)}: i64 = bloom_filter_insert(mut ref c, {lit(k)});", []

    def has(rng, f):
        k = rng.choice(sorted(f)) if f and rng.random() < 0.6 else key(rng)
        # no false negatives; a false positive is allowed
        return f"print bloom_filter_contains(ref c, {lit(k)});", ["true" if k in f else "*"]
    return "let c: BloomFilter = bloom_filter_new(512, 3);", [(20, ins), (20, has)], set


COLLS = {
    "trie": trie_ops,
    "union_find": uf_ops,
    "bloom_filter": bloom_ops,
    "hashmap": lambda: hashmap_ops("hashmap"),
    "btreemap": lambda: hashmap_ops("btreemap"),
    "hashset": lambda: set_ops("hashset"),
    "btreeset": lambda: set_ops("btreeset"),
    "bst": lambda: set_ops("bst"),
    "skiplist": lambda: set_ops("skiplist"),
    "deque": deque_ops,
    "binary_heap": heap_ops,
}


def program(name, seed, nops):
    rng = random.Random(f"{name}-{seed}")
    decl, ops, mk = COLLS[name]()
    model = mk()
    weights = [w for w, _ in ops]
    stmts, want = [decl], []
    for _ in range(nops):
        _, f = rng.choices(ops, weights)[0]
        st, exp = f(rng, model)
        stmts.append(st)
        want.extend(exp)
    src = PRE + "fn main() -> i64 {\n  " + "\n  ".join(stmts) + "\n  return 0;\n}\n"
    return src, want


def audit(vanic, name, seed, nops, keep):
    src, want = program(name, seed, nops)
    d = tempfile.mkdtemp(prefix=f"ca-{name}-{seed}-", dir=keep)
    path = os.path.join(d, "p.vani")
    open(path, "w").write(src)
    rl, ol, el = run(vanic, path, "llvm")
    rc, oc, ec = run(vanic, path, "c")
    L, C = ol.splitlines(), oc.splitlines()
    out = []
    if rl != 0 or rc != 0:
        msg = (el or ec).strip().splitlines()
        out.append(f"RC {name} seed={seed} n={nops}: llvm={rl} c={rc} {msg[0][:160] if msg else ''} [{path}]")
    if L != C:
        k = next((i for i in range(min(len(L), len(C))) if L[i] != C[i]), min(len(L), len(C)))
        out.append(f"DIFF {name} seed={seed} line={k}: llvm={L[k] if k < len(L) else 'EOF'!r} "
                   f"c={C[k] if k < len(C) else 'EOF'!r} [{path}]")
    def ok(g, w):
        return w == "*" or g == w
    if rc == 0 and (len(C) != len(want) or not all(ok(g, w) for g, w in zip(C, want))):
        k = next((i for i in range(min(len(C), len(want))) if not ok(C[i], want[i])), min(len(C), len(want)))
        out.append(f"WRONG {name} seed={seed} line={k}: got={C[k] if k < len(C) else 'EOF'!r} "
                   f"want={want[k] if k < len(want) else 'EOF'!r} [{path}]")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--seeds", type=int, default=30)
    ap.add_argument("--keep", default=None)
    ap.add_argument("--jobs", type=int, default=4)
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-ca-")
    os.makedirs(keep, exist_ok=True)
    names = [n for n in COLLS if not a.only or n in a.only.split(",")]
    jobs = []
    for n in names:
        for s in range(a.seeds):
            # mostly short sequences, some long ones to force resizes
            jobs.append((n, s, 3000 if s % 10 == 9 else 150))
    total = 0
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        futs = {ex.submit(audit, a.vanic, n, s, k, keep): (n, s) for n, s, k in jobs}
        for f in cf.as_completed(futs):
            for line in f.result():
                print(line, flush=True)
                total += 1
    for n in names:
        print(f"DONE {n}", flush=True)
    print(f"SUMMARY programs={len(jobs)} findings={total} kept={keep}", flush=True)


if __name__ == "__main__":
    main()
