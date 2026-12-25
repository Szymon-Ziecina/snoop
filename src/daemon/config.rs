//! Settings from `~/.config/snoop/config.toml`. Every setting is optional, and so is the file.
use crate::engine::{BUILT_IN, Engine, Form, Upload};
use crate::hotkey;
use gtk4::glib;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::PathBuf;

const DEFAULT_ENGINE: &str = "google";
pub const DEFAULT_KEY: &str = "SUPER + SHIFT + F";

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub engine: Engine,
    /// The key combination, or `none`.
    pub key: String,
}

/// The contents of the file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    engine: Option<String>,
    key: Option<String>,
    #[serde(default)]
    engines: BTreeMap<String, Form>,
}

pub fn path() -> PathBuf {
    glib::user_config_dir().join("snoop/config.toml")
}

/// Reads the settings. The error is a sentence for the user.
pub fn load() -> Result<Config, String> {
    let text = match std::fs::read_to_string(path()) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("config.toml can't be read: {error}")),
    };
    parse(&text)
}

fn parse(text: &str) -> Result<Config, String> {
    let settings: Settings = toml::from_str(text).map_err(|error| {
        let start = error.span().map_or(0, |span| span.start.min(text.len()));
        let line = text.as_bytes()[..start].iter().filter(|&&byte| byte == b'\n').count() + 1;
        format!("There is a mistake in config.toml, line {line}: {}", error.message().lines().next().unwrap_or(""))
    })?;
    for (id, form) in &settings.engines {
        if !["https://", "http://"].iter().any(|scheme| form.address.starts_with(scheme)) {
            return Err(format!("The address of the engine \"{id}\" in config.toml must start with https://"));
        }
        if form.field.is_empty() {
            return Err(format!("The engine \"{id}\" in config.toml needs the name of the upload field."));
        }
    }
    let key = settings.key.as_deref().unwrap_or(DEFAULT_KEY);
    let key = hotkey::normalise(key)
        .ok_or_else(|| format!("The key \"{key}\" in config.toml can't be used. Write it like \"{DEFAULT_KEY}\"."))?;
    let engine = find_engine(settings.engine.as_deref().unwrap_or(DEFAULT_ENGINE), &settings.engines)?;
    Ok(Config { engine, key })
}

/// The user's own engines come first, so that they can replace built-in ones.
fn find_engine(id: &str, own: &BTreeMap<String, Form>) -> Result<Engine, String> {
    if let Some(form) = own.get(id) {
        return Ok(Engine { name: id.into(), upload: Upload::Form(form.clone()) });
    }
    Engine::built_in(&id.to_lowercase()).ok_or_else(|| {
        let names: Vec<&str> = BUILT_IN.into_iter().chain(own.keys().map(String::as_str)).collect();
        format!("There is no engine \"{id}\". Set engine in config.toml to one of: {}.", names.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Encoding;

    #[test]
    fn everything_has_a_default() {
        let config = parse("").unwrap();
        assert_eq!((config.engine.name.as_str(), config.key.as_str()), ("Google", "SUPER + SHIFT + F"));
    }

    #[test]
    fn settings_are_read() {
        let config = parse("engine = \"Bing\"\nkey = \"ctrl+alt+i\"").unwrap();
        assert_eq!((config.engine.name.as_str(), config.key.as_str()), ("Bing", "CTRL + ALT + I"));
        assert_eq!(parse("key = \"none\"").unwrap().key, "none");
    }

    #[test]
    fn own_engines_can_be_added() {
        let text = |extra: &str| {
            format!(
                "engine = \"mine\"\n[engines.mine]\naddress = \"https://example.com/up\"\nfield = \"image\"\n{extra}"
            )
        };
        let form = |encoding| Form { address: "https://example.com/up".into(), field: "image".into(), encoding };
        for (extra, encoding) in [("", Encoding::File), ("upload = \"base64\"", Encoding::Base64)] {
            let engine = parse(&text(extra)).unwrap().engine;
            assert_eq!(engine, Engine { name: "mine".into(), upload: Upload::Form(form(encoding)) });
        }
    }

    #[test]
    fn mistakes_are_explained() {
        for (text, expected) in [
            ("engine = \"altavista\"", "There is no engine \"altavista\""),
            ("\nengine = google", "line 2"),
            ("colour = \"red\"", "unknown field `colour`"),
            ("key = \"F\"", "The key \"F\""),
            ("[engines.a]\naddress = \"file:///etc\"\nfield = \"x\"", "must start with https://"),
            ("[engines.a]\naddress = \"https://a\"\nfield = \"\"", "needs the name"),
            ("[engines.a]\naddress = \"https://a\"", "missing field `field`"),
            ("[engines.a]\naddress = \"https://a\"\nfield = \"x\"\nupload = \"ftp\"", "line 4"),
        ] {
            let message = parse(text).unwrap_err();
            assert!(message.contains(expected), "{message}");
        }
    }
}
