#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ICON_SRC_DIR="$ROOT_DIR/crates/koster-tauri/icons"
BIN_SRC="$ROOT_DIR/target/release/koster-tauri"

BIN_DIR="$HOME/.local/bin"
APP_DIR="$HOME/.local/share/applications"
HICOLOR_DIR="$HOME/.local/share/icons/hicolor"

if [[ ! -f "$BIN_SRC" ]]; then
  echo "Ошибка: релизный бинарник не найден: $BIN_SRC" >&2
  echo "Сначала соберите его через: ./scripts/build-release.sh" >&2
  exit 1
fi

echo "==> Установка бинарника Костёр в $BIN_DIR/koster-tauri..."
mkdir -p "$BIN_DIR" "$APP_DIR"
install -m 755 "$BIN_SRC" "$BIN_DIR/koster-tauri"

echo "==> Установка системных иконок в $HICOLOR_DIR..."
install_icon_size() {
  local size="$1"
  local src="$2"
  local dir="$HICOLOR_DIR/${size}/apps"
  mkdir -p "$dir"
  install -m 644 "$src" "$dir/koster-launcher.png"
  install -m 644 "$src" "$dir/gg.koster.launcher.png"
  install -m 644 "$src" "$dir/koster-tauri.png"
}

install_icon_size "32x32" "$ICON_SRC_DIR/32x32.png"
install_icon_size "128x128" "$ICON_SRC_DIR/128x128.png"
install_icon_size "256x256" "$ICON_SRC_DIR/128x128@2x.png"
install_icon_size "512x512" "$ICON_SRC_DIR/icon.png"

DESKTOP_FILE="$APP_DIR/gg.koster.launcher.desktop"
echo "==> Создание ярлыка $DESKTOP_FILE..."
cat > "$DESKTOP_FILE" <<EOF
[Desktop Entry]
Name=Костёр
GenericName=Minecraft Launcher
Comment=Быстрый лаунчер Minecraft с автооптимизацией, модами и P2P-игрой с друзьями
Exec=$BIN_DIR/koster-tauri
Icon=gg.koster.launcher
Terminal=false
Type=Application
Categories=Game;
StartupNotify=true
StartupWMClass=koster-tauri
EOF

chmod 644 "$DESKTOP_FILE"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$HICOLOR_DIR" >/dev/null 2>&1 || true
fi

if command -v kbuildsycoca6 >/dev/null 2>&1; then
  kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
  kbuildsycoca5 --noincremental >/dev/null 2>&1 || true
fi

echo ""
echo "Готово! Костёр установлен в систему:"
echo "  • Бинарник: $BIN_DIR/koster-tauri"
echo "  • Ярлык:    $DESKTOP_FILE"
echo "  • Иконки:   $HICOLOR_DIR/{32x32,128x128,256x256,512x512}/apps/gg.koster.launcher.png"
