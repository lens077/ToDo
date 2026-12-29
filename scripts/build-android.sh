#!/usr/bin/env bash
# 构建 Android 包。构建矩阵只保留 arm64-v8a 真机（见 AGENTS.md）：
# 包装脚本强制 `--target aarch64`，其余参数（--debug / --apk / --aab 等）原样
# 透传给 `tauri android build`。构建完成后自动用 debug keystore 签名：
# Android 7+ 强制 v2 签名，未签名包真机安装会报「损坏」；签名产物与
# SHA-256 落到 dist/virgo-<版本>-arm64-release-signed.apk。
#
# 用法：scripts/build-android.sh [--target aarch64] [--sign-only] [tauri android build 参数...]
#   --sign-only  跳过构建，直接给已有的未签名 release APK 补签名
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

target=aarch64
sign_only=0
forward=()

while [ $# -gt 0 ]; do
  case "$1" in
    --target|-t)
      if [ $# -lt 2 ]; then
        echo "error: --target 需要一个值；只支持 aarch64（arm64-v8a 真机）" >&2
        exit 2
      fi
      target=$2
      shift 2
      ;;
    --target=*)
      target=${1#*=}
      shift
      ;;
    --sign-only)
      sign_only=1
      shift
      ;;
    -h|--help)
      sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      forward+=("$1")
      shift
      ;;
  esac
done

# ── 签名：定位 apksigner → 给未签名 release APK 签名 → dist/ 产物 ────────
# 签名必须发生在构建之后：tauri 产出的 app-universal-release-unsigned.apk
# 没有任何签名（无 APK Signing Block），Android 7+ 直接拒绝安装。
UNSIGNED_GLOB="apps/desktop/src-tauri/gen/android/app/build/outputs/apk/*/release/app-universal-release-unsigned.apk"

sign_release_apk() {
  local unsigned_apk
  unsigned_apk=$(ls $UNSIGNED_GLOB 2>/dev/null | head -1 || true)
  if [ -z "$unsigned_apk" ]; then
    echo "error: 未找到未签名 release APK（$UNSIGNED_GLOB）" >&2
    echo "先跑一次构建，再执行本步骤。" >&2
    return 1
  fi

  # apksigner：优先 ANDROID_HOME / ANDROID_SDK_ROOT，兜底常见安装位置，
  # 取 build-tools 里版本最高者（与 verification-log 的签名配方一致）。
  local apksigner_bin="" base newest
  for base in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/android/sdk" "$HOME/Library/Android/sdk"; do
    [ -n "$base" ] && [ -d "$base/build-tools" ] || continue
    newest=$(ls -1 "$base/build-tools" 2>/dev/null | sort -V | tail -1)
    if [ -n "$newest" ] && [ -x "$base/build-tools/$newest/apksigner" ]; then
      apksigner_bin="$base/build-tools/$newest/apksigner"
      break
    fi
  done
  if [ -z "$apksigner_bin" ]; then
    echo "error: 找不到 apksigner；请设置 ANDROID_HOME（如 ~/android/sdk）" >&2
    return 1
  fi

  local keystore="${ANDROID_KEYSTORE:-$HOME/.android/debug.keystore}"
  if [ ! -f "$keystore" ]; then
    echo "error: 找不到 Android debug keystore：$keystore" >&2
    echo "生成：keytool -genkeypair -v -keystore $keystore -alias androiddebugkey \\" >&2
    echo "      -keyalg RSA -keysize 2048 -validity 10000 -storepass android -keypass android -dname 'CN=Android Debug'" >&2
    return 1
  fi

  local version
  version=$(grep -m1 '"version"' "$ROOT/apps/desktop/src-tauri/tauri.conf.json" \
    | sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
  if [ -z "$version" ]; then
    echo "error: 读不到版本号（apps/desktop/src-tauri/tauri.conf.json 的 version 字段）" >&2
    return 1
  fi

  local signed="dist/virgo-${version}-arm64-release-signed.apk"
  mkdir -p dist
  "$apksigner_bin" sign \
    --ks "$keystore" \
    --ks-key-alias androiddebugkey \
    --ks-pass pass:android \
    --key-pass pass:android \
    --out "$signed" \
    "$unsigned_apk"
  "$apksigner_bin" verify --print-certs "$signed"
  (cd "$ROOT" && shasum -a 256 "$signed" > "$signed.sha256")
  # macOS Bash 3.2 may consume adjacent UTF-8 punctuation as part of a variable name.
  echo "签名完成：${ROOT}/${signed}（+ ${signed}.sha256）"
}

if [ "$sign_only" = 1 ]; then
  cd "$ROOT"
  sign_release_apk
  exit 0
fi

if [ "$target" != "aarch64" ]; then
  echo "error: 只支持 arm64-v8a 真机（--target aarch64），收到 --target $target" >&2
  echo "原因：构建矩阵只为真机发布一个 ABI；armv7 / i686 / x86_64 不在发布范围，" >&2
  echo "多 ABI 会让 APK 体积与真机验证成本翻倍。" >&2
  echo "如需模拟器调试，请直接用 pnpm --filter @todo/desktop tauri android build，不要走发布脚本。" >&2
  exit 2
fi

if command -v rustup >/dev/null 2>&1; then
  if ! rustup target list --installed | grep -qx "aarch64-linux-android"; then
    echo "error: Rust target 未安装：aarch64-linux-android" >&2
    echo "运行：rustup target add aarch64-linux-android" >&2
    exit 1
  fi
fi

cd "$ROOT"
echo "构建 Android arm64-v8a（aarch64）"
cmd=(pnpm --filter @todo/desktop tauri android build --target aarch64)
if [ ${#forward[@]} -gt 0 ]; then
  cmd+=("${forward[@]}")
fi
"${cmd[@]}"

# --debug 构建由 gradle 用 debug keystore 自签名，无需再走 apksigner。
if printf '%s\n' "${forward[@]:-}" | grep -qx -- '--debug'; then
  echo "note: --debug 构建由 gradle 自签名，跳过签名步骤"
else
  sign_release_apk
fi
