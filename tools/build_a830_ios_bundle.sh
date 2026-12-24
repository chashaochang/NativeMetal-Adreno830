#!/usr/bin/env bash
# Build & ldid-sign NativeAdrenoMetal.bundle for NX789J (Adreno 830 / Gen8 0x44050001 / iOS 26.6.2).
#
# Required environment variables (see README_NX789J_A830.md for prerequisites):
#   MESA_SRC          Path to Mesa source tree (tested on commit 85fda3b)
#   MESA_BUILD        Path to Mesa cross-build directory (containing libfreedreno_ir3.a etc.)
#   SYSROOT           Path to arm64e iOS 26.0 syslibroot (tbd/headers/frameworks)
#   IOS_CLANG         Wrapper compiling C for arm64e-apple-ios26.0
#   IOS_CLANGXX       Wrapper compiling C++ for arm64e-apple-ios26.0
#   RUST_TARGET_SPEC  Path to arm64e-apple-ios-pauth.json target spec
#
# Optional environment variables:
#   NM_DIR            NativeMetal repo root (default: auto-detected from script location)
#   CLT_BIN           Apple CommandLineTools/usr/bin compatible dir (default: /opt/unixnu-linux/CommandLineTools/usr/bin)
#   LLVM_BIN          LLVM bin dir containing llvm-ar (default: /opt/unixnu-linux/llvm/bin)
#   LDID              Path to real Procursus ldid (default: $(command -v ldid))
#   OUT_DIR           Output directory for NativeAdrenoMetal.bundle (default: $NM_DIR/out/a830-ios26)
#   WORK_DIR          Scratch object/cargo build directory (default: /tmp/nm-a830-build)
#   JOBS              Parallel compile jobs (default: 4)
#   CARGO_JOBS        Parallel cargo jobs (default: 2)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NM_DIR="${NM_DIR:-$(cd "$SCRIPT_DIR/.." && pwd)}"
CLT_BIN="${CLT_BIN:-/opt/unixnu-linux/CommandLineTools/usr/bin}"
LLVM_BIN="${LLVM_BIN:-/opt/unixnu-linux/llvm/bin}"
LDID="${LDID:-$(command -v ldid || true)}"
OUT_DIR="${OUT_DIR:-$NM_DIR/out/a830-ios26}"
WORK_DIR="${WORK_DIR:-/tmp/nm-a830-build}"
JOBS="${JOBS:-4}"
CARGO_JOBS="${CARGO_JOBS:-2}"
BUNDLE="$OUT_DIR/NativeAdrenoMetal.bundle"

for var in MESA_SRC MESA_BUILD SYSROOT IOS_CLANG IOS_CLANGXX RUST_TARGET_SPEC; do
    if [ -z "${!var:-}" ]; then
        echo "ERROR: Missing required env var: $var (see README_NX789J_A830.md)" >&2
        exit 1
    fi
done
if [ -z "$LDID" ] || [ ! -x "$LDID" ]; then
    echo "ERROR: Missing executable ldid (set LDID=/path/to/ldid; Linux codesign is a no-op stub!)" >&2
    exit 1
fi
for d in "$NM_DIR" "$MESA_SRC" "$MESA_BUILD" "$SYSROOT" "$CLT_BIN"; do
    [ -d "$d" ] || { echo "ERROR: Directory not found: $d" >&2; exit 1; }
done
for f in "$IOS_CLANG" "$IOS_CLANGXX" "$RUST_TARGET_SPEC"; do
    [ -f "$f" ] || { echo "ERROR: File not found: $f" >&2; exit 1; }
done

MESA_LIBS="$MESA_BUILD/src/freedreno/ir3/libfreedreno_ir3.a \
$MESA_BUILD/src/freedreno/isa/libir3encode.a \
$MESA_BUILD/src/freedreno/isa/libir3decode.a \
$MESA_BUILD/src/freedreno/common/libfreedreno_common.a \
$MESA_BUILD/src/compiler/nir/libnir.a \
$MESA_BUILD/src/compiler/isaspec/libisaspec.a \
$MESA_BUILD/src/compiler/libcompiler.a \
$MESA_BUILD/src/util/libmesa_util.a \
$MESA_BUILD/src/c11/impl/libmesa_util_c11.a \
$MESA_BUILD/src/util/libmesa_util_simd.a \
$MESA_BUILD/src/util/blake3/libblake3.a"

for lib in $MESA_LIBS; do
    [ -f "$lib" ] || { echo "ERROR: Missing Mesa static library: $lib" >&2; exit 1; }
done

mkdir -p "$WORK_DIR/air" "$WORK_DIR/pm4" "$WORK_DIR/target" "$BUNDLE"

echo "=== [1/4] Cross-compile Rust native-metal-v2-ffi (arm64e-apple-ios-pauth) ==="
export PATH="$HOME/.cargo/bin:$LLVM_BIN:/usr/bin:/bin"
export IPHONEOS_DEPLOYMENT_TARGET=26.0
export CC_arm64e_apple_ios_pauth="$IOS_CLANG"
export CFLAGS_arm64e_apple_ios_pauth="-target arm64e-apple-ios26.0 -isysroot $SYSROOT"
export AR_arm64e_apple_ios_pauth="$LLVM_BIN/llvm-ar"
export RUSTFLAGS="-Zpointer-authentication=+calls,+return-addresses,+auth-traps,+intrinsics"

cargo +nightly build --release -j"$CARGO_JOBS" \
    --manifest-path "$NM_DIR/Cargo.toml" \
    -p native-metal-v2-ffi \
    --target "$RUST_TARGET_SPEC" \
    -Zjson-target-spec -Zbuild-std=std,panic_unwind \
    --target-dir "$WORK_DIR/target"

RUST_LIB="$WORK_DIR/target/arm64e-apple-ios-pauth/release/libnative_metal_v2_ffi.a"
[ -f "$RUST_LIB" ] || { echo "ERROR: Missing Rust static lib: $RUST_LIB" >&2; exit 1; }

AIR_FLAGS="-std=c++20 -O2 -DNDEBUG -DNM_AIR_HAS_MESA=1 \
-DHAVE_FUNC_ATTRIBUTE_PACKED=1 -DMESA_DEBUG=0 \
-DUTIL_ARCH_LITTLE_ENDIAN=1 -DUTIL_ARCH_BIG_ENDIAN=0 \
-DHAVE_PTHREAD=1 -DHAVE_TIMESPEC_GET=1 -DHAVE_STRUCT_TIMESPEC=1 \
-I$NM_DIR/cpp/air-to-nir/include \
-I$NM_DIR/cpp/air-to-nir/src \
-I$MESA_SRC/include \
-I$MESA_SRC/src \
-I$MESA_SRC/src/compiler/nir \
-I$MESA_SRC/src/freedreno \
-I$MESA_SRC/src/freedreno/common \
-I$MESA_SRC/src/freedreno/ir3 \
-I$MESA_SRC/src/freedreno/isa \
-I$MESA_SRC/src/freedreno/registers \
-I$MESA_BUILD/src \
-I$MESA_BUILD/src/compiler \
-I$MESA_BUILD/src/compiler/nir \
-I$MESA_BUILD/src/freedreno/common \
-I$MESA_BUILD/src/freedreno/ir3 \
-I$MESA_BUILD/src/freedreno/isa \
-I$MESA_BUILD/src/freedreno/registers/adreno \
-I$MESA_BUILD/src/util \
-I$MESA_BUILD/src/util/format"

PM4_FLAGS="-std=c++20 -O2 -DNDEBUG -DNM_PM4_CHIP=A8XX \
-I$NM_DIR/schema/include \
-I$NM_DIR/cpp/pm4-a740/include \
-I$NM_DIR/cpp/pm4-a740/third_party/mesa-registers/generated"

echo "=== [2/4] Cross-compile cpp/air-to-nir & cpp/pm4-a740 (A8XX, arm64e) ==="
printf "%s\n" "$NM_DIR"/cpp/air-to-nir/src/*.cpp | xargs -P "$JOBS" -I {} bash -c \
    "b=\$(basename \"{}\" .cpp); obj=\"$WORK_DIR/air/\$b.o\"; if [ ! -f \"\$obj\" ] || [ \"{}\" -nt \"\$obj\" ]; then \"$IOS_CLANGXX\" $AIR_FLAGS -c \"{}\" -o \"\$obj\"; fi"

printf "%s\n" "$NM_DIR"/cpp/pm4-a740/src/*.cpp | xargs -P "$JOBS" -I {} bash -c \
    "b=\$(basename \"{}\" .cpp); obj=\"$WORK_DIR/pm4/\$b.o\"; if [ ! -f \"\$obj\" ] || [ \"{}\" -nt \"\$obj\" ]; then \"$IOS_CLANGXX\" $PM4_FLAGS -c \"{}\" -o \"\$obj\"; fi"

echo "=== [3/4] Cross-compile objc/NativeAdrenoMetalV2.mm (arm64e, A830 0x44050001) ==="
REBUILD_OBJC=0
if [ ! -f "$WORK_DIR/NativeAdrenoMetalV2.o" ] || \
   [ "$NM_DIR/objc/NativeAdrenoMetalV2/NativeAdrenoMetalV2.mm" -nt "$WORK_DIR/NativeAdrenoMetalV2.o" ]; then
    REBUILD_OBJC=1
else
    for hdr in "$NM_DIR/objc/NativeAdrenoMetalV2/"*.h; do
        if [ -f "$hdr" ] && [ "$hdr" -nt "$WORK_DIR/NativeAdrenoMetalV2.o" ]; then
            REBUILD_OBJC=1
            break
        fi
    done
fi
if [ "$REBUILD_OBJC" -eq 1 ]; then
    "$IOS_CLANGXX" -std=c++20 -O2 -fobjc-arc -Wno-deprecated-declarations -DNDEBUG \
        -DNM_PM4_CHIP=A8XX -DNM_DEFAULT_CHIP_ID=0x44050001u \
        -I"$NM_DIR/schema/include" \
        -I"$NM_DIR/cpp/pm4-a740/include" \
        -I"$NM_DIR/cpp/pm4-a740/third_party/mesa-registers/generated" \
        -I"$NM_DIR/cpp/air-to-nir/include" \
        -I"$NM_DIR/cpp/compiler-shim/include" \
        -I"$NM_DIR/objc/NativeAdrenoMetalV2" \
        -x objective-c++ -c "$NM_DIR/objc/NativeAdrenoMetalV2/NativeAdrenoMetalV2.mm" \
        -o "$WORK_DIR/NativeAdrenoMetalV2.o"
fi

echo "=== [4/4] Link, Sign (ldid -S) & Verify NativeAdrenoMetal.bundle ==="
"$CLT_BIN/ld" -bundle -arch arm64e -platform_version ios 26.0 26.0 \
    -syslibroot "$SYSROOT" \
    -L"$SYSROOT/usr/lib" \
    -F"$SYSROOT/System/Library/Frameworks" \
    -dead_strip \
    "$WORK_DIR/NativeAdrenoMetalV2.o" \
    "$WORK_DIR"/pm4/*.o "$WORK_DIR"/air/*.o "$RUST_LIB" \
    $MESA_LIBS \
    -lz -lc++ -lobjc \
    -framework Foundation -framework Metal -framework IOSurface -framework IOKit -framework CoreFoundation \
    -lSystem \
    -o "$WORK_DIR/NativeAdrenoMetal"

"$CLT_BIN/strip" -x "$WORK_DIR/NativeAdrenoMetal"
cp "$WORK_DIR/NativeAdrenoMetal" "$BUNDLE/NativeAdrenoMetal"
"$LDID" -Cadhoc -Hsha256 -S -Iorg.blu-sharky.NativeAdrenoMetal "$BUNDLE/NativeAdrenoMetal"

cat > "$BUNDLE/Info.plist" << 'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key>
	<string>NativeAdrenoMetal</string>
	<key>CFBundleIdentifier</key>
	<string>org.blu-sharky.NativeAdrenoMetal</string>
	<key>CFBundlePackageType</key>
	<string>BNDL</string>
	<key>CFBundleShortVersionString</key>
	<string>1.0</string>
	<key>CFBundleVersion</key>
	<string>1</string>
	<key>MetalPluginClassName</key>
	<string>NativeAdrenoMetalDevice</string>
	<key>MinimumOSVersion</key>
	<string>26.0</string>
	<key>NSPrincipalClass</key>
	<string>NativeAdrenoMetalDevice</string>
</dict>
</plist>
PLIST
: > "$BUNDLE/NativeAdrenoMetal.publish"
chmod 0644 "$BUNDLE/NativeAdrenoMetal.publish"

"$CLT_BIN/otool" -hv "$BUNDLE/NativeAdrenoMetal"
"$CLT_BIN/otool" -L "$BUNDLE/NativeAdrenoMetal"
if "$CLT_BIN/otool" -L "$BUNDLE/NativeAdrenoMetal" | grep -qiE "PrivateFrameworks|vulkan|freedreno|turnip|gallium|metal2vulkan"; then
    echo "ERROR: forbidden linkage in NativeAdrenoMetal.bundle!" >&2
    exit 1
fi
ls -lh "$BUNDLE/NativeAdrenoMetal"
echo "NM_A830_IOS_BUNDLE_BUILT_OK: $BUNDLE"
