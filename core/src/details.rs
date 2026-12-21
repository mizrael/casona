use serde_json::{Map, Value};

pub const MAX_BYTES: usize = 4096;
const MAX_DEPTH: usize = 4;
const MAX_ITEMS: usize = 32;
const MAX_KEY: usize = 64;
const MAX_STRING: usize = 256;
const MAX_WORD: usize = 32;
const MAX_CODE: usize = 31;
const SECRET_KEYS: [&str; 12] = [
    "password",
    "passwd",
    "pwd",
    "token",
    "secret",
    "key",
    "authorization",
    "cookie",
    "refresh",
    "credential",
    "rtsp",
    "session",
];

pub fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2069}'
                | '\u{feff}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

pub fn token_like(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    word.len() >= MAX_WORD
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-' | '.'))
}

fn secret_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    SECRET_KEYS.iter().any(|s| key.contains(s))
}

fn url_with_userinfo(text: &str) -> bool {
    text.match_indices("://").any(|(at, _)| {
        text[at + 3..]
            .split(|c: char| matches!(c, '/' | '?' | '#') || c.is_whitespace())
            .next()
            .is_some_and(|authority| authority.contains('@'))
    })
}

pub fn assigns_secret(lower: &str) -> bool {
    SECRET_KEYS.iter().any(|k| {
        lower.match_indices(k).any(|(at, _)| {
            lower[at + k.len()..]
                .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                .trim_start()
                .starts_with(['=', ':'])
        })
    })
}

fn mask_email(word: &str) -> Option<String> {
    let (before, after) = word.split_once('@')?;
    let first = before.chars().find(|c| c.is_alphanumeric())?;
    after
        .chars()
        .any(char::is_alphanumeric)
        .then(|| format!("{first}•••@•••"))
}

fn text(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if value.chars().any(hidden) || lower.contains("rtsp") || url_with_userinfo(value) || assigns_secret(&lower) {
        return None;
    }
    let mut out = Vec::new();
    for word in value.split(' ') {
        if token_like(word) {
            return None;
        }
        out.push(mask_email(word).unwrap_or_else(|| word.to_owned()));
    }
    Some(out.join(" ").chars().take(MAX_STRING).collect())
}

fn clean(value: Value, depth: usize) -> Option<Value> {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => Some(value),
        Value::String(s) => text(&s).map(Value::String),
        Value::Array(items) if depth < MAX_DEPTH => Some(Value::Array(
            items
                .into_iter()
                .take(MAX_ITEMS)
                .filter_map(|v| clean(v, depth + 1))
                .collect(),
        )),
        Value::Object(map) if depth < MAX_DEPTH => Some(Value::Object(object(map, depth))),
        _ => None,
    }
}

fn object(map: Map<String, Value>, depth: usize) -> Map<String, Value> {
    map.into_iter()
        .filter(|(k, _)| {
            !k.is_empty()
                && k.len() <= MAX_KEY
                && k.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                && !secret_key(k)
        })
        .take(MAX_ITEMS)
        .filter_map(|(k, v)| clean(v, depth + 1).map(|v| (k, v)))
        .collect()
}

pub fn mask(value: &str) -> String {
    value
        .split(' ')
        .map(|w| mask_email(w).unwrap_or_else(|| w.to_owned()))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn sanitize(value: Value) -> Option<Value> {
    let Value::Object(map) = value else {
        return None;
    };
    let map = object(map, 0);
    if map.is_empty() {
        return None;
    }
    let value = Value::Object(map);
    (serde_json::to_vec(&value).ok()?.len() <= MAX_BYTES).then_some(value)
}

pub fn code(code: &str) -> Option<String> {
    (!code.is_empty()
        && code.len() <= MAX_CODE
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')))
    .then(|| code.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn drops_secret_keys_at_any_depth() {
        let input = json!({
            "Password": "hunter2",
            "user_passwd": "x",
            "access_token": "t",
            "clientSecret": "s",
            "api_key": "k",
            "Authorization": "Bearer abc",
            "set-cookie": "a=b",
            "refresh": "r",
            "credentials": {"user": "u"},
            "rtsp_url": "cam",
            "session_id": "s",
            "status": 401,
            "nested": {"deep": {"token": "t", "ok": true}, "list": [{"secret": 1, "n": 2}]}
        });
        assert_eq!(
            sanitize(input),
            Some(json!({"status": 401, "nested": {"deep": {"ok": true}, "list": [{"n": 2}]}}))
        );
    }

    #[test]
    fn masks_emails_and_drops_credential_values() {
        let input = json!({
            "username": "guido@example.com",
            "who": "signed in as Bob.Smith@corp.example now",
            "stream": "rtsp://cam/1",
            "url": "https://user:pass@example.com/x",
            "other": "mqtt://admin@broker:1883",
            "plain": "https://example.com/a@b",
            "jwt": "eyJhbGciOiJIUzI1NiJ9abcdefghijklmnop.qrs",
            "bidi": "abc\u{202e}def",
            "nl": "a\nb",
            "at": "@",
            "header": "Cookie: sid=abc",
            "query": "https://example.com/cb?code=1&access_token=abc",
            "conf": "password = hunter2",
            "note": "the key is ready",
        });
        assert_eq!(
            sanitize(input),
            Some(json!({
                "username": "g•••@•••",
                "who": "signed in as B•••@••• now",
                "plain": "h•••@•••",
                "at": "@",
                "note": "the key is ready",
            }))
        );
    }

    #[test]
    fn bounds_depth_items_strings_and_size() {
        let deep = json!({"a": {"b": {"c": {"d": {"e": 1}}, "k": 1}}});
        assert_eq!(sanitize(deep), Some(json!({"a": {"b": {"c": {}, "k": 1}}})));

        let many: Map<String, Value> = (0..40).map(|i| (format!("k{i}"), json!(i))).collect();
        let out = sanitize(Value::Object(many)).unwrap();
        assert_eq!(out.as_object().unwrap().len(), MAX_ITEMS);

        let long = sanitize(json!({"s": "ab ".repeat(200), "l": (0..100).collect::<Vec<_>>()})).unwrap();
        assert_eq!(long["s"].as_str().unwrap().chars().count(), MAX_STRING);
        assert_eq!(long["l"].as_array().unwrap().len(), MAX_ITEMS);

        let big: Map<String, Value> = (0..32).map(|i| (format!("k{i}"), json!("ab ".repeat(80)))).collect();
        assert_eq!(sanitize(Value::Object(big)), None);
    }

    #[test]
    fn only_non_empty_objects_are_kept() {
        for bad in [
            json!(null),
            json!("text"),
            json!([1]),
            json!(1),
            json!({}),
            json!({"token": "x"}),
        ] {
            assert_eq!(sanitize(bad.clone()), None, "{bad}");
        }
        let weird = json!({"": 1, "a\u{0}": 2, "x@y.z": 3, "pаssword": "cyrillic a", "has space": 1, "ok": 1});
        assert_eq!(sanitize(weird), Some(json!({"ok": 1})));
    }

    #[test]
    fn codes_are_short_identifiers() {
        assert_eq!(
            code("NotAuthorizedException").as_deref(),
            Some("NotAuthorizedException")
        );
        assert_eq!(code("http.429").as_deref(), Some("http.429"));
        for bad in ["", "exit 1", "a/b", "x".repeat(32).as_str(), "é"] {
            assert_eq!(code(bad), None, "{bad:?}");
        }
    }
}
