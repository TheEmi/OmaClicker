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

rule_file=/etc/udev/rules.d/60-autoclick-uinput.rules
rule_marker='# Added by Autoclick (armable.autoclick); uninstall.sh removes it.'
rule='KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"'
# Ours only if it is exactly what Autoclick writes (or what older versions wrote).
rule_is_ours() {
  [ -f "$rule_file" ] && [ ! -L "$rule_file" ] &&
    { [ "$(cat "$rule_file")" = "$rule_marker"$'\n'"$rule" ] || [ "$(cat "$rule_file")" = "$rule" ]; }
}
if rule_is_ours; then
  echo "Removing Autoclick's /dev/uinput udev rule (needs your password)…"
  sudo rm -f "$rule_file" && sudo udevadm control --reload
elif [ -e "$rule_file" ] || [ -L "$rule_file" ]; then
  echo "Leaving $rule_file alone: Autoclick didn't write it as it is now."
fi

if [ -d "$HOME/.config/omarchy/plugins/$id" ]; then
  omarchy plugin remove "$id"
fi
echo "Autoclick is uninstalled."
