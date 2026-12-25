//! A local web page that hands the picture to a search site.
//!
//! The browser submits it like a normal upload form, so the site sees the user's usual browser and cookies.
use crate::ipc;
use gtk4::glib;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A site that accepts a picture as a file in a form.
#[derive(Clone, Debug)]
pub struct Engine {
    /// Shown to the user.
    pub name: String,
    pub address: String,
    /// The name of the form's file field.
    pub field: String,
}

impl Engine {
    pub fn google() -> Self {
        Self {
            name: "Google".into(),
            address: "https://lens.google.com/v3/upload?ep=ccm&s=4".into(),
            field: "encoded_image".into(),
        }
    }
}

const FILE_PREFIX: &str = "snoop-upload-";
/// The browser reads the page once. This leaves it enough time to start.
const PAGE_LIFETIME: Duration = Duration::from_secs(60);

const TEMPLATE: &str = r#"<!DOCTYPE html>
<html lang="en">
<meta charset="utf-8">
<meta name="referrer" content="no-referrer">
<meta name="color-scheme" content="dark light">
<title>Searching with {name}…</title>
<style>
  body { margin: 0; height: 100vh; display: grid; place-items: center; font: 16px system-ui, sans-serif; }
</style>
<p>Searching with {name}…</p>
<form method="post" enctype="multipart/form-data" action="{address}" hidden>
  <input type="file" name="{field}">
</form>
<script>
  const bytes = Uint8Array.from(atob("{data}"), character => character.charCodeAt(0));
  const transfer = new DataTransfer();
  transfer.items.add(new File([bytes], "image.jpg", { type: "image/jpeg" }));
  document.querySelector("input").files = transfer.files;
  document.querySelector("form").submit();
</script>
</html>
"#;

fn escape(text: &str) -> String {
    glib::markup_escape_text(text).into()
}

fn html(engine: &Engine, jpeg: &[u8]) -> String {
    TEMPLATE
        .replace("{name}", &escape(&engine.name))
        .replace("{address}", &escape(&engine.address))
        .replace("{field}", &escape(&engine.field))
        .replace("{data}", &glib::base64_encode(jpeg))
}

/// Writes the page to a file that only the user can read, and deletes it after a short time.
pub fn create(engine: &Engine, jpeg: &[u8]) -> std::io::Result<PathBuf> {
    let path = ipc::runtime_dir().join(format!("{FILE_PREFIX}{}.html", glib::uuid_string_random()));
    let mut file: File = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    let result = file.write_all(html(engine, jpeg).as_bytes());
    let created = path.clone();
    glib::timeout_add_once(PAGE_LIFETIME, move || {
        let _ = std::fs::remove_file(created);
    });
    result.map(|()| path)
}

/// Deletes pages that an earlier process didn't get to delete.
pub fn remove_leftovers() {
    let is_page =
        |path: &Path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(FILE_PREFIX));
    let files = std::fs::read_dir(ipc::runtime_dir()).into_iter().flatten().flatten();
    for path in files.map(|file| file.path()).filter(|path| is_page(path)) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_contains_the_form() {
        let page = html(&Engine::google(), b"picture");
        assert!(page.contains(r#"action="https://lens.google.com/v3/upload?ep=ccm&amp;s=4""#));
        assert!(page.contains(r#"<input type="file" name="encoded_image">"#));
        assert!(page.contains(r#"atob("cGljdHVyZQ==")"#));
        assert!(page.contains("<title>Searching with Google…</title>"));
    }

    #[test]
    fn values_cannot_add_markup() {
        let engine = Engine { name: "<script>".into(), address: "https://a/\"><b>".into(), field: "\"x".into() };
        let page = html(&engine, b"");
        assert!(!page.contains("<b>") && !page.contains("Searching with <script>"));
        assert!(page.contains(r#"name="&quot;x""#));
    }
}
