#!/usr/bin/env bash
# Render ios-mesa.cross from ios-mesa.cross.in with local tool paths (no personal paths committed).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:?Usage: render_mesa_cross.sh <output-cross-file>}"
CLT_BIN="${NX789J_CLT_BIN:-/opt/unixnu-linux/CommandLineTools/usr/bin}"
IOS_CLANG="${IOS_CLANG:-$SCRIPT_DIR/ios-clang}"
IOS_CLANGXX="${IOS_CLANGXX:-$SCRIPT_DIR/ios-clang++}"
AR_BIN="${AR_BIN:-$CLT_BIN/ar}"
STRIP_BIN="${STRIP_BIN:-$CLT_BIN/strip}"

python3 - "$SCRIPT_DIR/ios-mesa.cross.in" "$OUT" "$IOS_CLANG" "$IOS_CLANGXX" "$AR_BIN" "$STRIP_BIN" <<'PY'
import pathlib, sys
src, dst, c, cpp, ar, strip = sys.argv[1:]
txt = pathlib.Path(src).read_text(encoding="utf-8")
for k, v in (("@IOS_CLANG@", c), ("@IOS_CLANGXX@", cpp), ("@AR@", ar), ("@STRIP@", strip)):
    txt = txt.replace(k, v.replace("'", "\\'"))
pathlib.Path(dst).write_text(txt, encoding="utf-8")
PY
echo "Rendered Mesa cross-file: $OUT"
