//! `autoclick bind`: the start/stop hotkey, kept in ~/.config/hypr/autoclick.lua,
//! which ~/.config/hypr/hyprland.lua loads after the user's own bindings.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

pub const DEFAULT_HOTKEY: &str = "SUPER + ALT + C";
const DESCRIPTION: &str = "Autoclick start/stop";
// Through the widget so its settings (interval, button, ...) apply; straight to
// the binary with defaults when the widget isn't on the bar.
const ACTION: &str = "omarchy-shell armable.autoclick toggle || autoclick toggle";
const SETTINGS_DESCRIPTION: &str = "Launch Autoclick";
const SETTINGS_ACTION: &str = "autoclick open";

fn lua_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".config/hypr/autoclick.lua")
}

/// Modifier name -> Hyprland modmask bit.
fn modifier_bit(name: &str) -> Option<(u32, &'static str)> {
    match name {
        "SUPER" | "WIN" | "META" | "MOD4" => Some((64, "SUPER")),
        "SHIFT" => Some((1, "SHIFT")),
        "CTRL" | "CONTROL" => Some((4, "CTRL")),
        "ALT" | "MOD1" => Some((8, "ALT")),
        _ => None,
    }
}

impl Hotkey {
    /// The same combo with Shift added, for opening the settings card; None
    /// when the hotkey already uses Shift.
    fn with_shift(&self) -> Option<Hotkey> {
        if self.modmask & 1 != 0 {
            return None;
        }
        let mods = self.text.rsplit_once(" + ").map(|(m, _)| m).unwrap_or("");
        parse(&format!("{mods} + SHIFT + {}", self.key)).ok()
    }
}

pub struct Hotkey {
    pub text: String, // normalized, e.g. "SUPER + ALT + C"
    modmask: u32,
    key: String,
}

/// Parse "super+alt+c", "SUPER ALT + C", "SUPER + F8" ...
pub fn parse(input: &str) -> Result<Hotkey, String> {
    let parts: Vec<String> = input
        .split(['+', ' '])
        .map(|p| p.trim().to_ascii_uppercase())
        .filter(|p| !p.is_empty())
        .collect();
    let Some((key, mods)) = parts.split_last() else {
        return Err("empty hotkey".into());
    };
    if modifier_bit(key).is_some() {
        return Err(format!("'{input}' has no key, only modifiers"));
    }
    if key.len() > 24 || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("'{key}' is not a key name (use names like C, F8, SPACE, PERIOD)"));
    }
    let mut modmask = 0;
    let mut names = Vec::new();
    for m in mods {
        let (bit, name) = modifier_bit(m).ok_or(format!("'{m}' is not a modifier (SUPER, SHIFT, CTRL, ALT)"))?;
        if modmask & bit == 0 {
            modmask |= bit;
            names.push(name);
        }
    }
    // Canonical order, as Omarchy writes its own bindings.
    let order = ["SUPER", "SHIFT", "CTRL", "ALT"];
    names.sort_by_key(|n| order.iter().position(|o| o == n));
    names.push(key);
    Ok(Hotkey { text: names.join(" + "), modmask, key: key.clone() })
}

/// What the hotkey would take over, by its binding's description.
fn conflicts(hotkey: &Hotkey) -> Vec<String> {
    let Ok(out) = Command::new("hyprctl").args(["binds", "-j"]).output() else {
        return Vec::new();
    };
    let Ok(binds) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for b in binds.as_array().into_iter().flatten() {
        let modmask = b["modmask"].as_u64().unwrap_or(u64::MAX) as u32;
        let key = b["key"].as_str().unwrap_or("");
        let desc = b["description"].as_str().unwrap_or("");
        let submap = b["submap"].as_str().unwrap_or("");
        if modmask == hotkey.modmask
            && key.eq_ignore_ascii_case(&hotkey.key)
            && submap.is_empty()
            && desc != DESCRIPTION
            && desc != SETTINGS_DESCRIPTION
        {
            let what = if desc.is_empty() { b["arg"].as_str().unwrap_or("?") } else { desc };
            found.push(what.to_string());
        }
    }
    found
}

/// The hotkey currently written to autoclick.lua, if any.
pub fn current() -> Option<String> {
    let text = fs::read_to_string(lua_path()).ok()?;
    text.lines().find_map(|l| l.strip_prefix("-- hotkey: ")).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn write_lua(hotkey: Option<&Hotkey>) -> std::io::Result<()> {
    let mut lua = String::from(
        "-- Managed by autoclick: change it from the bar widget or with\n\
         --   autoclick bind \"SUPER + ALT + C\"     (or: autoclick bind none)\n",
    );
    match hotkey {
        Some(h) => {
            lua.push_str(&format!("-- hotkey: {}\n", h.text));
            lua.push_str(&format!("o.rebind(\"{}\", \"{}\", \"{}\")\n", h.text, DESCRIPTION, ACTION));
            if let Some(s) = h.with_shift() {
                lua.push_str(&format!("o.rebind(\"{}\", \"{}\", \"{}\")\n", s.text, SETTINGS_DESCRIPTION, SETTINGS_ACTION));
            }
        }
        None => lua.push_str("-- hotkey: \n"),
    }
    crate::fsutil::atomic_write(&lua_path(), lua.as_bytes(), 0o644)
}

fn hypr_loads_us() -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    fs::read_to_string(home.join(".config/hypr/hyprland.lua"))
        .map(|t| t.lines().any(|l| !l.trim_start().starts_with("--") && l.contains("hypr.autoclick")))
        .unwrap_or(false)
}

fn reload_hyprland() -> Result<(), String> {
    let _ = Command::new("hyprctl").arg("reload").output();
    let out = Command::new("hyprctl").arg("configerrors").output().map_err(|e| e.to_string())?;
    let errors = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if errors.is_empty() || errors == "no errors" { Ok(()) } else { Err(errors) }
}

/// Exit code when the hotkey is taken and `--force` wasn't given.
pub const EXIT_CONFLICT: u8 = 3;

/// `autoclick bind [--force] [<hotkey>]`
pub fn command(args: &[String]) -> ExitCode {
    let force = args.iter().any(|a| a == "-f" || a == "--force");
    let combo = args.iter().filter(|a| *a != "-f" && *a != "--force").cloned().collect::<Vec<_>>().join(" ");
    let arg = if args.iter().all(|a| a == "-f" || a == "--force") { None } else { Some(combo.as_str()) };
    let Some(arg) = arg else {
        println!("{}", current().unwrap_or_else(|| "none".into()));
        return ExitCode::SUCCESS;
    };

    let arg = if arg.trim().eq_ignore_ascii_case("default") { DEFAULT_HOTKEY } else { arg };
    let hotkey = if matches!(arg.trim().to_ascii_lowercase().as_str(), "none" | "off" | "") {
        None
    } else {
        match parse(arg) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("autoclick: {e}");
                return ExitCode::from(64);
            }
        }
    };

    let mut replaced = hotkey.as_ref().map(conflicts).unwrap_or_default();
    if let Some(s) = hotkey.as_ref().and_then(Hotkey::with_shift) {
        replaced.extend(conflicts(&s).into_iter().map(|d| format!("{d} on {}", s.text)));
    }
    // Ask before taking a shortcut over: nothing is written until the caller
    // confirms with --force.
    if !replaced.is_empty() && !force {
        let h = hotkey.as_ref().map(|h| h.text.as_str()).unwrap_or("");
        println!("{h} (in use by: {})", replaced.join(", "));
        eprintln!("autoclick: {h} is already used by {}; run again with --force to replace it", replaced.join(", "));
        return ExitCode::from(EXIT_CONFLICT);
    }
    if let Err(e) = write_lua(hotkey.as_ref()) {
        eprintln!("autoclick: cannot write {}: {e}", lua_path().display());
        return ExitCode::FAILURE;
    }
    if !hypr_loads_us() {
        eprintln!("autoclick: warning: ~/.config/hypr/hyprland.lua doesn't load hypr.autoclick; run install.sh");
    }
    if let Err(e) = reload_hyprland() {
        eprintln!("autoclick: Hyprland reported config errors:\n{e}");
        return ExitCode::FAILURE;
    }

    match hotkey {
        None => println!("hotkey removed"),
        Some(h) if replaced.is_empty() => println!("{}", h.text),
        Some(h) => println!("{} (replaces: {})", h.text, replaced.join(", ")),
    }
    ExitCode::SUCCESS
}
