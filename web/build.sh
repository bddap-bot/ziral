#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(dirname "$here")
if [[ $# == 0 ]]; then
  out=$here/dist
elif [[ $# == 1 && $1 == --dev ]]; then
  out=$here/dev
else
  echo "Usage: web/build.sh [--dev]" >&2
  exit 2
fi

want=$(sed -n 's/^wasm-bindgen = "=\(.*\)"$/\1/p' "$root/Cargo.toml")
[ -n "$want" ] || { echo "Cargo.toml no longer pins wasm-bindgen exactly" >&2; exit 1; }
got=$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2 || true)
if [ "$got" != "$want" ]; then
  echo "wasm-bindgen $want required, found ${got:-none}; cargo install --locked wasm-bindgen-cli --version $want" >&2
  exit 1
fi

cd "$root"
endpoint=${ZIRAL_RECORDS_ENDPOINT:-$(cat "$here/records-endpoint")}
[[ "$endpoint" =~ ^[a-f0-9]{64}$ ]] || { echo "Invalid records endpoint" >&2; exit 1; }
export ZIRAL_BUILD_TAG=${GITHUB_SHA:-$(git rev-parse HEAD)}
cargo build --release --target wasm32-unknown-unknown
rm -rf "$out"
wasm-bindgen --target web --no-typescript --remove-name-section \
  --out-dir "$out" --out-name ziral \
  "${CARGO_TARGET_DIR:-$root/target}/wasm32-unknown-unknown/release/ziral.wasm"
# Bindgen also emits JavaScript snippets. Regenerate those on every build and
# reuse only the expensive Binaryen result, keyed by its actual input and recipe.
if [[ $# == 0 ]]; then
  wasm=$out/ziral_bg.wasm
  cache=${CARGO_TARGET_DIR:-$root/target}/ziral-web
  mkdir -p "$cache"
  key=$(sha256sum "$wasm" "$here/build.sh" "$(command -v wasm-opt)" | sha256sum | cut -d' ' -f1)
  optimized=$cache/$key.wasm
  if [[ -f "$optimized" ]]; then
    echo "Reusing optimized game module"
    cp "$optimized" "$wasm"
    touch "$optimized"
  else
    # Deduplicate first so optimization visits each repeated body once.
    wasm-opt "$wasm" --duplicate-function-elimination -o "$wasm"
    BINARYEN_CORES=6 wasm-opt "$wasm" -O2 --duplicate-function-elimination -o "$wasm"
    staged=$(mktemp "$cache/.optimized.XXXXXXXX")
    trap 'rm -f "$staged"' EXIT
    cp "$wasm" "$staged"
    mv "$staged" "$optimized"
    # Keep the previous build too, for switching back after a trial edit.
    previous=
    for file in "$cache"/*.wasm; do
      [[ "$file" != "$optimized" && "$file" =~ /[a-f0-9]{64}\.wasm$ ]] || continue
      if [[ -z "$previous" || "$file" -nt "$previous" ]]; then
        if [[ -n "$previous" ]]; then rm -f "$previous"; fi
        previous=$file
      else
        rm -f "$file"
      fi
    done
  fi
fi
CC_wasm32_unknown_unknown=clang NIX_HARDENING_ENABLE='' cargo build --release --target wasm32-unknown-unknown --manifest-path web/transport/Cargo.toml
wasm-bindgen --target web --no-typescript --out-dir "$out" --out-name ziral_records_transport \
  "${CARGO_TARGET_DIR:-$root/web/transport/target}/wasm32-unknown-unknown/release/ziral_records_transport.wasm"
printf 'globalThis.ZIRAL_RECORDS_ENDPOINT = "%s";\n' "$endpoint" > "$out/records-config.js"
cp "$here/index.html" "$here/compile.js" "$out/"
echo "web/${out##*/}: $(du -sh "$out" | cut -f1)"
