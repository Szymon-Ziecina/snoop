//! Colours, read from the Caelestia shell's current scheme.
use gtk4::gdk::RGBA;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub border: RGBA,
    /// Covers everything outside the selection.
    pub tint: RGBA,
    /// Background of dialogs.
    pub card: RGBA,
    /// Background of inputs and of the row under the pointer.
    pub selected: RGBA,
    pub text: RGBA,
    pub muted: RGBA,
    /// Text on the border colour.
    pub on_accent: RGBA,
    pub error: RGBA,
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
        let colour = |digits| parse_hex(digits).expect("the built-in colours are valid");
        Self {
            border: colour("b6c7ed"),
            tint: colour("333b4d").with_alpha(TINT_OPACITY),
            card: colour("171a1f"),
            selected: colour("23262d"),
            text: colour("e3e5f0"),
            muted: colour("a8abb5"),
            on_accent: colour("304060"),
            error: colour("fa746f"),
        }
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
        let colour = |name: &str| parse_hex(scheme["colours"][name].as_str()?);
        Some(Self {
            border: colour("primary")?,
            tint: colour("secondaryContainer")?.with_alpha(TINT_OPACITY),
            card: colour("surfaceContainer")?,
            selected: colour("surfaceContainerHighest")?,
            text: colour("onSurface")?,
            muted: colour("onSurfaceVariant")?,
            on_accent: colour("onPrimary")?,
            error: colour("error")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_scheme() {
        let json = r#"{"colours":{"primary":"ff0000","secondaryContainer":"0000ff","surfaceContainer":"000000",
            "surfaceContainerHighest":"222222","onSurface":"ffffff","onSurfaceVariant":"808080","onPrimary":"00ff00",
            "error":"ff0000"}}"#;
        let theme = Theme::parse(json).unwrap();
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
