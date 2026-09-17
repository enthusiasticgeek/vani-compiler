# localfuzz digest -- 20260917-203220Z

4 finding(s) in this digest (new since last digest), collapsing to 3 distinct signature(s).

Signatures are mechanical (exit codes + timeout flags + coarse stderr classification) -- same root cause can occasionally split across two signatures, or two unrelated bugs can share one. Treat clusters as a starting point, not ground truth.

## [2x] run-crash -- c.rc=None c.timeout=True llvm.rc=None llvm.timeout=True
- example: `findings/20260917-105049-run-crash-398c46eb5a/`
- all: 20260917-105049-run-crash-398c46eb5a, 20260917-173431-run-crash-c0a7c3ee27

## [1x] run-crash -- c.rc=0 c.timeout=False llvm.rc=None llvm.timeout=True
- C stderr class: `/tmp/localfuzz/candidate.vani:15:3: warning: unused variable 'b' -- ne`
- LLVM stderr class: `/tmp/localfuzz/candidate.vani:15:3: warning: unused variable 'b' -- ne`
- example: `findings/20260917-121507-run-crash-78fd4c1f63/`

## [1x] run-crash -- c.rc=None c.timeout=True llvm.rc=None llvm.timeout=True
- C stderr class: `/tmp/localfuzz/candidate.vani:22:3: warning: unused variable 'c' -- ne`
- LLVM stderr class: `/tmp/localfuzz/candidate.vani:22:3: warning: unused variable 'c' -- ne`
- example: `findings/20260917-122235-run-crash-34760f0fae/`
