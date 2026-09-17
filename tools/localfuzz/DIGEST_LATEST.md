# localfuzz digest -- 20260917-100426Z

6 finding(s) in this digest (new since last digest), collapsing to 4 distinct signature(s).

Signatures are mechanical (exit codes + timeout flags + coarse stderr classification) -- same root cause can occasionally split across two signatures, or two unrelated bugs can share one. Treat clusters as a starting point, not ground truth.

## [3x] run-crash -- c.rc=None c.timeout=True llvm.rc=None llvm.timeout=True
- example: `findings/20260916-121638-run-crash-3fd39ba3ba/`
- all: 20260916-121638-run-crash-3fd39ba3ba, 20260916-133539-run-crash-f851576f2e, 20260917-053240-run-crash-1fa5999c7c

## [1x] backend-divergence -- c.rc=0 c.timeout=False llvm.rc=1 llvm.timeout=False
- LLVM stderr class: `PHI node entries do not match predecessors!
  %t46 = phi i1 [ false, %`
- example: `findings/20260916-155501-backend-divergence-0c70b238dd/`

## [1x] run-crash -- c.rc=None c.timeout=True llvm.rc=None llvm.timeout=True
- C stderr class: `/tmp/localfuzz/candidate.vani:26:3: warning: this 'if' has identical '`
- LLVM stderr class: `/tmp/localfuzz/candidate.vani:26:3: warning: this 'if' has identical '`
- example: `findings/20260916-171429-run-crash-40506d3c6f/`

## [1x] backend-divergence -- c.rc=134 c.timeout=False llvm.rc=3 llvm.timeout=False
- C stderr class: `loop bound out of vec range`
- LLVM stderr class: `RUST-PANIC: index out of bounds`
- **⚠ possible match: (unknown BUG-N) -- verbatim keyword 'loop bound out of vec range' found in main's docs -- rebuild against latest main and re-verify before treating this as new**
- example: `findings/20260917-042057-backend-divergence-a7325f388d/`
