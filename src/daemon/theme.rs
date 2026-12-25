//! Colours, read from the Caelestia shell's current scheme.
use gtk4::gdk::RGBA;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub border: RGBA,
    /// Covers everything outside the selection.
    pub tint: RGBA,
}

const TINT_OPACITY: f32 = 0.3;

fn parse_hex(text: &str) -> Option<RGBA> {
    let digits = text.trim_start_matches('#');
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let part = |i| u8::from_str_radix(&digits[i..i + 2], 16).ok().map(|value| f32::from(value) / 255.0);
    Some(RGBA::new(part(0)?, part(2)?, part(4)?, 1.0))
}

impl Default for Theme {
    fn default() -> Self {
        Self::from_hex("b6c7ed", "333b4d").expect("the built-in colours are valid")
    }
}

impl Theme {
    pub fn path() -> PathBuf {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| gtk4::glib::home_dir().join(".local/state"))
            .join("caelestia/scheme.json")
    }

    /// Returns `None` if the file is missing or incomplete.
    pub fn load() -> Option<Self> {
        Self::parse(&std::fs::read_to_string(Self::path()).ok()?)
    }

    fn parse(json: &str) -> Option<Self> {
        let scheme: serde_json::Value = serde_json::from_str(json).ok()?;
        let colour = |name: &str| scheme["colours"][name].as_str();
        Self::from_hex(colour("primary")?, colour("secondaryContainer")?)
    }

    fn from_hex(border: &str, tint: &str) -> Option<Self> {
        Some(Self { border: parse_hex(border)?, tint: parse_hex(tint)?.with_alpha(TINT_OPACITY) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_scheme() {
        let theme = Theme::parse(r#"{"colours":{"primary":"ff0000","secondaryContainer":"0000ff"}}"#).unwrap();
        assert_eq!(theme.border, RGBA::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(theme.tint, RGBA::new(0.0, 0.0, 1.0, TINT_OPACITY));
    }

    #[test]
    fn refuses_broken_files() {
        assert!(Theme::parse("{\"colours\": {").is_none());
        assert!(Theme::parse(r#"{"colours":{"primary":"zzzzzz","secondaryContainer":"0000ff"}}"#).is_none());
        assert!(Theme::parse(r#"{"colours":{"primary":"ff0000"}}"#).is_none());
    }
}
