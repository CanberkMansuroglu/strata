#!/usr/bin/env bash
# Tarayıcı sandbox'ını üretir: out/web/index.html (WebAssembly içine gömülü, tek dosya).
#
#   rustup target add wasm32-unknown-unknown   # bir kez
#   tools/web.sh
#
# Hedef indirilemiyorsa (ör. kapalı ağ) standart kütüphane kaynaktan derlenir:
#   STRATA_BUILD_STD=1 tools/web.sh   (rust-src gerekir; RUSTC_BOOTSTRAP kullanır)
set -euo pipefail
cd "$(dirname "$0")/.."
args=(build -q -p web --profile wasm --target wasm32-unknown-unknown)
if [[ "${STRATA_BUILD_STD:-0}" == 1 ]]; then
  RUSTC_BOOTSTRAP=1 cargo "${args[@]}" -Zbuild-std=std,panic_abort
else
  cargo "${args[@]}"
fi
wasm=target/wasm32-unknown-unknown/wasm/web.wasm
mkdir -p out/web
python3 - "$wasm" web/index.html out/web/index.html <<'PY'
import base64, sys
wasm, src, dst = sys.argv[1:]
b64 = base64.b64encode(open(wasm, 'rb').read()).decode()
html = open(src, encoding='utf-8').read()
assert '/*WASM*/' in html, 'web/index.html içinde /*WASM*/ yer tutucusu yok'
open(dst, 'w', encoding='utf-8').write(html.replace('/*WASM*/', b64, 1))
print(f'{dst}  ({len(b64) // 1024} KB gömülü wasm)')
PY
