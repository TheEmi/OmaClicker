# Autoclick

![Autoclick on the bar, with its settings card](preview.png)

An autoclicker for [Omarchy](https://omarchy.org) that lives in the bar while you use it. Launch it from the app launcher and its icon appears on the bar; quit it and it's gone. The clicking is done by a small Rust program that acts as a virtual mouse through `/dev/uinput`, so it works on Wayland without ydotool or root.

## Dependencies

- **Omarchy 4.6 or newer** (Hyprland and the Omarchy shell)
- **Rust (`cargo`)** to build the clicker. Finish install runs `omarchy pkg add rust` if it's missing.
- **Write access to `/dev/uinput`** for your user. You already have it if Steam is installed; otherwise Finish install adds a udev rule for it (see the note at the end).

## Install

```bash
omarchy plugin add https://github.com/TheEmi/OmaClicker.git --enable
```

The Autoclick icon then shows dimmed on the bar. Click it and choose **Finish install**. That opens a terminal that:

- builds the clicker and installs it to `~/.local/bin/autoclick` (it installs Rust first if needed)
- adds a udev rule that lets you create a virtual mouse, only if your user can't already (Steam's controller support adds the same rule; this step asks for your password)
- sets up the hotkeys and adds **Autoclick** to the app launcher

You can also run that step yourself: `~/.config/omarchy/plugins/armable.autoclick/install.sh`.

## Use

- **Launch:** open **Autoclick** from the app launcher, press <kbd>Super</kbd>+<kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd>, or run `autoclick open`.
- **Settings:** left-click the icon to choose the mouse button, interval, start delay and number of clicks.
- **Start/stop:** right-click the icon, press <kbd>Super</kbd>+<kbd>Alt</kbd>+<kbd>C</kbd>, or use the card's Start button. The icon turns red and counts clicks while it runs.
- **Quit:** the **Quit** button in the card's top right corner stops any clicking and takes the icon off the bar. While Autoclick is closed, its hotkey does nothing.

Clicks land wherever your pointer is. The start delay (3 seconds by default) gives you time to move it into place.

To change the hotkey, type a new combo in the card (for example `SUPER + F8`) and press Enter, or run `autoclick bind "SUPER + F8"`. The same combo with Shift added launches Autoclick. If the combo is already used by another shortcut, the card says which one, and nothing changes until you press Enter again to replace it (`autoclick bind --force ...` from a terminal).

From a terminal:

```
autoclick start -i 50 -b left -d 3000 -n 0   # interval ms, button, start delay ms, count (0 = until stopped)
autoclick stop | toggle | status
autoclick open | quit
autoclick bind [--force] ["SUPER + ALT + C" | none | default]
```

## Update

```bash
omarchy plugin update armable.autoclick
```

Then click the dimmed icon and choose **Update** to rebuild the clicker.

## Uninstall

```bash
~/.config/omarchy/plugins/armable.autoclick/uninstall.sh
```

This removes the clicker, the hotkeys (and their line in `~/.config/hypr/hyprland.lua`), the launcher entry and icon, the udev rule if Autoclick added it and nobody has changed it since, and then the plugin itself.

## How it fits together

| Part | Where |
| --- | --- |
| Bar widget (this repo, QML) | `~/.config/omarchy/plugins/armable.autoclick/` |
| Clicker (`autoclick/`, Rust) | `~/.local/bin/autoclick`, built in `~/.cache/autoclick/` |
| Hotkeys | `~/.config/hypr/autoclick.lua`, loaded from `hyprland.lua` |
| Launcher entry and icon | `~/.local/share/applications/autoclick.desktop`, `~/.local/share/icons/hicolor/scalable/apps/autoclick.svg` |
| Icon recolor on theme change | `~/.config/omarchy/hooks/theme-set.d/50-autoclick-icon` |
| Running state | `$XDG_RUNTIME_DIR/autoclick/` |

Only one clicker runs at a time. While it runs it holds a lock and writes its state to `$XDG_RUNTIME_DIR/autoclick/state.json`, which the widget watches.

**About `/dev/uinput` access:** a user who can write to it can create virtual input devices, which means any program running as that user could type or click. That's what an autoclicker needs. Steam grants the same access for controller support.

## License

MIT, see [LICENSE](LICENSE).
