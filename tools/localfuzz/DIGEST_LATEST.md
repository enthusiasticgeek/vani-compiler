# localfuzz digest -- 20260916-100627Z

7 finding(s) in this digest (new since last digest), collapsing to 3 distinct signature(s).

Signatures are mechanical (exit codes + timeout flags + coarse stderr classification) -- same root cause can occasionally split across two signatures, or two unrelated bugs can share one. Treat clusters as a starting point, not ground truth.

## [4x] run-crash -- c.rc=None c.timeout=True llvm.rc=None llvm.timeout=True
- example: `findings/20260915-122622-run-crash-7580502ac5/`
- all: 20260915-122622-run-crash-7580502ac5, 20260915-123227-run-crash-acab47667d, 20260915-223345-run-crash-40b37a485a, 20260916-034449-run-crash-46ed5b2a8b

## [2x] backend-divergence -- c.rc=0 c.timeout=False llvm.rc=0 llvm.timeout=False
- C stderr class: `/tmp/localfuzz/candidate.vani:31:3: warning: unused variable 'hb' -- n`
- LLVM stderr class: `/tmp/localfuzz/candidate.vani:31:3: warning: unused variable 'hb' -- n`
- example: `findings/20260915-214121-backend-divergence-d3f77f92bf/`
- all: 20260915-214121-backend-divergence-d3f77f92bf, 20260916-002936-backend-divergence-2870a4196a

## [1x] run-crash -- c.rc=0 c.timeout=False llvm.rc=None llvm.timeout=True
- example: `findings/20260915-123514-run-crash-8a69bfb5f4/`
