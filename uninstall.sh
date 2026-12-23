#!/usr/bin/env bash
# Remove everything install.sh set up outside the plugin folder, then the plugin.
set -uo pipefail
id="armable.autoclick"

"$HOME/.local/bin/autoclick" quit >/dev/null 2>&1 || true

rm -f "$HOME/.local/bin/autoclick" \
  "$HOME/.config/hypr/autoclick.lua" \
  "$HOME/.local/share/applications/autoclick.desktop" \
  "$HOME/.local/share/icons/hicolor/scalable/apps/autoclick.svg" \
  "$HOME/.config/omarchy/hooks/theme-set.d/50-autoclick-icon"
[ -n "${XDG_RUNTIME_DIR:-}" ] && rm -rf "$XDG_RUNTIME_DIR/autoclick"
rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/autoclick"
update-desktop-database -q "$HOME/.local/share/applications" 2>/dev/null || true

# The two lines install.sh appended to hyprland.lua.
hypr="$HOME/.config/hypr/hyprland.lua"
if [ -f "$hypr" ] && grep -q 'hypr.autoclick' "$hypr"; then
  cp "$hypr" "$hypr.bak.$(date +%s)"
  sed -i -e '/^-- Autoclick start\/stop hotkey (managed by `autoclick bind`)\.$/d' \
    -e '/^pcall(require, "hypr.autoclick")$/d' "$hypr"
  hyprctl reload >/dev/null 2>&1 || true
fi

if [ -f /etc/udev/rules.d/60-autoclick-uinput.rules ]; then
  echo "Removing the /dev/uinput udev rule (needs your password)…"
  sudo rm -f /etc/udev/rules.d/60-autoclick-uinput.rules && sudo udevadm control --reload
fi

if [ -d "$HOME/.config/omarchy/plugins/$id" ]; then
  omarchy plugin remove "$id"
fi
echo "Autoclick is uninstalled."
