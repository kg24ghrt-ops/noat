#!/usr/bin/env bash
# tools/ci_native_binaries.sh - Build the Rust cdylib (libnoat_android.so)
# for Android ABIs. Produces jniLibs-ready binaries plus metadata.
#
# Kotlin loads "noat_android" via System.loadLibrary(), so the APK must
# package libnoat_android.so (the Rust cdylib), NOT the legacy C++
# libpaper-engine.so.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

OUT_DIR="ci-out/native-binaries"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

# Source commit for provenance.
SOURCE_COMMIT="$(git rev-parse HEAD)"
echo "[ci_native_binaries] Source commit: $SOURCE_COMMIT"

# Required JNI exports from PaperLib.kt (must match exactly).
REQUIRED_JNI_EXPORTS=(
  "Java_com_example_noat_PaperLib_paperInitWithSurface"
  "Java_com_example_noat_PaperLib_paperSetQuality"
  "Java_com_example_noat_PaperLib_paperSetLight"
  "Java_com_example_noat_PaperLib_paperSetMaterial"
  "Java_com_example_noat_PaperLib_paperSetSize"
  "Java_com_example_noat_PaperLib_paperSetAssetManager"
  "Java_com_example_noat_PaperLib_paperShapeText"
  "Java_com_example_noat_PaperLib_paperTextPrepareAtlas"
  "Java_com_example_noat_PaperLib_paperTextSetAtlas"
  "Java_com_example_noat_PaperLib_paperTextUploadInstances"
  "Java_com_example_noat_PaperLib_paperTextClearInstances"
  "Java_com_example_noat_PaperLib_paperResize"
  "Java_com_example_noat_PaperLib_paperRenderFrame"
  "Java_com_example_noat_PaperLib_paperGetInfo"
  "Java_com_example_noat_PaperLib_paperShutdown"
  "Java_com_example_noat_PaperLib_paperTextInsert"
  "Java_com_example_noat_PaperLib_paperTextBackspace"
  "Java_com_example_noat_PaperLib_paperTextEnter"
  "Java_com_example_noat_PaperLib_paperTextMoveLeft"
  "Java_com_example_noat_PaperLib_paperTextMoveRight"
  "Java_com_example_noat_PaperLib_paperTextMoveUp"
  "Java_com_example_noat_PaperLib_paperTextMoveDown"
  "Java_com_example_noat_PaperLib_paperTextMoveToLineStart"
  "Java_com_example_noat_PaperLib_paperTextMoveToLineEnd"
  "Java_com_example_noat_PaperLib_paperTextSetCursor"
  "Java_com_example_noat_PaperLib_paperTextGetCursorX"
  "Java_com_example_noat_PaperLib_paperTextGetCursorY"
  "Java_com_example_noat_PaperLib_paperTextGetCursorLine"
  "Java_com_example_noat_PaperLib_paperTextSetComposing"
  "Java_com_example_noat_PaperLib_paperTextClearComposing"
  "Java_com_example_noat_PaperLib_paperTextGetDocument"
  "Java_com_example_noat_PaperLib_paperTextGetCursorCluster"
  "Java_com_example_noat_PaperLib_paperTextDeleteForward"
  "Java_com_example_noat_PaperLib_paperTextSetEditorSnapshot"
)

# Metadata output.
METADATA_FILE="$OUT_DIR/binaries-metadata.json"
echo "{" > "$METADATA_FILE"
echo "  \"source_commit\": \"$SOURCE_COMMIT\"," >> "$METADATA_FILE"
echo "  \"library\": \"noat_android\"," >> "$METADATA_FILE"
echo "  \"engine\": \"rust\"," >> "$METADATA_FILE"
echo "  \"binaries\": [" >> "$METADATA_FILE"

# Build for each ABI.
FIRST=true
for TARGET_ABI in aarch64-linux-android x86_64-linux-android; do
  case "$TARGET_ABI" in
    aarch64-linux-android) ANDROID_ABI="arm64-v8a" ;;
    x86_64-linux-android)  ANDROID_ABI="x86_64" ;;
    *) ANDROID_ABI="$TARGET_ABI" ;;
  esac

  echo "[ci_native_binaries] Building libnoat_android.so for $ANDROID_ABI ($TARGET_ABI)"

  BUILD_DIR="$OUT_DIR/build-$ANDROID_ABI"
  rm -rf "$BUILD_DIR"
  mkdir -p "$BUILD_DIR"

  # Locate Android NDK.
  NDK="${ANDROID_NDK_ROOT:-${ANDROID_NDK_HOME:-${ANDROID_NDK:-}}}"
  if [ -z "$NDK" ] || [ ! -d "$NDK" ]; then
    echo "[ci_native_binaries] ERROR: ANDROID_NDK_ROOT not set" >&2
    exit 1
  fi

  AARCH64_LINKER="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android31-clang"
  X86_64_LINKER="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android31-clang"
  if [ "$TARGET_ABI" = "aarch64-linux-android" ]; then
    LINKER="$AARCH64_LINKER"
  else
    LINKER="$X86_64_LINKER"
  fi
  if [ ! -f "$LINKER" ]; then
    echo "[ci_native_binaries] ERROR: linker not found at $LINKER" >&2
    exit 1
  fi

  export CARGO_TARGET_${TARGET_ABI//-/_}_LINKER="$LINKER"
  # CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER / CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER

  SO_FILE="rust/target/${TARGET_ABI}/release/libnoat_android.so"

  cargo build --release --package noat-android --target "$TARGET_ABI" \
    --manifest-path rust/Cargo.toml

  if [ ! -f "$SO_FILE" ]; then
    echo "[ci_native_binaries] ERROR: libnoat_android.so not found for $TARGET_ABI" >&2
    exit 1
  fi

  # Validate architecture.
  echo "[ci_native_binaries] Validating $ANDROID_ABI binary:"
  file "$SO_FILE"
  case "$TARGET_ABI" in
    aarch64-linux-android) file "$SO_FILE" | grep -q "aarch64" || { echo "ERROR: not an aarch64 ELF" >&2; exit 1; } ;;
    x86_64-linux-android)  file "$SO_FILE" | grep -q "x86-64" || { echo "ERROR: not an x86-64 ELF" >&2; exit 1; } ;;
  esac

  # Validate JNI exports in the dynamic symbol table.
  echo "[ci_native_binaries] Validating JNI exports for $ANDROID_ABI:"
  LLVM_NM="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-nm"
  DYN_SYMS="$("$LLVM_NM" --dynamic --defined-only "$SO_FILE" | grep "Java_com_example_noat_PaperLib_" || true)"
  echo "$DYN_SYMS" | sed 's/^/  /'

  MISSING=0
  for sym in "${REQUIRED_JNI_EXPORTS[@]}"; do
    if ! echo "$DYN_SYMS" | grep -q "^[0-9a-fA-F]* T $sym$"; then
      echo "[ci_native_binaries] ERROR: Missing required JNI export: $sym" >&2
      MISSING=1
    fi
  done
  if [ "$MISSING" -ne 0 ]; then
    echo "[ci_native_binaries] FAIL: One or more required JNI exports missing for $ANDROID_ABI" >&2
    exit 1
  fi
  echo "[ci_native_binaries] All required JNI exports verified for $ANDROID_ABI"

  # Compute SHA-256.
  SHA256="$(sha256sum "$SO_FILE" | awk '{print $1}')"
  echo "[ci_native_binaries] SHA-256 ($ANDROID_ABI): $SHA256"

  # Copy to jniLibs structure as libnoat_android.so (matching Kotlin loadLibrary).
  JNI_DIR="$OUT_DIR/jniLibs/$ANDROID_ABI"
  mkdir -p "$JNI_DIR"
  cp "$SO_FILE" "$JNI_DIR/libnoat_android.so"

  # Append metadata.
  if [ "$FIRST" = true ]; then
    FIRST=false
  else
    echo "," >> "$METADATA_FILE"
  fi
  echo "    {" >> "$METADATA_FILE"
  echo "      \"abi\": \"$ANDROID_ABI\"," >> "$METADATA_FILE"
  echo "      \"target\": \"$TARGET_ABI\"," >> "$METADATA_FILE"
  echo "      \"path\": \"jniLibs/$ANDROID_ABI/libnoat_android.so\"," >> "$METADATA_FILE"
  echo "      \"sha256\": \"$SHA256\"" >> "$METADATA_FILE"
  echo "    }" >> "$METADATA_FILE"
done

echo "  ]" >> "$METADATA_FILE"
echo "}" >> "$METADATA_FILE"

echo "[ci_native_binaries] Done. Rust binaries in $OUT_DIR/jniLibs/"
ls -laR "$OUT_DIR/jniLibs/"
