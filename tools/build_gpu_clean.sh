#!/usr/bin/env bash
# Clean deterministic Linux cross-build for NativeAdrenoMetal.bundle (Adreno 830 / iOS 26.6.2).
# Uses PYTHONHASHSEED=0 so Mesa isaspec generation is reproducible without historical order.json
# or -ffile-prefix-map hacks.
#
# Required env vars:
#   NATIVE_METAL_BASE   Path to clean upstream UniXNU/NativeMetal checkout at 9ab2d5afa41a32601cbdb9a6d870a22409c403e9
#   MESA_BASE           Path to clean upstream Mesa checkout at 85fda3b36405bcaea8bffc64aa4f2651dc90770d
#   NM_PATCHES_DIR      Path to candidate NativeMetal repo patches/ dir
#   NX789J_SDK          Path to user-supplied Apple iPhoneOS SDK (with .tbd files)
#
# Optional env vars:
#   NX789J_LLVM_BIN     default: /opt/unixnu-linux/llvm/bin
#   NX789J_CLT_BIN      default: /opt/unixnu-linux/CommandLineTools/usr/bin
#   MESON_BIN           default: meson (tested with Meson 1.7.2)
#   LDID                default: $(command -v ldid)
#   OUT_DIR             default: $PWD/out-a830-bundle
#   JOBS                default: 4
#   CARGO_JOBS          default: 2
#   CARGO_NET_OFFLINE   default: false
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NATIVE_METAL_BASE="${NATIVE_METAL_BASE:?Set NATIVE_METAL_BASE to NativeMetal git checkout (9ab2d5a)}"
MESA_BASE="${MESA_BASE:?Set MESA_BASE to Mesa git checkout (85fda3b)}"
NM_PATCHES_DIR="${NM_PATCHES_DIR:?Set NM_PATCHES_DIR to candidate NativeMetal patches/ dir}"
export NX789J_SDK="${NX789J_SDK:?Set NX789J_SDK to Apple iPhoneOS SDK path}"
export NX789J_LLVM_BIN="${NX789J_LLVM_BIN:-/opt/unixnu-linux/llvm/bin}"
export NX789J_CLT_BIN="${NX789J_CLT_BIN:-/opt/unixnu-linux/CommandLineTools/usr/bin}"
MESON_BIN="${MESON_BIN:-meson}"
LDID="${LDID:-$(command -v ldid || true)}"
OUT_DIR="${OUT_DIR:-$PWD/out-a830-bundle}"
JOBS="${JOBS:-4}"
CARGO_JOBS="${CARGO_JOBS:-2}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-false}"
export PYTHONHASHSEED=0
export PYTHONDONTWRITEBYTECODE=1
export MESA_GIT_SHA1_OVERRIDE=85fda3b364

if [ -z "$LDID" ] || [ ! -x "$LDID" ]; then
    echo "ERROR: Set LDID to executable Procursus ldid (Linux codesign is a no-op stub)." >&2
    exit 1
fi

TMP_WORK="$(mktemp -d "${TMPDIR:-/tmp}/nm-a830-clean.XXXXXXXX")"
trap 'rm -rf -- "$TMP_WORK"' EXIT

export NX789J_SYSROOT="$TMP_WORK/syslibroot"
python3 -B "$SCRIPT_DIR/gen_syslibroot_stubs.py" \
    --sdk "$NX789J_SDK" \
    --sysroot "$NX789J_SYSROOT" \
    --work "$TMP_WORK/stub-gen" \
    --clang "$NX789J_LLVM_BIN/clang" \
    --ld "$NX789J_CLT_BIN/ld"

mkdir -p "$TMP_WORK/nm" "$TMP_WORK/mesa"
git -C "$NATIVE_METAL_BASE" archive 9ab2d5afa41a32601cbdb9a6d870a22409c403e9 | tar xf - -C "$TMP_WORK/nm"
git -C "$MESA_BASE" archive 85fda3b36405bcaea8bffc64aa4f2651dc90770d | tar xf - -C "$TMP_WORK/mesa"

git -C "$TMP_WORK/nm" apply --no-index --whitespace=nowarn "$NM_PATCHES_DIR/NativeMetal.patch"
git -C "$TMP_WORK/mesa" apply --no-index --whitespace=nowarn "$NM_PATCHES_DIR/Mesa.patch"

python3 -B "$NM_PATCHES_DIR/shaders/build_headers.py" "$TMP_WORK/headers"
cp "$TMP_WORK/headers/"*.h "$TMP_WORK/nm/objc/NativeAdrenoMetalV2/"

CROSS_FILE="$TMP_WORK/ios-mesa.cross"
IOS_CLANG="$SCRIPT_DIR/ios-clang" IOS_CLANGXX="$SCRIPT_DIR/ios-clang++" \
    bash "$SCRIPT_DIR/render_mesa_cross.sh" "$CROSS_FILE"

export PATH="$NX789J_CLT_BIN:$NX789J_LLVM_BIN:$PATH"
"$MESON_BIN" setup "$TMP_WORK/mesabuild" "$TMP_WORK/mesa" \
    --cross-file "$CROSS_FILE" \
    --wrap-mode=nodownload \
    --buildtype=release \
    -Db_ndebug=true \
    -Dgallium-drivers= -Dvulkan-drivers= -Dplatforms= \
    -Dglx=disabled -Degl=disabled -Dgbm=disabled \
    -Dopengl=false -Dgles1=disabled -Dgles2=disabled \
    -Dllvm=disabled -Dshared-glapi=disabled -Dxmlconfig=disabled \
    -Dshader-cache=disabled -Dtools=freedreno -Dbuild-tests=false \
    -Dvideo-codecs= -Dlibunwind=disabled -Dlmsensors=disabled \
    -Dvalgrind=disabled -Dexpat=disabled -Dzstd=disabled -Dzlib=disabled

ninja -j"$JOBS" -C "$TMP_WORK/mesabuild" \
    src/freedreno/ir3/libfreedreno_ir3.a \
    src/freedreno/isa/libir3encode.a \
    src/freedreno/isa/libir3decode.a \
    src/freedreno/common/libfreedreno_common.a \
    src/compiler/nir/libnir.a \
    src/compiler/isaspec/libisaspec.a \
    src/compiler/libcompiler.a \
    src/util/libmesa_util.a \
    src/c11/impl/libmesa_util_c11.a \
    src/util/libmesa_util_simd.a \
    src/util/blake3/libblake3.a

NM_DIR="$TMP_WORK/nm" \
MESA_SRC="$TMP_WORK/mesa" \
MESA_BUILD="$TMP_WORK/mesabuild" \
SYSROOT="$NX789J_SYSROOT" \
IOS_CLANG="$SCRIPT_DIR/ios-clang" \
IOS_CLANGXX="$SCRIPT_DIR/ios-clang++" \
RUST_TARGET_SPEC="$SCRIPT_DIR/arm64e-apple-ios-pauth.json" \
CLT_BIN="$NX789J_CLT_BIN" \
LLVM_BIN="$NX789J_LLVM_BIN" \
LDID="$LDID" \
WORK_DIR="$TMP_WORK/nm-work" \
OUT_DIR="$OUT_DIR" \
JOBS="$JOBS" \
CARGO_JOBS="$CARGO_JOBS" \
    bash "$SCRIPT_DIR/build_a830_ios_bundle.sh"

echo "CLEAN_GPU_BUILD_OK: $OUT_DIR/NativeAdrenoMetal.bundle/NativeAdrenoMetal"
