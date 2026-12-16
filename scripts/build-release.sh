#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> Koster («Костёр 2.0») — локальная релизная сборка"

for bin in node npm cargo; do
  if ! command -v "$bin" >/dev/null 2>&1; then
    echo "Ошибка: не найдена обязательная утилита '$bin' в PATH." >&2
    exit 1
  fi
done

if [[ -n "${KOSTER_CURSEFORGE_API_KEY:-}" ]]; then
  echo "  • CurseForge API ключ: задан (будет встроен на этапе компиляции)"
else
  echo "  • CurseForge API ключ: не задан (пользователь сможет указать его в Настройках)"
fi

if [[ -n "${KOSTER_MICROSOFT_CLIENT_ID:-}" ]]; then
  echo "  • Microsoft Azure Client ID: задан (будет встроен на этапе компиляции)"
else
  echo "  • Microsoft Azure Client ID: не задан (пользователь сможет указать его в Настройках)"
fi

echo ""
echo "==> 1/2 Сборка фронтенда (ui/dist)..."
if [[ ! -d "$ROOT_DIR/ui/node_modules" ]]; then
  npm --prefix "$ROOT_DIR/ui" ci
fi
npm --prefix "$ROOT_DIR/ui" run build

echo ""
echo "==> 2/2 Сборка Tauri-приложения (koster-tauri)..."
if cargo tauri --version >/dev/null 2>&1; then
  (cd "$ROOT_DIR/crates/koster-tauri" && cargo tauri build)
  echo ""
  echo "Готово! Установщики собраны в:"
  echo "  $ROOT_DIR/target/release/bundle/"
  find "$ROOT_DIR/target/release/bundle" -maxdepth 3 -type f 2>/dev/null | sed 's/^/  - /' || true
elif [[ -x "$ROOT_DIR/ui/node_modules/.bin/tauri" ]]; then
  (cd "$ROOT_DIR/crates/koster-tauri" && "$ROOT_DIR/ui/node_modules/.bin/tauri" build)
  echo ""
  echo "Готово! Установщики собраны в:"
  echo "  $ROOT_DIR/target/release/bundle/"
  find "$ROOT_DIR/target/release/bundle" -maxdepth 3 -type f 2>/dev/null | sed 's/^/  - /' || true
else
  echo "Примечание: CLI 'cargo-tauri' не установлен — собираю релизный бинарник koster-tauri."
  echo "Для генерации .AppImage/.deb/.rpm/.dmg/.exe установите: cargo install tauri-cli --version ^2"
  cargo build --release -p koster-tauri
  echo ""
  echo "Готово! Релизный бинарник:"
  echo "  $ROOT_DIR/target/release/koster-tauri"
fi
