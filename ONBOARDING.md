# Onboarding

This is a Rust-implemented compiler for an experimental, SMT-verified
systems language. The README has the language reference; this file
covers how to *work on the compiler itself*.

## Setting up

Rust toolchain (1.75+), `z3`, `lli`, `llc`, `opt`, and `cc`:

```bash
sudo apt install build-essential z3 llvm clang   # Debian/Ubuntu
brew install z3 llvm                              # macOS
```

Verify:

```bash
cargo --version
z3 --version
lli --version
llc --version
opt --version
cc --version
```

The compiler **runs** without the LLVM tools — `vanic check` only
needs Rust and z3. `vanic run --backend=llvm` needs `lli`; `vanic
build` needs `llc` + `cc` (+ optional `opt`). The C backend (`run
--backend=c`) needs `cc`. (`intentc` is kept as a legacy alias —
originally planned as a one-release-cycle bridge, still shipped
15+ releases later as of v0.9.3; prefer `vanic`.)

`VANIC_NO_VERIFY=1` (or the legacy `INTENTC_NO_VERIFY=1`) skips
SMT entirely for fast iteration on non-proof code changes. Don't
set it in CI.

## Build, test, run

```bash
cargo build                         # Quick build
cargo test                          # Full suite (~2091 lib + 54 e2e + 14 other, ~90s)
                                    # (`.cargo/config.toml` sets RUST_MIN_STACK=32MB
                                    # so parallel-for + reduction tests have room to run.)
cargo test smt_                     # Subset matching a prefix
cargo test --release                # Faster compile, same coverage
cargo clippy                        # Lints
cargo run -- run examples/basics.vani   # Try a sample
```

`--lib` scopes a run to just the `vani` library crate's `src/lib.rs`
tests, skipping `src/main.rs`'s smaller CLI-focused test module (and
the `tests/*.rs` integration binaries) — useful when you're iterating
on checker/backend logic and don't want to pay for the rest.
`--release` matters for anything that goes through the SMT verifier
or JIT-compiles a program; debug-profile z3/lli round-trips are
noticeably slower. Filter substrings match against the fully-qualified
`tests::test_name`, so any distinctive prefix in a test's own name
works — a few real ones, by subsystem:

Counts below are exact matches for this filter substring as of
2026-07-24 (`cargo test --release --lib <filter>`, read the `test
result:` line) — expect them to grow as the suite does; re-run to get
the current number, the point is which filter to reach for:

| Filter | Subsystem | Count |
|---|---|---|
| `smt_` | SMT verifier (`smt.rs`) | 84 |
| `pub_kosh` | `pub(kosh)` visibility (L23) | 5 |
| `wcet_` | `#[wcet]` estimator (`safety.rs`) | 9 |
| `bounded_stack` | `#[bounded_stack]` (`safety.rs`) | 8 |
| `misra_` | MISRA C:2012 checks | 8 |
| `simd_` | SIMD (vec128/256/512) codegen | 29 |
| `atomic_` | `Atomic<T>` | 19 |
| `parallel_for` | `parallel for` reductions | 45 |
| `closure_` | Closures (incl. affine capture) | 29 |
| `sort_` | `sort`/`sort_by` (both backends) | 23 |

If a test needs `lli` / `llc` / `z3` and the tool isn't installed,
the test gracefully *skips* rather than fails. Look for tests gated
by `lli_available()` / `z3_available()`.

## Project layout

```
src/
  ast.rs              Source-level AST (Stmt, Expr, Type, BinaryOp)
  lexer.rs            Tokenizer
  parser.rs           Hand-written recursive-descent parser
  checker.rs          Type checker + verifier driver. Largest file by far.
  ir.rs               Typed IR (TypedExpr, TypedStmt). Backend input.
  smt.rs              SMT-LIB encoder + z3 subprocess driver
  diagnostic.rs       Error/note formatting (human + JSON)
  span.rs             Source spans
  backend.rs          `Backend` trait — single emit() surface
  backend_c.rs        C backend (legacy; see deprecation note in file)
  backend_llvm.rs     LLVM IR backend (default; primary target)
  main.rs             CLI: check / emit / emit-c / run / build
  lib.rs              Public API + most unit tests
  ssa.rs              SSA-form IR + lowering pass (the closure-#241/#251
                      parallel-for region recognition lives here)
  ssa_backend_c.rs    SSA-C backend (used for parallel-for + tasks paths)
  ssa_backend_llvm.rs SSA-LLVM backend (used when the SSA path supports
                      the program shape; falls back to tree-LLVM otherwise)
  format.rs           Formatter (`vanic fmt`); preserves comments + blank
                      lines, round-trips to the same AST.
tests/
  run_end_to_end.rs   Integration: invoke the binary on real .vani files
examples/             User-facing .vani sample programs
tools/
  vani_translate.py   English ↔ Sanskrit ↔ Hindi ↔ Marathi translator
                      (round-trip parity tested on 8 examples)
  llm_context/        AI-assisted codegen layer (Phase ML-1 + ML-2)
    bundle.py           Static Markdown context bundle for one-shot
                        LLM use (paste into Claude / GPT / local)
    mcp_server.py       MCP server: same bundle as resources + the
                        `vani_check` / `vani_run` / `vani_emit_c`
                        tools so agents can write-verify-iterate
                        without leaving the conversation
    README.md           Setup + usage; mirrored in tutorials/src/
                        advanced/11_llm_workflows.md for users
README.md             Language reference (user-facing)
docs/namespaces_design.md  Design rationale for the namespaces feature
                            (modules, use, kosh).
```

## Pipeline overview

```
.vani  →  Lexer  →  Parser  →  Checker (+ SMT)  →  TypedIR  ─┬→  Tree Backend  →  output
                                                              └→  SSA Lowerer  →  SSA Backend  →  output
```

* The **checker** does type checking *and* verification. It calls
  z3 via `src/smt.rs` for `prove`/`ensures`/loop invariants, plus
  the SMT-discharged elision pass that flips `checked: bool` on
  `Index`/`Binary` nodes when proven safe.
* The **IR** (`TypedIR`) is tree-shaped. The `checked: bool` field
  on Index/Binary is the main backend-affecting verifier output.
* The **SSA lowerer** (`src/ssa.rs`) optionally lowers the tree IR
  into a CFG-of-basic-blocks form. The driver wrappers
  `emit_c_via_ssa` / `emit_llvm_via_ssa` in `main.rs` try the SSA
  path first; if the SSA backend returns `EmitError` (program shape
  the SSA path doesn't handle yet) they transparently fall back to
  the tree backend. Both paths produce semantically identical output;
  the cross-backend parity test pins this.
* **Backends** consume either the tree `TypedProgram` (tree-C /
  tree-LLVM) or the SSA `Module` (ssa-C / ssa-LLVM) and emit text
  (C source / LLVM IR). The `Backend` trait in `src/backend.rs` is
  the tree-path emit surface.

## Where to look for common changes

| You want to… | Edit |
|---|---|
| Add a new keyword / syntax | `lexer.rs` + `parser.rs` + `ast.rs` |
| Add a type-system rule | `checker.rs` |
| Extend SMT encoding | `smt.rs::encode_expr` |
| Add a new SMT-discharged proof | `checker.rs::try_smt_prove` / `try_elide_*` |
| Change C output | `backend_c.rs` |
| Change LLVM output (tree path) | `backend_llvm.rs` |
| Change LLVM output (SSA path) | `ssa_backend_llvm.rs` |
| Change C output (SSA path) | `ssa_backend_c.rs` |
| Lower a new construct into SSA | `ssa.rs::lower_*` |
| Recognize a region (parallel-for / task) | `ssa_backend_c.rs::recognize_*` (shared with SSA-LLVM) |
| Add a CLI subcommand or flag | `main.rs` (HELP + `parse_emit_args`) |
| Add an example program | `examples/<name>.vani` + wire into both `check_examples_all_succeed` and a `run_*` test in `tests/run_end_to_end.rs` |
| Extend the LLM context bundle (Phase ML-1) | `tools/llm_context/bundle.py`; sections auto-source from repo files — usually it's the underlying file (e.g. `tools/vani_translate.py::ALIASES`) that should change, not the bundle script |
| Add an MCP resource or tool (Phase ML-2) | `tools/llm_context/mcp_server.py`; resources mirror bundle sections, tools shell out to `$VANI_BIN` |

## Conventions

* **LLVM is the default backend.** New work targets LLVM first; the
  C backend (`backend_c.rs`) carries a deprecation note. See its
  module-top comment for the retirement plan.
* **Cross-backend parity** is enforced by
  `tests/run_end_to_end.rs::llvm_backend_run_produces_same_output_as_c`,
  which diffs both backends' stdout + exit code across every
  example. Add new examples there.
* **Verifier failure modes are conservative.** When the SMT layer
  can't discharge a goal (Unknown/SkippedUnsupported/Unavailable),
  the elision pass leaves runtime guards in place. Sound-then-
  precise is the rule: never silently drop a guard.
* **No new `.md` files** unless the user asks. Both this file and
  the README were explicitly requested.
* **Tests live next to the feature they test** — unit tests in
  `lib.rs`'s `tests` module; integration tests in
  `tests/run_end_to_end.rs`. Pre-existing examples have their own
  `run_<example>_example` test for documentation by example.

## Useful env vars

| Var | Effect |
|---|---|
| `INTENTC_NO_VERIFY=1` | Skip all SMT round-trips (dev opt-out) |
| `INTENTC_SMT_DEBUG=1` | Dump every SMT query + z3 output to stderr |
| `INTENTC_SMT_NO_CACHE=1` | Disable the in-process SMT result cache |
| `Z3=path`, `LLI=path`, `LLC=path`, `OPT=path`, `CC=path` | Override tool lookups |

## Adding a feature, end-to-end

1. **Sketch in `examples/`** as a `.vani` program that exercises
   the new shape. If it can't typecheck yet, that's expected; come
   back to it in step 4.
2. **Wire through the pipeline:** lexer → parser → AST → IR
   → checker → both backends. Each step has tests next to the
   relevant file.
3. **Add per-backend tests** in `lib.rs` (for static shape) and
   `tests/run_end_to_end.rs` (for end-to-end behavior). Pin
   counterexamples / abort exits to specific values.
4. **Wire the example** into `check_examples_all_succeed` and add
   a `run_<example>_example` test. The cross-backend parity test
   will pick it up automatically.
5. **Run `cargo test` + `cargo clippy`** before committing.

## What's still ahead

See README's *Roadmap* section for the longer arc and
[TODO.md](TODO.md) for the canonical queue. As of 2026-06-04 the
heavy lifts that **have** landed (some originally listed here
as ahead) include:

- CFG/SSA IR refactor.
- Parallelism (`parallel for` / reductions / atomics / channels
  / mutexes / tasks / `Condvar` / `Barrier` / `RwLock<T>`).
- Ownership-in-verifier (affine types, Drop, vec/owned-str heap
  tracking).
- Payloaded enums + match (incl. mixed-payload enums).
- Vtables for dynamic dispatch (`dyn Iface`).
- Namespaces (modules with visibility, `use`, re-exports,
  `pub(kosh)`).
- `Str` + `OwnedStr`.
- FFI v1–v8 (`extern "C" fn`, `--link-with`, FFI callbacks).
- **Data-structures + algorithms roadmap, Levels 1–4** (closures
  #293–#345): `Vec` sort / search / mutator builtins, math / RNG /
  hash, `BinaryHeap` / `Deque` / `HashSet` (with tombstone
  remove) / `HashMap` (with tombstone remove) / `BTreeSet` /
  `BTreeMap`, anonymous fns + closures with captures + iterator
  combinators + method-call sugar, `UnionFind` / `BloomFilter` /
  AVL `Bst` / weighted `Graph` + BFS/DFS/Dijkstra/A*/topo-sort/
  Kruskal/Prim, `Trie` with delete + arena compaction + full u8
  alphabet, `SkipList` with O(1) `max` via maintained `tail_node`.
  See [STATUS.md](STATUS.md) for the closure-by-closure history.
- **Arcs 1–9 multi-session ledger (2026-06-03 → 2026-06-04):**
  Arc 4 full HashMap K-V matrix cross-backend. Arc 5c
  **closure-as-value across fn boundaries** (commit `7cccc1b`).
  Arc 7 SysV full float-class + mixed int/float ≤ 16-byte
  struct FFI (commit `69b5ec0`). **Arc 8 FULLY COMPLETE**
  — v1 surface + v1.5 `sleep_ms` + v1.6 full blocking TCP
  family + **v2 epoll + non-blocking I/O runtime with
  single-thread cooperative scheduling** (commit `92864de`)
  + **v3 async-flavored aliases + hand-rolled state-machine
  pattern** (commit `f7743a1`). Five acceptance examples
  cross-backend parity-green: `async_io.vani`,
  `tcp_echo.vani`, `tcp_multi_echo.vani`,
  `tcp_echo_epoll.vani`, `tcp_echo_state_machine.vani`.
  Arc 9 c+d `pub(kosh)` + `pub use` re-exports.

Currently pending:
- **Arc 8 v3.1 sugar layer — FEATURE-COMPLETE 2026-06-04** for
  typical user code. All Phases 0 + 1 + 2 narrow + 2.1a-c + 2.2
  + 2.3-narrow + 2.3a/b/c/d + 2.4 + 2.5 + 2.5b + 3a/b/c/d/e/f
  + 3-returns + 3-params + 4a-narrow + 4a-broad + 4b + 4c-narrow
  on `main`. The compiler-driven `async fn → Task` transform
  covers: linear bodies + control flow (if/while/match/loop/
  break/continue/try) + match-with-suspends for every pattern
  shape + `try EXPR` for Result propagation + non-i64 types
  across the entire async-fn boundary (params + locals + returns:
  bool / f64 / Str / OwnedStr / Enum / Vec<T> / Struct / Array)
  + nested async (`__poll_inner(mut ref sub)` as `await sub`) +
  multi-task scheduling within one async fn. 28 acceptance
  examples cross-backend parity-green. Remaining: Phase 4c-broad
  (full generic async fns — needs post-monomorphization re-
  transformation, ~15-20h focused) + Phase 5/6 platform ports.
  See [ARC8_V3_PLAN.md](docs/archive/ARC8_V3_PLAN.md) for the phased plan-of-record.
- **Arc 8 platform port (Phase 5/6)** — all Arc 8 v1.5/v1.6/v2/v3
  runtime helpers are **Linux-only** today (epoll +
  nanosleep + glibc errno thunk). macOS port = kqueue
  shim (~10-15h); Windows port = IOCP rewrite (~25-35h).
  Threading is already cross-platform. Until ports land,
  Windows / macOS builds compile-time panic via the
  `host_is_linux()` gate when any Arc 8 I/O helper is
  referenced. See STATUS.md "🪟 Platform support".
- Closure-as-value richer support (capture-by-ref, non-Copy
  captures, `.collect()`, lazy iterators, non-i64 element types
  in combinators, tuple-element `vec_zip`).
- `BTreeSet`/`BTreeMap` range queries.
- Sparse per-node children for `Trie` (memory optimization;
  currently fixed 256-wide after closure #345).
- Hash / Ord trait for user struct keys; SipHash; `hash_f64`.
- SSA-LLVM multi-block atomicrmw emit (Phi-traceback; tree-LLVM
  is the correctness fallback today).
- **Arc 9 a/b/e/f** — the **kosh** (कोश) package-manager arc:
  manifest (`kosh.toml`), resolver + lockfile, registry + CLI,
  and stdlib-as-kosh. Currently single-kosh; `pub(kosh)` +
  `pub use` already on `main` (closures #257 + #258).
  **Deferred** pending registry-hosting choice.
- **Arc 7 Win64/AArch64** — cross-platform FFI classifier;
  gated on CI availability.
- **Arc 10** — Devanagari SOV word order and 3-way
  Sanskrit/Hindi/Marathi alias parity. **Blocked** on grammar
  consultant validation per design notes.
