#!/usr/bin/env python3
"""Raise a package's #[bounded_stack] / #[wcet] budgets to vanic's current
estimates -- after a cost-model SOUNDNESS fix made the old ones too low
(2026-12-22: BUG-233 charged 0 bytes for runtime callees such as push_mut /
abs; 28a33e71 did not cost calls inside if/match/block expressions).

  python3 tools/rebaseline_budgets.py <package-dir> [entry.vani ...]

Runs `vanic check` on the package's src/lib.vani (and the given entry files,
e.g. its tests), raises every budget the checker reports as exceeded to the
reported estimate, and repeats until nothing is exceeded (a callee's raise
raises its callers). Functions under vendor/ are NOT edited -- fix the
dependency's own repo and re-vendor. Prints every change and flags any
budget that more than doubled for a human to read (a real regression hides
there more easily than in a +32-byte runtime-call charge).

Never use this to silence a regression you introduced: it is for re-baselining
after the MODEL changed, with the reason in the commit message.
"""
import os
import re
import subprocess
import sys

VANIC = os.environ.get("VANIC", "vanic")
ERR = re.compile(r"error: '([A-Za-z0-9_]+)' exceeds its `#\[(bounded_stack|wcet)\((bytes|cycles) ?= ?(\d+)\)\]` budget — "
                 r"(?:worst-case stack depth|static estimate) is (\d+)")


def exceeded(entries):
    found = {}
    for e in entries:
        out = subprocess.run([VANIC, "check", e], capture_output=True, text=True).stdout
        out += subprocess.run([VANIC, "check", e], capture_output=True, text=True).stderr
        for m in ERR.finditer(out):
            found[(m.group(1), m.group(2))] = (m.group(3), int(m.group(4)), int(m.group(5)))
    return found


def edit(pkg, fn, kind, unit, old, new):
    """raise the attribute on `fn` in the package's own sources; False if fn is not ours"""
    for root, dirs, files in os.walk(pkg):
        dirs[:] = [d for d in dirs if d not in ("vendor", "target", ".git")]
        for f in files:
            if not f.endswith(".vani"):
                continue
            p = os.path.join(root, f)
            s = open(p).read()
            m = re.search(rf"\n(?:pub(?:\([a-z]+\))? )?fn {re.escape(fn)}\b", s)
            if not m:
                continue
            head = s[:m.start()]
            # the attribute block directly above the fn (attributes and comments only)
            k = len(head)
            pat = re.compile(rf"#\[{kind}\( ?{unit} ?= ?{old} ?\)\]")
            start = max(0, k - 1500)
            seg = s[start:k]
            hits = list(pat.finditer(seg))
            if not hits:
                continue
            h = hits[-1]
            between = seg[h.end():]
            if re.search(r"\n\s*(fn|struct|enum|const|static)\b", between):
                continue  # that attribute belongs to an earlier item
            s = s[:start + h.start()] + f"#[{kind}({unit}={new})]" + s[start + h.end():]
            open(p, "w").write(s)
            return p
    return None


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    pkg = sys.argv[1]
    entries = [os.path.join(pkg, "src", "lib.vani")] + sys.argv[2:]
    changes, flagged, foreign = [], [], set()
    for rnd in range(12):
        ex = exceeded(entries)
        mine = {k: v for k, v in ex.items() if k[0] not in foreign}
        if not mine:
            break
        progress = False
        for (fn, kind), (unit, old, new) in sorted(mine.items()):
            p = edit(pkg, fn, kind, unit, old, new)
            if p is None:
                foreign.add(fn)
                continue
            progress = True
            changes.append((fn, kind, old, new, os.path.relpath(p, pkg)))
            if new > 2 * old:
                flagged.append((fn, kind, old, new))
        if not progress:
            break
    for fn, kind, old, new, p in changes:
        print(f"{p}: {fn} {kind} {old} -> {new} (+{new - old})")
    if foreign:
        print("not in this package (fix the dependency's repo, then re-vendor):", " ".join(sorted(foreign)))
    for fn, kind, old, new in flagged:
        print(f"REVIEW: {fn} {kind} {old} -> {new} (more than doubled)")
    left = {k for k in exceeded(entries) if k[0] not in foreign}
    print(f"rebaseline: {len(changes)} budget(s) raised, {len(left)} still exceeded, {len(flagged)} to review")
    return 1 if left else 0


if __name__ == "__main__":
    sys.exit(main())
