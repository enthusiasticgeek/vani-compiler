#!/usr/bin/env python3
"""Graph built-ins audit: random directed graphs (C vs LLVM vs Python model).

Checks graph_dijkstra / graph_astar (zero heuristic) against Dijkstra,
graph_bfs_reach / graph_dfs_reach against reachability counts (start node
included), graph_has_cycle against a DFS, and compares graph_mst_* and
graph_topo_sort across backends (plus: topo order must respect every edge).

  python3 tools/combo_fuzz/graph_audit.py --vanic target/release/vanic --seeds 60
"""
import argparse, heapq, os, random, sys, tempfile, concurrent.futures as cf
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from builtin_audit import run  # noqa: E402

PRE = "fn q(o: Option<i64>) -> i64 { if option_is_some(o) { return option_unwrap_or(o, 0); } return -999; }\n"


def dijkstra(n, adj, s, t):
    dist = {s: 0}
    pq = [(0, s)]
    while pq:
        d, u = heapq.heappop(pq)
        if d > dist.get(u, 1 << 70):
            continue
        for v, w in adj[u]:
            nd = d + w
            if nd < dist.get(v, 1 << 70):
                dist[v] = nd
                heapq.heappush(pq, (nd, v))
    return dist.get(t)


def reach(adj, s):
    seen, st = {s}, [s]
    while st:
        u = st.pop()
        for v, _ in adj[u]:
            if v not in seen:
                seen.add(v)
                st.append(v)
    return len(seen)


def has_cycle(n, adj):
    color = [0] * n
    sys.setrecursionlimit(10000)

    def dfs(u):
        color[u] = 1
        for v, _ in adj[u]:
            if color[v] == 1 or (color[v] == 0 and dfs(v)):
                return True
        color[u] = 2
        return False
    return any(color[u] == 0 and dfs(u) for u in range(n))


def program(seed):
    rng = random.Random(seed)
    n = rng.choice([1, 2, 3, 5, 8, 20, 60])
    m = rng.randint(0, n * 3)
    dag = rng.random() < 0.4
    edges = []
    for _ in range(m):
        a, b = rng.randrange(n), rng.randrange(n)
        if dag and a >= b:
            continue
        w = rng.choice([0, 1, 2, 7, 100, rng.randint(0, 10 ** 6)])
        edges.append((a, b, w))
    adj = [[] for _ in range(n)]
    for a, b, w in edges:
        adj[a].append((b, w))
    st = [f"let g: Graph = graph_new({n});"]
    st += [f"graph_add_edge(mut ref g, {a}, {b}, {w});" for a, b, w in edges]
    st.append("let h: Vec<i64> = vec_fill(%d, 0);" % n)
    want = []
    for _ in range(8):
        s, t = rng.randrange(n), rng.randrange(n)
        d = dijkstra(n, adj, s, t)
        exp = "-999" if d is None else str(d)
        st.append(f"print q(graph_dijkstra(ref g, {s}, {t}));")
        st.append(f"print q(graph_astar(ref g, {s}, {t}, ref h));")
        want += [exp, exp]
        st.append(f"print graph_bfs_reach(ref g, {s}), graph_dfs_reach(ref g, {s});")
        r = reach(adj, s)
        want.append(f"{r} {r}")
    st.append("print graph_has_cycle(ref g), graph_num_nodes(ref g), graph_num_edges(ref g);")
    want.append(f"{'true' if has_cycle(n, adj) else 'false'} {n} {len(edges)}")
    st.append("print q(graph_mst_kruskal(ref g)), q(graph_mst_prim(ref g));")
    want.append("*")
    st.append("let o: Vec<i64> = vec_with_capacity(0);")
    st.append("print graph_topo_sort(ref g, mut ref o);")
    st.append("for x in ref o { print x; }")
    src = PRE + "fn main() -> i64 {\n  " + "\n  ".join(st) + "\n  return 0;\n}\n"
    return src, want, edges, n


def audit(vanic, seed, keep):
    src, want, edges, n = program(seed)
    d = tempfile.mkdtemp(prefix=f"ga-{seed}-", dir=keep)
    p = os.path.join(d, "p.vani")
    open(p, "w").write(src)
    rl, ol, el = run(vanic, p, "llvm")
    rc, oc, ec = run(vanic, p, "c")
    L, C = ol.splitlines(), oc.splitlines()
    out = []
    if rl != 0 or rc != 0:
        out.append(f"RC seed={seed}: llvm={rl} c={rc} {(el or ec).strip()[:160]!r} [{p}]")
    if L != C:
        k = next((i for i in range(min(len(L), len(C))) if L[i] != C[i]), min(len(L), len(C)))
        out.append(f"DIFF seed={seed} line={k}: llvm={L[k] if k < len(L) else 'EOF'!r} c={C[k] if k < len(C) else 'EOF'!r} [{p}]")
    if rc == 0:
        for i, w in enumerate(want):
            if w != "*" and (i >= len(C) or C[i] != w):
                out.append(f"WRONG seed={seed} line={i}: got={C[i] if i < len(C) else 'EOF'!r} want={w!r} [{p}]")
                break
        # topo order (if the graph is a DAG it must be a valid order of all nodes)
        rest = C[len(want):]
        acyclic = len(C) >= len(want) - 2 and C[len(want) - 2].startswith("false")
        if acyclic:
            order = [int(x) for x in rest[1:]]
            if rest[0] != str(n):
                out.append(f"WRONG seed={seed} topo_sort returned {rest[0]} for an acyclic {n}-node graph [{p}]")
            pos = {v: i for i, v in enumerate(order)}
            bad = [(a, b) for a, b, _ in edges if a in pos and b in pos and pos[a] >= pos[b]]
            if bad or sorted(order) != list(range(n)):
                out.append(f"WRONG seed={seed} topo order invalid: first bad edge {bad[:1]} order_len={len(order)} [{p}]")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vanic", required=True)
    ap.add_argument("--seeds", type=int, default=60)
    ap.add_argument("--keep", default=None)
    ap.add_argument("--jobs", type=int, default=4)
    a = ap.parse_args()
    keep = a.keep or tempfile.mkdtemp(prefix="vani-ga-")
    os.makedirs(keep, exist_ok=True)
    total = 0
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for res in ex.map(lambda s: audit(a.vanic, s, keep), range(a.seeds)):
            for line in res:
                print(line, flush=True)
                total += 1
    print(f"SUMMARY programs={a.seeds} findings={total} kept={keep}", flush=True)


if __name__ == "__main__":
    main()
