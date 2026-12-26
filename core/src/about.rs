use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::contract::Manifest;
use crate::details::{hidden, mask};

pub const MAX_VERSION: usize = 32;
pub const MAX_AUTHOR: usize = 64;
pub const MAX_LICENSE: usize = 64;
pub const MAX_HOMEPAGE: usize = 256;
pub const MAX_LOGO: usize = 16 * 1024;
pub const MAX_LOGO_SIDE: u32 = 512;
const LOGO_PREFIX: &str = "data:image/png;base64,";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub version: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub logo: Option<Arc<[u8]>>,
}

pub fn about(manifest: &Manifest) -> (About, Vec<&'static str>) {
    let mut dropped = Vec::new();
    let mut field = |name: &'static str, value: &Option<Value>, check: fn(&str) -> Option<String>| match value {
        None => None,
        Some(v) => {
            let checked = v.as_str().and_then(check);
            if checked.is_none() {
                dropped.push(name);
            }
            checked
        }
    };
    let author = field("author", &manifest.author, author);
    let license = field("license", &manifest.license, license);
    let homepage = field("homepage", &manifest.homepage, homepage);
    let logo = match &manifest.logo {
        None => None,
        Some(v) => {
            let checked = v.as_str().and_then(logo);
            if checked.is_none() {
                dropped.push("logo");
            }
            checked
        }
    };
    let about = About {
        version: version(&manifest.version),
        author,
        license,
        homepage,
        logo,
    };
    (about, dropped)
}

pub fn version(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && !value.chars().any(hidden)).then(|| value.chars().take(MAX_VERSION).collect())
}

fn author(value: &str) -> Option<String> {
    let value = value.trim();
    let chars = value.chars().count();
    ((1..=MAX_AUTHOR).contains(&chars) && value.len() <= 4 * MAX_AUTHOR && !value.chars().any(hidden))
        .then(|| mask(value))
}

fn license(value: &str) -> Option<String> {
    let value = value.trim();
    ((1..=MAX_LICENSE).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+()- ".contains(&b)))
    .then(|| value.to_owned())
}

fn homepage(value: &str) -> Option<String> {
    if value.len() > MAX_HOMEPAGE {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    let ok = url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.as_str().len() <= MAX_HOMEPAGE;
    ok.then(|| url.into())
}

pub fn logo(value: &str) -> Option<Arc<[u8]>> {
    let data = value.strip_prefix(LOGO_PREFIX)?;
    if data.len() > MAX_LOGO.div_ceil(3) * 4 {
        return None;
    }
    let bytes = STANDARD.decode(data).ok()?;
    (bytes.len() <= MAX_LOGO && complete_png(&bytes)).then(|| bytes.into())
}

fn complete_png(bytes: &[u8]) -> bool {
    let Some(mut rest) = bytes.strip_prefix(PNG) else {
        return false;
    };
    let (mut first, mut data) = (true, false);
    while rest.len() >= 12 {
        let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        if rest.len() < 12 + len {
            return false;
        }
        let (kind, body) = (&rest[4..8], &rest[8..8 + len]);
        let crc = u32::from_be_bytes([rest[8 + len], rest[9 + len], rest[10 + len], rest[11 + len]]);
        if crc32(&rest[4..8 + len]) != crc {
            return false;
        }
        if first {
            if kind != b"IHDR" || len != 13 {
                return false;
            }
            let side = |at: usize| u32::from_be_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]);
            if !(1..=MAX_LOGO_SIDE).contains(&side(0)) || !(1..=MAX_LOGO_SIDE).contains(&side(4)) {
                return false;
            }
            first = false;
        }
        data |= kind == b"IDAT";
        rest = &rest[12 + len..];
        if kind == b"IEND" {
            return data && rest.is_empty();
        }
    }
    false
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

#[cfg(test)]
pub fn test_png(width: u32, height: u32, pad: usize) -> Vec<u8> {
    let chunk = |kind: &[u8], body: &[u8]| {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let crc = crc32(&out[4..]);
        out.extend_from_slice(&crc.to_be_bytes());
        out
    };
    let mut header = width.to_be_bytes().to_vec();
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = PNG.to_vec();
    out.extend(chunk(b"IHDR", &header));
    out.extend(chunk(b"IDAT", &vec![0; 8 + pad]));
    out.extend(chunk(b"IEND", &[]));
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn manifest(extra: Value) -> Manifest {
        let mut m = json!({"version": "1.0.0", "setup": {"type": "object"}});
        m.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value(m).unwrap()
    }

    #[test]
    fn keeps_valid_fields() {
        let (about, dropped) = about(&manifest(json!({
            "author": " Ada Rivers ",
            "license": "MIT OR Apache-2.0",
            "homepage": "https://Bücher.example/casona"
        })));
        assert_eq!(
            about,
            About {
                version: Some("1.0.0".into()),
                author: Some("Ada Rivers".into()),
                license: Some("MIT OR Apache-2.0".into()),
                homepage: Some("https://xn--bcher-kva.example/casona".into()),
                logo: None,
            }
        );
        assert!(dropped.is_empty());
    }

    #[test]
    fn old_manifest_has_no_about_fields() {
        let (about, dropped) = about(&manifest(json!({})));
        assert_eq!(about.author, None);
        assert_eq!(about.homepage, None);
        assert!(dropped.is_empty());
    }

    #[test]
    fn drops_invalid_fields_only() {
        let (about, dropped) = about(&manifest(json!({
            "author": 5,
            "license": "MIT<script>",
            "homepage": "javascript:alert(1)"
        })));
        assert_eq!(about.version.as_deref(), Some("1.0.0"));
        assert_eq!((about.author, about.license, about.homepage), (None, None, None));
        assert_eq!(dropped, ["author", "license", "homepage"]);
    }

    #[test]
    fn refuses_hidden_and_long_text() {
        assert_eq!(author("Ada\u{202e}srevir"), None);
        assert_eq!(author("Ada\u{e0041}"), None);
        assert_eq!(author(""), None);
        assert_eq!(author(&"a".repeat(65)), None);
        assert_eq!(author("ada@example.com").as_deref(), Some("a•••@•••"));
        assert_eq!(license(&"M".repeat(65)), None);
        assert_eq!(version(" 1.2.3 ").as_deref(), Some("1.2.3"));
        assert_eq!(version(&"9".repeat(40)).map(|v| v.len()), Some(MAX_VERSION));
        assert_eq!(version("1\u{200b}"), None);
    }

    #[test]
    fn homepage_is_plain_https() {
        for bad in [
            "http://example.com",
            "https://user:pw@example.com",
            "https://example.com/?token=x",
            "https://example.com/#top",
            "data:text/html,hi",
            &format!("https://example.com/{}", "a".repeat(256)),
        ] {
            assert_eq!(homepage(bad), None, "{bad}");
        }
        assert_eq!(
            homepage("https://example.com:8443/x").as_deref(),
            Some("https://example.com:8443/x")
        );
    }
}

#[cfg(test)]
mod logo_tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::json;

    use super::*;

    fn uri(bytes: &[u8]) -> String {
        format!("{LOGO_PREFIX}{}", STANDARD.encode(bytes))
    }

    #[test]
    fn keeps_a_complete_small_png() {
        let bytes = test_png(64, 64, 0);
        assert_eq!(logo(&uri(&bytes)).as_deref(), Some(&bytes[..]));
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn refuses_anything_else() {
        let good = test_png(64, 64, 0);
        let mut flipped = good.clone();
        flipped[40] ^= 1;
        let mut trailing = good.clone();
        trailing.push(0);
        assert!(logo("https://example.com/logo.png").is_none());
        assert!(logo(&format!("data:image/svg+xml;base64,{}", STANDARD.encode("<svg/>"))).is_none());
        assert!(logo(&uri(b"<html>not a png</html>")).is_none());
        assert!(logo(&format!("{LOGO_PREFIX}!!!")).is_none());
        assert!(logo(&uri(&good[..good.len() - 12])).is_none());
        assert!(logo(&uri(&good[..20])).is_none());
        assert!(logo(&uri(&flipped)).is_none());
        assert!(logo(&uri(&trailing)).is_none());
        assert!(logo(&uri(&test_png(0, 64, 0))).is_none());
        assert!(logo(&uri(&test_png(1024, 64, 0))).is_none());
        assert!(logo(&uri(&test_png(64, 64, MAX_LOGO))).is_none());
    }

    #[test]
    fn drops_only_a_bad_logo() {
        let m: Manifest = serde_json::from_value(json!({
            "version": "1.0.0", "setup": {"type": "object"}, "author": "Ada", "logo": "data:text/html,hi"
        }))
        .unwrap();
        let (about, dropped) = about(&m);
        assert_eq!(about.author.as_deref(), Some("Ada"));
        assert!(about.logo.is_none());
        assert_eq!(dropped, ["logo"]);
    }
}
