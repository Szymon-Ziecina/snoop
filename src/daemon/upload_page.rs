//! A local web page that hands the picture to a search site.
//!
//! The browser submits it like a normal upload form, so the site sees the user's usual browser and cookies.
use crate::engine::{Encoding, Form};
use crate::ipc;
use gtk4::glib;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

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
  {input}
</form>
<script>
  {script}
  document.querySelector("form").submit();
</script>
</html>
"#;

/// Puts the picture into the file field, which a page can't fill in directly.
const FILE_SCRIPT: &str = r#"const bytes = Uint8Array.from(atob("{data}"), character => character.charCodeAt(0));
  const transfer = new DataTransfer();
  transfer.items.add(new File([bytes], "image.jpg", { type: "image/jpeg" }));
  document.querySelector("input").files = transfer.files;"#;

fn escape(text: &str) -> String {
    glib::markup_escape_text(text).into()
}

fn html(name: &str, form: &Form, jpeg: &[u8]) -> String {
    let data = glib::base64_encode(jpeg);
    let field = escape(&form.field);
    let (input, script) = match form.encoding {
        Encoding::File => (format!(r#"<input type="file" name="{field}">"#), FILE_SCRIPT.replace("{data}", &data)),
        Encoding::Base64 => (format!(r#"<input type="hidden" name="{field}" value="{data}">"#), String::new()),
    };
    TEMPLATE
        .replace("{script}", &script)
        .replace("{input}", &input)
        .replace("{address}", &escape(&form.address))
        .replace("{name}", &escape(name))
}

/// Writes the page to a file that only the user can read, and deletes it after a short time.
pub fn create(name: &str, form: &Form, jpeg: &[u8]) -> std::io::Result<PathBuf> {
    let path = ipc::runtime_dir().join(format!("{FILE_PREFIX}{}.html", glib::uuid_string_random()));
    let mut file: File = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    let result = file.write_all(html(name, form, jpeg).as_bytes());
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

    fn form(address: &str, field: &str, encoding: Encoding) -> Form {
        Form { address: address.into(), field: field.into(), encoding }
    }

    #[test]
    fn files_are_put_into_the_file_field() {
        let page = html("Example", &form("https://example.com/up?a=1&b=2", "image", Encoding::File), b"picture");
        assert!(page.contains(r#"action="https://example.com/up?a=1&amp;b=2""#));
        assert!(page.contains(r#"<input type="file" name="image">"#));
        assert!(page.contains(r#"atob("cGljdHVyZQ==")"#));
        assert!(page.contains("<title>Searching with Example…</title>"));
    }

    #[test]
    fn base64_is_sent_as_text() {
        let page = html("Example", &form("https://example.com", "image", Encoding::Base64), b"picture");
        assert!(page.contains(r#"<input type="hidden" name="image" value="cGljdHVyZQ==">"#));
        assert!(!page.contains("DataTransfer"));
    }

    #[test]
    fn values_cannot_add_markup() {
        let page = html("<script>", &form("https://a/\"><b>", "\"x", Encoding::File), b"");
        assert!(!page.contains("<b>") && !page.contains("Searching with <script>"));
        assert!(page.contains(r#"name="&quot;x""#));
    }
}
