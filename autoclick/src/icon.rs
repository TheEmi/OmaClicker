//! `autoclick icon`: the launcher icon, the bar's pointer-with-rays glyph drawn
//! straight onto the pixel grid of the size the Omarchy menu shows it at, in the
//! theme's foreground color. Every straight edge lands on a whole pixel, so it
//! is as sharp as the font glyph on the bar. The bar widget reruns this with the
//! exact size whenever the shell's icon size changes; the theme-set hook reruns
//! it for the color.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

pub fn icon_path() -> PathBuf {
    home().join(".local/share/icons/hicolor/scalable/apps/autoclick.svg")
}

/// `key = "#rrggbb"` from the current theme's colors.toml.
fn theme_color(key: &str) -> Option<String> {
    let text = fs::read_to_string(home().join(".local/state/omarchy/current/theme/colors.toml")).ok()?;
    text.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        if k.trim() != key {
            return None;
        }
        let v = v.trim().trim_matches('"');
        (v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit())).then(|| v.to_string())
    })
}

/// `base-size` under [font] in a shell.toml.
fn base_size(path: PathBuf) -> Option<f64> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_font = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_font = line == "[font]";
        } else if in_font && !line.starts_with('#') {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "base-size" {
                    return v.trim().parse().ok().filter(|n: &f64| *n > 0.0);
                }
            }
        }
    }
    None
}

/// The menu's icon size (Style.font.iconLarge = base-size * 1.5), for when the
/// widget hasn't told us the exact one.
fn default_size() -> u32 {
    let base = base_size(home().join(".config/omarchy/shell.toml"))
        .or_else(|| base_size(home().join(".local/state/omarchy/current/theme/shell.toml")))
        .unwrap_or(12.0);
    (base * 1.5).round() as u32
}

pub fn svg(n: u32, color: &str) -> String {
    let n = n.clamp(12, 256);
    let s = n as f64 / 18.0; // designed on an 18px grid
    let r = |v: f64| (v * s).round() as i64;
    let t = 2 * ((n as f64 / 18.0).round() as i64).max(1); // ray thickness, even
    let len = r(4.0);
    let (tx, ty) = (r(8.0), r(7.0)); // arrow tip; straight rays centre on it

    let mut body = String::new();
    let mut rect = |x: i64, y: i64, w: i64, h: i64| {
        body.push_str(&format!("    <rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"/>\n"));
    };
    rect(tx - t / 2, 0, t, len); // up
    rect(tx - r(8.0), ty - t / 2, len, t); // left
    rect(tx + r(4.0), ty - t / 2, len, t); // right

    let mut poly = |pts: &[(f64, f64)], snap: bool| {
        let d: Vec<String> = pts
            .iter()
            .map(|&(x, y)| {
                if snap {
                    format!("{} {}", r(x), r(y))
                } else {
                    format!("{:.2} {:.2}", x * s, y * s)
                }
            })
            .collect();
        body.push_str(&format!("    <path d=\"M{} Z\"/>\n", d.join(" L")));
    };
    // Diagonal rays: no grid makes a diagonal sharp, so these just scale.
    poly(&[(2.0, 1.6), (3.4, 0.2), (6.0, 2.8), (4.6, 4.2)], false);
    poly(&[(14.0, 1.6), (12.6, 0.2), (10.0, 2.8), (11.4, 4.2)], false);
    poly(&[(2.0, 12.4), (3.4, 13.8), (6.0, 11.2), (4.6, 9.8)], false);
    // The arrow, snapped: its upright left edge and the wing's top are whole pixels.
    poly(&[(8.0, 7.0), (8.0, 17.0), (10.5, 15.0), (12.0, 18.0), (14.0, 17.0), (12.5, 14.0), (16.0, 14.0)], true);

    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{n}\" height=\"{n}\" viewBox=\"0 0 {n} {n}\">\n  <g fill=\"{color}\">\n{body}  </g>\n</svg>\n"
    )
}

pub fn command(args: &[String]) -> ExitCode {
    let mut size = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-s" | "--size" => size = it.next().and_then(|v| v.parse::<u32>().ok()),
            _ => {
                eprintln!("autoclick: usage: autoclick icon [--size <px>]");
                return ExitCode::from(64);
            }
        }
    }
    let n = size.unwrap_or_else(default_size);
    let color = theme_color("foreground").unwrap_or_else(|| "#dcd7ba".into());
    let content = svg(n, &color);

    let path = icon_path();
    if fs::read_to_string(&path).map(|old| old == content).unwrap_or(false) {
        return ExitCode::SUCCESS; // unchanged: don't touch it
    }
    let _ = fs::create_dir_all(path.parent().unwrap());
    let tmp = path.with_extension("svg.tmp");
    match fs::write(&tmp, content).and_then(|_| fs::rename(&tmp, &path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("autoclick: cannot write {}: {e}", path.display());
            ExitCode::FAILURE
        }
    }
}
