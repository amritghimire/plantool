#!/usr/bin/env bash
# Build and package plantool for one or more targets. Each archive holds a single `plantool`
# binary (tar.gz keeps the exec bit; Windows gets plantool.exe in a zip). Writes dist/<archive>
# and appends to dist/SHA256SUMS.txt. Assumes web/dist is already built (npm run build in web/).
# On macOS, PLANTOOL_CODESIGN_IDENTITY signs the binary so firewall approvals survive updates, and
# APPLE_API_KEY (the .p8 contents), APPLE_API_KEY_ID and APPLE_API_ISSUER_ID also notarize it.
set -euo pipefail
cd "$(dirname "$0")/.."

targets=("$@")
if [ ${#targets[@]} -eq 0 ]; then
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) targets=(aarch64-apple-darwin) ;;
    Darwin-x86_64) targets=(x86_64-apple-darwin) ;;
    Linux-x86_64) targets=(x86_64-unknown-linux-gnu) ;;
    Linux-aarch64) targets=(aarch64-unknown-linux-gnu) ;;
    *) echo "unknown host; pass a target triple" >&2; exit 1 ;;
  esac
fi

plat_for() {
  case "$1" in
    aarch64-apple-darwin) echo darwin-arm64 ;;
    x86_64-apple-darwin) echo darwin-x64 ;;
    x86_64-unknown-linux-gnu|x86_64-unknown-linux-musl) echo linux-x64 ;;
    aarch64-unknown-linux-gnu|aarch64-unknown-linux-musl) echo linux-arm64 ;;
    x86_64-pc-windows-msvc) echo windows-x64 ;;
    *) echo "unsupported target $1" >&2; exit 1 ;;
  esac
}

[ -f web/dist/index.html ] || { echo "web/dist is missing; run: (cd web && npm ci && npm run build)" >&2; exit 1; }
mkdir -p dist
for target in "${targets[@]}"; do
  plat="$(plat_for "$target")"
  bin=plantool
  case "$plat" in windows-*) bin=plantool.exe ;; esac
  if command -v cross >/dev/null 2>&1 && [[ "$target" == *linux* ]] && [[ "$(uname -s)" != Linux || "$(uname -m)" != "${target%%-*}" ]]; then
    cross build --release --target "$target" -p plantool
  else
    cargo build --release --target "$target" -p plantool
  fi
  mkdir -p "dist/pkg/$plat"
  cp "target/$target/release/$bin" "dist/pkg/$plat/$bin"
  chmod +x "dist/pkg/$plat/$bin"
  if [[ "$plat" == darwin-* && -n "${PLANTOOL_CODESIGN_IDENTITY:-}" ]]; then
    codesign --force --options runtime --timestamp -s "$PLANTOOL_CODESIGN_IDENTITY" "dist/pkg/$plat/$bin"
    codesign --verify --strict "dist/pkg/$plat/$bin"
    if [ -n "${APPLE_API_KEY:-}" ]; then
      notary="$(mktemp -d)"
      printf '%s' "$APPLE_API_KEY" > "$notary/key.p8"
      (cd "dist/pkg/$plat" && zip -q "$notary/plantool.zip" "$bin")
      status="$(xcrun notarytool submit "$notary/plantool.zip" --key "$notary/key.p8" \
        --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER_ID" --wait --output-format json |
        plutil -extract status raw -)"
      rm -rf "$notary"
      [ "$status" = Accepted ] || { echo "notarization finished with status: $status" >&2; exit 1; }
    fi
  fi
  case "$plat" in
    windows-*)
      archive="plantool-$plat.zip"
      if command -v zip >/dev/null 2>&1; then
        (cd "dist/pkg/$plat" && zip -q "../../$archive" "$bin")
      elif command -v 7z >/dev/null 2>&1; then
        (cd "dist/pkg/$plat" && 7z a -tzip -bso0 -bsp0 "../../$archive" "$bin")
      else
        powershell -NoProfile -Command "Compress-Archive -Force -Path 'dist/pkg/$plat/$bin' -DestinationPath 'dist/$archive'"
      fi
      ;;
    *) archive="plantool-$plat.tar.gz"; tar -czf "dist/$archive" -C "dist/pkg/$plat" "$bin" ;;
  esac
  echo "packaged dist/$archive"
done
rm -rf dist/pkg
(cd dist && { command -v sha256sum >/dev/null && sha256sum plantool-* || shasum -a 256 plantool-*; } > SHA256SUMS.txt)
cat dist/SHA256SUMS.txt
