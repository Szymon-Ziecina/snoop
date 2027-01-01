//! Settings from `~/.config/snoop/config.toml`. Every setting is optional, and so is the file.
use crate::chooser::Choice;
use crate::engine::{BUILT_IN, Encoding, Engine, Form, Upload};
use crate::hotkey;
use gtk4::glib;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::PathBuf;

pub const DEFAULT_KEY: &str = "SUPER + SHIFT + F";

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// `None` until the user has chosen one. There is no default, because pictures are sent there.
    pub engine: Option<Engine>,
    /// The engines that the user has added.
    pub own_engines: BTreeMap<String, Form>,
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
    parse(&read()?)
}

fn read() -> Result<String, String> {
    match std::fs::read_to_string(path()) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("config.toml can't be read: {error}")),
    }
}

/// Writes the chosen engine to the file and keeps everything else in it. The error is a sentence for the user.
pub fn save_engine(choice: &Choice) -> Result<(), String> {
    let text = with_engine(&read()?, choice);
    // A file that Snoop can't read afterwards would be worse than asking again.
    parse(&text)?;
    let path = path();
    std::fs::create_dir_all(path.parent().expect("has a folder"))
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|error| format!("Your choice can't be saved in config.toml: {error}"))
}

/// Adds the chosen engine to the contents of a file that doesn't set one.
fn with_engine(text: &str, choice: &Choice) -> String {
    let quoted = |text: &str| toml::Value::from(text).to_string();
    let setting = format!("engine = {}", quoted(&choice.id));
    let is_disabled_setting = |line: &&str| {
        let content = line.trim_start_matches(['#', ' ']);
        line.starts_with('#') && content.strip_prefix("engine").is_some_and(|rest| rest.trim_start().starts_with('='))
    };
    // Settings after the first table would belong to that table.
    let mut lines: Vec<&str> = text.lines().collect();
    let top_level = lines.iter().take_while(|line| !line.trim_start().starts_with('['));
    match top_level.clone().position(is_disabled_setting) {
        Some(index) => lines[index] = &setting,
        None => lines.insert(0, &setting),
    }
    let mut text = lines.join("\n") + "\n";
    if choice.is_new
        && let Upload::Form(form) = &choice.engine.upload
    {
        let (id, address, field) = (quoted(&choice.id), quoted(&form.address), quoted(&form.field));
        text += &format!("\n[engines.{id}]\naddress = {address}\nfield = {field}\n");
        if form.encoding == Encoding::Base64 {
            text += "upload = \"base64\"\n";
        }
    }
    text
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
    let engine = settings.engine.map(|id| find_engine(&id, &settings.engines)).transpose()?;
    Ok(Config { engine, own_engines: settings.engines, key })
}

/// The user's own engines come first, so that they can replace built-in ones.
fn find_engine(id: &str, own: &BTreeMap<String, Form>) -> Result<Engine, String> {
    if let Some(form) = own.get(id) {
        return Ok(Engine::own(id, form.clone()));
    }
    Engine::built_in(&id.to_lowercase()).ok_or_else(|| {
        let names: Vec<&str> = BUILT_IN.into_iter().chain(own.keys().map(String::as_str)).collect();
        format!("There is no engine \"{id}\". Set engine in config.toml to one of: {}.", names.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_engine_has_no_default() {
        let config = parse("").unwrap();
        assert_eq!((config.engine, config.key.as_str()), (None, "SUPER + SHIFT + F"));
    }

    #[test]
    fn a_chosen_engine_is_added_to_the_file() {
        let bing = Choice { id: "bing".into(), engine: Engine::built_in("bing").unwrap(), is_new: false };
        assert_eq!(with_engine("", &bing), "engine = \"bing\"\n");
        assert_eq!(
            with_engine("# Site\n# engine = \"google\"\nkey = \"F12\"\n", &bing),
            "# Site\nengine = \"bing\"\nkey = \"F12\"\n"
        );
        let text = with_engine("[engines.a]\n# engine = \"a\"\naddress = \"https://a\"\nfield = \"x\"\n", &bing);
        assert!(text.starts_with("engine = \"bing\"\n[engines.a]\n# engine"), "{text}");
        assert_eq!(parse(&text).unwrap().engine, Some(bing.engine));
    }

    #[test]
    fn a_new_engine_is_added_to_the_file() {
        for encoding in [Encoding::File, Encoding::Base64] {
            let form = Form { address: "https://example.com/?a=\"b\"".into(), field: "the 'image'".into(), encoding };
            let engine = Engine::own("example.com", form);
            let choice = Choice { id: "example.com".into(), engine: engine.clone(), is_new: true };
            let config = parse(&with_engine("key = \"F12\"", &choice)).unwrap();
            assert_eq!((config.engine, config.key.as_str()), (Some(engine), "F12"));
        }
    }

    #[test]
    fn settings_are_read() {
        let config = parse("engine = \"Bing\"\nkey = \"ctrl+alt+i\"").unwrap();
        assert_eq!((config.engine.unwrap().name.as_str(), config.key.as_str()), ("Bing", "CTRL + ALT + I"));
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
            assert_eq!(engine, Some(Engine::own("mine", form(encoding))));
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
