//! The desktop's look, so the viewer matches the other apps: colors from the active GTK 3
//! theme and the interface font, with `~/.config/gui-toolkit/theme.toml` on top.

use crate::theme::Palette;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Rgba {
    fn rgb8(r: u8, g: u8, b: u8, a: u8) -> Rgba {
        Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: a as f32 / 255.0 }
    }

    fn fade(self, k: f32) -> Rgba {
        Rgba { a: (self.a * k).clamp(0.0, 1.0), ..self }
    }

    fn mix(self, o: Rgba, t: f32) -> Rgba {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Rgba { r: l(self.r, o.r), g: l(self.g, o.g), b: l(self.b, o.b), a: l(self.a, o.a) }
    }

    /// GTK's `shade()`: scales lightness and saturation in HLS space.
    fn shade(self, k: f32) -> Rgba {
        let (h, l, s) = rgb_to_hls(self.r, self.g, self.b);
        let (r, g, b) = hls_to_rgb(h, (l * k).clamp(0.0, 1.0), (s * k).clamp(0.0, 1.0));
        Rgba { r, g, b, a: self.a }
    }

    /// Parses `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()` and a few names.
    fn parse(s: &str) -> Option<Rgba> {
        let s = s.trim();
        if let Some(hex) = s.strip_prefix('#') {
            let digit = |i: usize| u8::from_str_radix(hex.get(i..i + 1)?, 16).ok().map(|v| v * 17);
            let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            return match hex.len() {
                3 => Some(Rgba::rgb8(digit(0)?, digit(1)?, digit(2)?, 255)),
                4 => Some(Rgba::rgb8(digit(0)?, digit(1)?, digit(2)?, digit(3)?)),
                6 => Some(Rgba::rgb8(byte(0)?, byte(2)?, byte(4)?, 255)),
                8 => Some(Rgba::rgb8(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
                _ => None,
            };
        }
        let lower = s.to_ascii_lowercase();
        if let Some(args) = lower.strip_prefix("rgba(").or_else(|| lower.strip_prefix("rgb(")) {
            let parts: Vec<&str> = args.strip_suffix(')')?.split(',').map(str::trim).collect();
            if parts.len() < 3 {
                return None;
            }
            let channel = |p: &str| match p.strip_suffix('%') {
                Some(v) => v.trim().parse::<f32>().ok().map(|v| v / 100.0),
                None => p.parse::<f32>().ok().map(|v| v / 255.0),
            };
            let a = match parts.get(3) {
                Some(p) => match p.strip_suffix('%') {
                    Some(v) => v.trim().parse::<f32>().ok()? / 100.0,
                    None => p.parse::<f32>().ok()?,
                },
                None => 1.0,
            };
            return Some(Rgba {
                r: channel(parts[0])?.clamp(0.0, 1.0),
                g: channel(parts[1])?.clamp(0.0, 1.0),
                b: channel(parts[2])?.clamp(0.0, 1.0),
                a: a.clamp(0.0, 1.0),
            });
        }
        match lower.as_str() {
            "transparent" => Some(Rgba::rgb8(0, 0, 0, 0)),
            "white" => Some(Rgba::rgb8(255, 255, 255, 255)),
            "black" => Some(Rgba::rgb8(0, 0, 0, 255)),
            _ => None,
        }
    }

    fn hex(self) -> String {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        format!("#{:02x}{:02x}{:02x}{:02x}", c(self.r), c(self.g), c(self.b), c(self.a))
    }
}

fn rgb_to_hls(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d.abs() < f32::EPSILON {
        return (0.0, l, 0.0);
    }
    let s = if l <= 0.5 { d / (max + min) } else { d / (2.0 - max - min) };
    let h = if r == max {
        (g - b) / d
    } else if g == max {
        2.0 + (b - r) / d
    } else {
        4.0 + (r - g) / d
    };
    ((h * 60.0).rem_euclid(360.0), l, s)
}

fn hls_to_rgb(h: f32, l: f32, s: f32) -> (f32, f32, f32) {
    if s == 0.0 {
        return (l, l, l);
    }
    let m2 = if l <= 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let m1 = 2.0 * l - m2;
    let f = |hue: f32| {
        let hue = hue.rem_euclid(360.0);
        if hue < 60.0 {
            m1 + (m2 - m1) * hue / 60.0
        } else if hue < 180.0 {
            m2
        } else if hue < 240.0 {
            m1 + (m2 - m1) * (240.0 - hue) / 60.0
        } else {
            m1
        }
    };
    (f(h + 120.0), f(h), f(h - 120.0))
}

/// The `@define-color`s of a GTK 3 stylesheet.
struct GtkColors(HashMap<String, String>);

impl GtkColors {
    fn parse(src: &str) -> GtkColors {
        let mut defines = HashMap::new();
        let mut rest = src;
        while let Some(at) = rest.find("@define-color") {
            rest = &rest[at + "@define-color".len()..];
            let end = rest.find(';').unwrap_or(rest.len());
            if let Some((name, value)) = rest[..end].trim().split_once(char::is_whitespace) {
                defines.insert(name.to_string(), value.trim().to_string());
            }
            rest = &rest[end..];
        }
        GtkColors(defines)
    }

    fn named(&self, name: &str) -> Option<Rgba> {
        self.color(self.0.get(name)?, 0)
    }

    /// Resolves a GTK color expression: literals, `@name`, alpha(), shade(), mix(),
    /// lighter() and darker().
    fn color(&self, expr: &str, depth: u32) -> Option<Rgba> {
        let expr = expr.trim();
        if depth > 16 {
            return None;
        }
        if let Some(name) = expr.strip_prefix('@') {
            return self.color(self.0.get(name)?, depth + 1);
        }
        if let Some(c) = Rgba::parse(expr) {
            return Some(c);
        }
        let open = expr.find('(')?;
        let args = split_args(expr[open + 1..].strip_suffix(')')?);
        let num = |s: &str| s.trim().parse::<f32>().ok();
        match (expr[..open].trim(), args.as_slice()) {
            ("alpha", [c, a]) => Some(self.color(c, depth + 1)?.fade(num(a)?)),
            ("shade", [c, k]) => Some(self.color(c, depth + 1)?.shade(num(k)?)),
            ("lighter", [c]) => Some(self.color(c, depth + 1)?.shade(1.3)),
            ("darker", [c]) => Some(self.color(c, depth + 1)?.shade(0.7)),
            ("mix", [a, b, t]) => Some(self.color(a, depth + 1)?.mix(self.color(b, depth + 1)?, num(t)?)),
            _ => None,
        }
    }
}

fn split_args(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

/// The parts of gui-toolkit's override file that apply here.
#[derive(Deserialize, Default)]
struct Overrides {
    #[serde(default)]
    font: FontOverrides,
    #[serde(default)]
    colors: HashMap<String, String>,
}

#[derive(Deserialize, Default)]
struct FontOverrides {
    family: Option<String>,
    size: Option<f32>,
    weight: Option<u16>,
}

/// The interface font, as a file egui can load.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub path: PathBuf,
    pub index: u32,
    /// Size in logical pixels.
    pub size: f32,
}

#[derive(Default)]
pub struct Desktop {
    gtk_theme: Option<String>,
    overrides: Overrides,
    pub font: Option<Font>,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config"))
}

impl Desktop {
    /// Reads what GTK itself would use. GSettings wins over settings.ini, as it does for
    /// GTK 3 on Wayland.
    pub fn read() -> Desktop {
        let mut gtk_theme = None;
        let mut font_desc = None;
        let mut text_scale = 1.0f32;
        if let Ok(ini) = std::fs::read_to_string(config_home().join("gtk-3.0/settings.ini")) {
            for line in ini.lines() {
                match line.split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
                    Some(("gtk-theme-name", v)) => gtk_theme = Some(v.to_string()),
                    Some(("gtk-font-name", v)) => font_desc = Some(v.to_string()),
                    _ => {}
                }
            }
        }
        let out = Command::new("gsettings")
            .args(["list-recursively", "org.gnome.desktop.interface"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Ok(out) = out {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let mut parts = line.splitn(3, ' ');
                let (Some(_), Some(key), Some(raw)) = (parts.next(), parts.next(), parts.next()) else { continue };
                let value = raw.trim().trim_matches('\'');
                match key {
                    "gtk-theme" if !value.is_empty() => gtk_theme = Some(value.to_string()),
                    "font-name" if !value.is_empty() => font_desc = Some(value.to_string()),
                    "text-scaling-factor" => text_scale = value.parse().ok().filter(|v| *v > 0.0).unwrap_or(1.0),
                    _ => {}
                }
            }
        }
        let overrides: Overrides = std::fs::read_to_string(config_home().join("gui-toolkit/theme.toml"))
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default();

        let (mut family, mut size, mut weight) = match &font_desc {
            Some(d) => {
                let (f, s, w) = parse_font_description(d, text_scale);
                (Some(f), Some(s), w)
            }
            None => (None, None, 400),
        };
        if overrides.font.family.is_some() {
            family = overrides.font.family.clone();
        }
        size = overrides.font.size.or(size);
        weight = overrides.font.weight.unwrap_or(weight);
        let font = family.and_then(|f| find_font(&f, weight)).map(|(path, index)| Font { path, index, size: size.unwrap_or(13.0) });
        Desktop { gtk_theme, overrides, font }
    }

    /// The viewer's colors as the desktop theme would have them; entries the theme does
    /// not determine are left unset.
    pub fn palette(&self, dark: bool) -> Palette {
        let css = self
            .gtk_theme
            .as_deref()
            .and_then(|name| find_theme_css(name, dark))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| GtkColors::parse(&s));
        let get = |key: &str, define: &str| {
            self.overrides.colors.get(key).and_then(|v| Rgba::parse(v)).or_else(|| css.as_ref()?.named(define))
        };
        let bg = get("bg", "theme_bg_color");
        let fg = get("fg", "theme_fg_color");
        let base = get("base", "theme_base_color");
        let accent = get("selected_bg", "theme_selected_bg_color");
        let both = |a: Option<Rgba>, b: Option<Rgba>, f: fn(Rgba, Rgba) -> Rgba| Some(f(a?, b?).hex());
        Palette {
            background: base.map(Rgba::hex),
            surface: bg.map(Rgba::hex),
            canvas: base.map(|c| c.shade(0.8).hex()),
            text: fg.map(Rgba::hex),
            text_dim: css
                .as_ref()
                .and_then(|c| c.named("insensitive_fg_color"))
                .map(Rgba::hex)
                .or_else(|| both(fg, bg, |f, b| f.mix(b, 0.45))),
            accent: accent.map(Rgba::hex),
            accent_text: get("selected_fg", "theme_selected_fg_color").map(Rgba::hex),
            border: get("border", "borders").map(Rgba::hex),
            control: both(bg, fg, |b, f| b.mix(f, 0.08)),
            control_hover: both(bg, fg, |b, f| b.mix(f, 0.16)),
            selection: accent.map(|c| c.fade(0.38).hex()),
            link_hover: accent.map(|c| c.fade(0.19).hex()),
            ..Palette::default()
        }
    }
}

/// Parses a Pango font description such as "JetBrainsMono NF Light 9" into family, size in
/// pixels and weight.
fn parse_font_description(desc: &str, text_scale: f32) -> (String, f32, u16) {
    let mut words: Vec<&str> = desc.split_whitespace().collect();
    let mut size_pt = 10.0f32;
    if let Some(last) = words.last() {
        if let Some(px) = last.strip_suffix("px").and_then(|v| v.parse::<f32>().ok()) {
            size_pt = px * 72.0 / 96.0;
            words.pop();
        } else if let Ok(v) = last.parse::<f32>() {
            size_pt = v;
            words.pop();
        }
    }
    const STYLES: [(&str, u16); 16] = [
        ("Thin", 100),
        ("Ultra-Light", 200),
        ("UltraLight", 200),
        ("Extra-Light", 200),
        ("ExtraLight", 200),
        ("Light", 300),
        ("Semi-Light", 350),
        ("Book", 380),
        ("Regular", 400),
        ("Medium", 500),
        ("Semi-Bold", 600),
        ("SemiBold", 600),
        ("Bold", 700),
        ("Ultra-Bold", 800),
        ("ExtraBold", 800),
        ("Heavy", 900),
    ];
    let mut weight = 400u16;
    while words.len() > 1 {
        match STYLES.iter().find(|(n, _)| n.eq_ignore_ascii_case(words[words.len() - 1])) {
            Some((_, w)) => {
                weight = *w;
                words.pop();
            }
            None => break,
        }
    }
    let family = if words.is_empty() { "sans-serif".to_string() } else { words.join(" ") };
    (family, size_pt * 96.0 / 72.0 * text_scale, weight)
}

/// Asks fontconfig for the file holding a font.
fn find_font(family: &str, weight: u16) -> Option<(PathBuf, u32)> {
    let fc_weight = match weight {
        ..=150 => 0,
        151..=250 => 40,
        251..=360 => 50,
        361..=450 => 80,
        451..=550 => 100,
        551..=650 => 180,
        651..=750 => 200,
        751..=850 => 205,
        _ => 210,
    };
    let mut pattern = String::new();
    for c in family.chars() {
        if matches!(c, '-' | ':' | ',' | '\\') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push_str(&format!(":weight={fc_weight}"));
    let out = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", &pattern])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let path = PathBuf::from(lines.next()?.trim());
    let index = lines.next().and_then(|l| l.trim().parse().ok()).unwrap_or(0);
    path.is_file().then_some((path, index))
}

fn find_theme_css(name: &str, dark: bool) -> Option<PathBuf> {
    let home = home();
    let data_home =
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".local/share"));
    let mut dirs = vec![data_home.join("themes"), home.join(".themes")];
    match std::env::var("XDG_DATA_DIRS") {
        Ok(v) if !v.is_empty() => dirs.extend(v.split(':').filter(|s| !s.is_empty()).map(|d| PathBuf::from(d).join("themes"))),
        _ => dirs.extend(["/usr/local/share/themes", "/usr/share/themes"].map(PathBuf::from)),
    }
    let files: &[&str] = if dark { &["gtk-dark.css", "gtk.css"] } else { &["gtk.css"] };
    dirs.iter().flat_map(|d| files.iter().map(move |f| d.join(name).join("gtk-3.0").join(f))).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_descriptions() {
        let (family, size, weight) = parse_font_description("JetBrainsMono NF Light 9", 1.0);
        assert_eq!(family, "JetBrainsMono NF");
        assert_eq!(weight, 300);
        assert!((size - 12.0).abs() < 1e-4);
        let (family, _, weight) = parse_font_description("JetBrainsMono Nerd Font 9", 1.0);
        assert_eq!(family, "JetBrainsMono Nerd Font");
        assert_eq!(weight, 400);
    }

    #[test]
    fn gtk_colors() {
        let css = GtkColors::parse(
            "@define-color a #102030;\n@define-color b alpha(@a, 0.5);\nentry { color: @a; }\n\
             @define-color c mix(white, black, 0.5);\n@define-color d shade(@a, 1.0);",
        );
        assert_eq!(css.named("a").unwrap().hex(), "#102030ff");
        assert!((css.named("b").unwrap().a - 0.5).abs() < 1e-6);
        assert_eq!(css.named("c").unwrap().hex(), "#808080ff");
        assert_eq!(css.named("d").unwrap().hex(), "#102030ff");
        assert_eq!(css.named("missing"), None);
    }
}
