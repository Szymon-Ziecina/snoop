//! Uploads a picture to Yandex and returns the address of the results.
use gtk4::glib;
use std::io::Write;
use std::process::{Command, Stdio};

const UPLOAD_ADDRESS: &str =
    "https://yandex.com/images-apphost/image-download?images_avatars_size=preview&images_avatars_namespace=images-cbir";
const REFUSED: &str = "Yandex didn't take the picture. Try again, or choose another engine in config.toml.";

pub fn upload(jpeg: &[u8]) -> Result<String, String> {
    let mut curl = Command::new("curl")
        .args(["--disable", "--silent", "--fail", "--max-time", "20", "--header", "Content-Type: image/jpeg"])
        .args(["--data-binary", "@-", UPLOAD_ADDRESS])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Searching with Yandex needs curl. Install it and try again.")?;
    // Closing the pipe ends the input. If curl stops early, its exit status tells.
    let _ = curl.stdin.take().expect("requested above").write_all(jpeg);
    let output = curl.wait_with_output().map_err(|_| REFUSED)?;
    match output.status.code() {
        Some(0) => results_address(&output.stdout).ok_or_else(|| REFUSED.into()),
        Some(5..=7 | 28) => Err("Yandex can't be reached. Check the internet connection.".into()),
        _ => Err(REFUSED.into()),
    }
}

fn results_address(reply: &[u8]) -> Option<String> {
    let reply: serde_json::Value = serde_json::from_slice(reply).ok()?;
    let id = glib::Uri::escape_string(reply["cbir_id"].as_str()?, None, false);
    Some(format!("https://yandex.com/images/search?rpt=imageview&cbir_id={id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_results() {
        assert_eq!(
            results_address(br#"{"cbir_id":"123/a&b"}"#).unwrap(),
            "https://yandex.com/images/search?rpt=imageview&cbir_id=123%2Fa%26b"
        );
        for refused in [&b"<html>"[..], b"{}", br#"{"cbir_id":5}"#] {
            assert_eq!(results_address(refused), None);
        }
    }
}
