#!/usr/bin/env sh
# install.sh — install vanic on Linux / macOS
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/enthusiasticgeek/vani-compiler/main/install.sh | sh
#   sh install.sh [--prefix /usr/local]

set -e

REPO="enthusiasticgeek/vani-compiler"
BIN="vanic"
PREFIX="${INSTALL_PREFIX:-/usr/local}"

# ── parse args ────────────────────────────────────────────────────────────────
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="$2"; shift 2 ;;
    *)        echo "unknown option: $1" >&2; exit 1 ;;
  esac
done

DEST="$PREFIX/bin"

# ── detect platform ──────────────────────────────────────────────────────────
OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Linux)
    case "$ARCH" in
      x86_64)         ARCHIVE="vanic-linux-x86_64.tar.gz" ;;
      aarch64|arm64)  ARCHIVE="vanic-linux-aarch64.tar.gz" ;;
      *)              echo "Unsupported Linux arch: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  Darwin)
    case "$ARCH" in
      x86_64)         ARCHIVE="vanic-macos-x86_64.tar.gz" ;;
      arm64)          ARCHIVE="vanic-macos-aarch64.tar.gz" ;;
      *)              echo "Unsupported macOS arch: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  *)
    echo "Unsupported OS: $OS" >&2
    exit 1
    ;;
esac

# ── required toolchain (hard gate) ───────────────────────────────────────────
# vanic drives external tools: a C compiler (C backend + every final link),
# the LLVM tools lli / llc / opt (default backend), z3 (the SMT verifier)
# and an OpenMP runtime (`parallel for ... reduce` links libgomp on Linux,
# libomp on macOS). A missing one only surfaces later as a link or verifier
# failure, so refuse to install until all are present.
MISSING=""
need() { command -v "$1" >/dev/null 2>&1 || MISSING="$MISSING $1"; }
CC_BIN=""
for c in "${CC:-}" cc gcc clang; do
  if [ -n "$c" ] && command -v "$c" >/dev/null 2>&1; then CC_BIN="$c"; break; fi
done
[ -n "$CC_BIN" ] || MISSING="$MISSING c-compiler(cc/gcc/clang)"
need lli; need llc; need opt; need z3

if command -v llc >/dev/null 2>&1; then
  LLVM_MAJOR="$(llc --version 2>/dev/null | sed -n 's/.*LLVM version \([0-9][0-9]*\).*/\1/p' | head -1)"
  if [ -n "$LLVM_MAJOR" ] && [ "$LLVM_MAJOR" -lt 14 ]; then
    MISSING="$MISSING llvm>=14(found-$LLVM_MAJOR)"
  fi
fi

if [ -n "$CC_BIN" ]; then
  OMP_DIR="$(mktemp -d)"
  printf '#include <omp.h>\nint main(void){int s=0;\n#pragma omp parallel for reduction(+:s)\nfor(int i=0;i<8;i++) s+=i;\nreturn (s==28 && omp_get_max_threads()>0)?0:1;}\n' > "$OMP_DIR/t.c"
  OMP_FLAGS="-fopenmp"
  if [ "$OS" = "Darwin" ] && command -v brew >/dev/null 2>&1 && [ -d "$(brew --prefix libomp 2>/dev/null)" ]; then
    LIBOMP="$(brew --prefix libomp)"
    OMP_FLAGS="-Xpreprocessor -fopenmp -I$LIBOMP/include -L$LIBOMP/lib -lomp"
  fi
  # shellcheck disable=SC2086
  if ! "$CC_BIN" $OMP_FLAGS "$OMP_DIR/t.c" -o "$OMP_DIR/t" >/dev/null 2>&1 || ! "$OMP_DIR/t"; then
    if [ "$OS" = "Darwin" ]; then MISSING="$MISSING libomp"; else MISSING="$MISSING libgomp"; fi
  fi
  rm -rf "$OMP_DIR"
fi

if [ -n "$MISSING" ]; then
  echo "vanic needs these tools, which were not found or do not work:$MISSING" >&2
  echo "" >&2
  if [ "$OS" = "Darwin" ]; then
    echo "  brew install llvm z3 libomp" >&2
    echo "  export PATH=\"\$(brew --prefix llvm)/bin:\$PATH\"" >&2
  elif command -v apt-get >/dev/null 2>&1; then
    echo "  sudo apt-get install -y build-essential llvm clang z3 libgomp1" >&2
  elif command -v dnf >/dev/null 2>&1; then
    echo "  sudo dnf install -y gcc llvm clang z3 libgomp" >&2
  elif command -v pacman >/dev/null 2>&1; then
    echo "  sudo pacman -S --needed base-devel llvm clang z3" >&2
  elif command -v apk >/dev/null 2>&1; then
    echo "  sudo apk add build-base llvm clang z3 libgomp" >&2
  elif command -v zypper >/dev/null 2>&1; then
    echo "  sudo zypper install gcc llvm clang z3 libgomp1" >&2
  else
    echo "  install: a C compiler with OpenMP (gcc), LLVM >= 14 (lli, llc, opt) and z3" >&2
  fi
  echo "" >&2
  echo "Installation aborted; rerun this script once they are installed." >&2
  exit 1
fi
echo "Toolchain OK: $CC_BIN, LLVM ${LLVM_MAJOR:-?}, z3, OpenMP"

# ── fetch latest tag ─────────────────────────────────────────────────────────
if command -v curl >/dev/null 2>&1; then
  FETCH="curl -fsSL"
elif command -v wget >/dev/null 2>&1; then
  FETCH="wget -qO-"
else
  echo "curl or wget required" >&2; exit 1
fi

TAG="$($FETCH "https://api.github.com/repos/$REPO/releases/latest" \
     | grep '"tag_name"' | sed 's/.*"tag_name": *"\([^"]*\)".*/\1/')"

if [ -z "$TAG" ]; then
  echo "Could not determine latest release tag." >&2
  exit 1
fi

URL="https://github.com/$REPO/releases/download/$TAG/$ARCHIVE"
TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

echo "Downloading vanic $TAG ($ARCHIVE)…"
$FETCH "$URL" > "$TMPDIR/$ARCHIVE"
tar xzf "$TMPDIR/$ARCHIVE" -C "$TMPDIR"

# ── install ──────────────────────────────────────────────────────────────────
mkdir -p "$DEST"
install -m 755 "$TMPDIR/$BIN" "$DEST/$BIN"

echo "Installed $BIN $TAG → $DEST/$BIN"
echo ""
echo "Make sure $DEST is in your PATH, then run:"
echo "  vanic --version"
