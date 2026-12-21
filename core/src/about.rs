use serde_json::Value;

use crate::contract::Manifest;
use crate::details::{hidden, mask};

pub const MAX_VERSION: usize = 32;
pub const MAX_AUTHOR: usize = 64;
pub const MAX_LICENSE: usize = 64;
pub const MAX_HOMEPAGE: usize = 256;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub version: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub homepage: Option<String>,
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
    let about = About {
        version: version(&manifest.version),
        author,
        license,
        homepage,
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
