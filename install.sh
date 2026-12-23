#!/usr/bin/env bash
# Finish installing Autoclick. `omarchy plugin add` puts the bar widget in place;
# this builds the clicker and sets up what lives outside the plugin folder:
#   ~/.local/bin/autoclick                        the clicker (Rust, built here)
#   ~/.config/hypr/autoclick.lua                  the start/stop hotkey
#   ~/.local/share/applications/autoclick.desktop the app launcher entry
#   ~/.local/share/icons/.../autoclick.svg        its icon, redrawn per theme
#   ~/.config/omarchy/hooks/theme-set.d/50-autoclick-icon
# The widget's "Finish install" button runs this. Safe to run again (updates).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
id="armable.autoclick"
plugin_dir="$HOME/.config/omarchy/plugins/$id"
bin="$HOME/.local/bin/autoclick"

step() { printf '\n\033[1m%s\033[0m\n' "$*"; }

# --- Rust toolchain ----------------------------------------------------------
if ! command -v cargo >/dev/null; then
  step "Autoclick's clicker is written in Rust, which isn't installed yet."
  omarchy pkg add rust
fi

# --- Build -------------------------------------------------------------------
# Outside the plugin folder: the shell reloads a plugin when files in it change.
step "Building the clicker…"
export CARGO_TARGET_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/autoclick/target"
cargo build --release --locked --manifest-path "$here/autoclick/Cargo.toml"
install -Dm755 "$CARGO_TARGET_DIR/release/autoclick" "$bin"

# --- Developing from a checkout outside the plugins folder: sync the widget ----
if [ "$here" != "$(cd "$plugin_dir" 2>/dev/null && pwd || true)" ] && [ ! -d "$plugin_dir/.git" ]; then
  step "Copying the widget into $plugin_dir…"
  mkdir -p "$plugin_dir/i18n"
  cp "$here/manifest.json" "$here/BarWidget.qml" "$here/install.sh" "$here/uninstall.sh" "$here/autoclick.desktop" "$plugin_dir/"
  cp "$here/i18n/"*.json "$plugin_dir/i18n/"
fi

# --- Access to /dev/uinput -----------------------------------------------------
# The clicker is a virtual mouse, made through /dev/uinput. Steam's udev rule
# already grants it to the logged-in user; without that, add the same rule.
if [ ! -w /dev/uinput ]; then
  step "Your user can't create a virtual mouse yet (/dev/uinput)."
  echo "Adding a udev rule that gives the logged-in user access, like Steam's controller support does."
  echo "This needs your password once."
  echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' |
    sudo tee /etc/udev/rules.d/60-autoclick-uinput.rules >/dev/null
  sudo modprobe uinput || true
  sudo udevadm control --reload
  sudo udevadm trigger --name-match=uinput || sudo udevadm trigger
  sleep 1
  [ -w /dev/uinput ] || echo "Still no access to /dev/uinput: log out and back in, then try again."
fi

# --- Hotkey ------------------------------------------------------------------
step "Setting up the hotkey…"
hypr="$HOME/.config/hypr/hyprland.lua"
if [ -f "$hypr" ] && ! grep -q 'hypr.autoclick' "$hypr"; then
  cp "$hypr" "$hypr.bak.$(date +%s)"
  # pcall: Hyprland stays happy if autoclick.lua is ever deleted.
  printf '\n-- Autoclick start/stop hotkey (managed by `autoclick bind`).\npcall(require, "hypr.autoclick")\n' >> "$hypr"
fi
if [ ! -f "$HOME/.config/hypr/autoclick.lua" ]; then
  "$bin" bind default >/dev/null || true
fi
echo "Start/stop: $("$bin" bind)   (change it in the Autoclick card, or: autoclick bind \"SUPER + F8\")"

# --- Launcher entry and icon ---------------------------------------------------
step "Adding Autoclick to the app launcher…"
"$bin" icon
install -Dm755 /dev/stdin "$HOME/.config/omarchy/hooks/theme-set.d/50-autoclick-icon" <<'HOOK'
#!/usr/bin/env bash
exec "$HOME/.local/bin/autoclick" icon
HOOK
sed "s|^Icon=.*|Icon=$HOME/.local/share/icons/hicolor/scalable/apps/autoclick.svg|" "$here/autoclick.desktop" |
  install -Dm644 /dev/stdin "$HOME/.local/share/applications/autoclick.desktop"
update-desktop-database -q "$HOME/.local/share/applications" 2>/dev/null || true

# --- The widget ----------------------------------------------------------------
omarchy bar put "$id" --section right >/dev/null 2>&1 || true
omarchy-shell "$id" recheck >/dev/null 2>&1 || true

step "Autoclick is installed."
echo "Open it from the app launcher (Autoclick), or with: autoclick open"
