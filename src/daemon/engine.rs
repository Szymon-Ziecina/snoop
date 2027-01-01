//! The search sites and how each of them takes a picture.
use gtk4::glib;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoding {
    /// A file, as chosen in a file dialog.
    #[default]
    File,
    /// Text in the Base64 encoding.
    Base64,
}

/// An upload form, which the browser submits.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub address: String,
    /// The name of the form field that holds the picture.
    pub field: String,
    #[serde(default, rename = "upload")]
    pub encoding: Encoding,
}

impl Form {
    /// The site's name, or `None` if the address isn't a web address.
    pub fn host(&self) -> Option<String> {
        // GLib accepts spaces, even in the site's name.
        if self.address.contains(char::is_whitespace) {
            return None;
        }
        let address = glib::Uri::parse(&self.address, glib::UriFlags::NONE).ok()?;
        let is_web = ["https", "http"].contains(&address.scheme().as_str());
        address.host().filter(|host| is_web && !host.is_empty()).map(Into::into)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Upload {
    Form(Form),
    /// Yandex doesn't show results for a submitted form, so the picture is uploaded before the browser opens.
    Yandex,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    /// Shown to the user.
    pub name: String,
    pub upload: Upload,
}

/// The names of the built-in engines in the configuration.
pub const BUILT_IN: [&str; 5] = ["google", "bing", "yandex", "saucenao", "tineye"];

impl Engine {
    /// An engine from the user's settings.
    pub fn own(id: &str, form: Form) -> Self {
        Self { name: id.into(), upload: Upload::Form(form) }
    }

    /// Finds a built-in engine by its name in the configuration.
    pub fn built_in(id: &str) -> Option<Self> {
        let form = |name: &str, address: &str, field: &str, encoding| Self {
            name: name.into(),
            upload: Upload::Form(Form { address: address.into(), field: field.into(), encoding }),
        };
        Some(match id {
            "google" => form("Google", "https://lens.google.com/v3/upload?ep=ccm&s=4", "encoded_image", Encoding::File),
            "bing" => form(
                "Bing",
                "https://www.bing.com/images/search?view=detailv2&iss=sbiupload&FORM=SBIHMP&sbisrc=ImgPaste",
                "imageBin",
                Encoding::Base64,
            ),
            "yandex" => Self { name: "Yandex".into(), upload: Upload::Yandex },
            "saucenao" => form("SauceNAO", "https://saucenao.com/search.php", "file", Encoding::File),
            "tineye" => form("TinEye", "https://tineye.com/search", "image", Encoding::File),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_engine_exists_and_is_encrypted() {
        for id in BUILT_IN {
            match Engine::built_in(id).unwrap().upload {
                Upload::Form(form) => assert!(form.address.starts_with("https://"), "{id}"),
                Upload::Yandex => assert_eq!(id, "yandex"),
            }
        }
        assert_eq!(Engine::built_in("altavista"), None);
    }
}
