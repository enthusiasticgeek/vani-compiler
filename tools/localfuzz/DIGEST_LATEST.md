# localfuzz digest -- 20260919-100626Z

9 finding(s) in this digest (new since last digest), collapsing to 3 distinct signature(s).

Signatures are mechanical (exit codes + timeout flags + coarse stderr classification) -- same root cause can occasionally split across two signatures, or two unrelated bugs can share one. Treat clusters as a starting point, not ground truth.

## [5x] run-crash -- c.rc=None c.timeout=True llvm.rc=None llvm.timeout=True
- example: `findings/20260918-122321-run-crash-16426fbe53/`
- all: 20260918-122321-run-crash-16426fbe53, 20260919-055916-run-crash-7973412f3d, 20260919-072644-run-crash-2ac79fcf31, 20260919-075006-run-crash-0bd4ce6718, 20260919-091934-run-crash-d669b7fd24

## [2x] run-crash -- c.rc=0 c.timeout=False llvm.rc=None llvm.timeout=True
- example: `findings/20260918-124037-run-crash-f2a8c187c6/`
- all: 20260918-124037-run-crash-f2a8c187c6, 20260919-024317-run-crash-174a852186

## [2x] run-crash -- c.rc=None c.timeout=True llvm.rc=0 llvm.timeout=False
- example: `findings/20260918-152056-run-crash-e396ad7f29/`
- all: 20260918-152056-run-crash-e396ad7f29, 20260918-221347-run-crash-f579062a4c
