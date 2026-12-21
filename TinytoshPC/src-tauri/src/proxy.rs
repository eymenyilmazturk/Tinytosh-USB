//! Performs the HTTP requests the device asks for over USB, so the device itself needs no network.

use serde_json::{Map, Value};
use std::collections::HashMap;
use std::time::Duration;

/// Must stay below MAX_LINE_CHARS in the firmware's UsbLink.h
const MAX_BODY_BYTES: usize = 29_000;
const MAX_ERROR_CHARS: usize = 200;
const DEFAULT_TIMEOUT_MS: u64 = 5000;

#[derive(serde::Deserialize)]
pub struct DeviceRequest {
    id: u32,
    method: String,
    url: String,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    filter: Option<Value>,
}

/// Runs one `HTTP_REQ` payload and returns the `HTTP_RES` line for the device.
/// None means the request was unreadable and there is no id to answer to.
pub fn handle(agent: &ureq::Agent, json: &str) -> Option<String> {
    let request: DeviceRequest = serde_json::from_str(json).ok()?;
    let (code, body) = perform(agent, &request);
    Some(format!("HTTP_RES:{}:{}:{}:{}\n", request.id, code, body.len(), body))
}

/// Code 0 means no usable answer came back, the body then holds the reason.
pub fn perform(agent: &ureq::Agent, request: &DeviceRequest) -> (u16, String) {
    if !request.url.starts_with("http://") && !request.url.starts_with("https://") {
        return (0, "Invalid URL".into());
    }

    let mut call = agent
        .request(&request.method, &request.url)
        .timeout(Duration::from_millis(request.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS)));
    for (name, value) in &request.headers {
        call = call.set(name, value);
    }

    let result = match &request.body {
        Some(body) => call.send_string(body),
        None => call.call(),
    };

    let response = match result {
        Ok(response) => response,
        Err(ureq::Error::Status(code, response)) => {
            return (code, one_line(&response.into_string().unwrap_or_default()));
        }
        Err(ureq::Error::Transport(error)) => {
            return (0, match error.kind() {
                ureq::ErrorKind::Dns => "PC has no internet".into(),
                _ => one_line(&format!("{}", error.kind())),
            });
        }
    };

    let code = response.status();
    let text = match response.into_string() {
        Ok(text) => text,
        Err(error) => return (0, one_line(&error.to_string())),
    };
    let json: Value = match serde_json::from_str(&text) {
        Ok(json) => json,
        Err(_) => return (0, "Server sent invalid JSON".into()),
    };

    let json = match &request.filter {
        Some(filter) => apply_filter(&json, filter),
        None => json,
    };
    let body = json.to_string();
    if body.len() > MAX_BODY_BYTES {
        return (0, "Response too large for device".into());
    }
    (code, body)
}

/// Same rules as ArduinoJson's DeserializationOption::Filter: `true` keeps a value, objects keep the
/// listed keys (`*` matches any), and the first element of an array applies to every element.
fn apply_filter(value: &Value, filter: &Value) -> Value {
    match (filter, value) {
        (Value::Bool(true), _) => value.clone(),
        (Value::Object(rules), Value::Object(fields)) => {
            let mut kept = Map::new();
            for (key, field) in fields {
                if let Some(rule) = rules.get(key).or_else(|| rules.get("*")) {
                    if is_kept(field, rule) {
                        kept.insert(key.clone(), apply_filter(field, rule));
                    }
                }
            }
            Value::Object(kept)
        }
        (Value::Array(rules), Value::Array(items)) => match rules.first() {
            Some(rule) => Value::Array(
                items.iter().filter(|item| is_kept(item, rule)).map(|item| apply_filter(item, rule)).collect(),
            ),
            None => Value::Array(Vec::new()),
        },
        _ => Value::Null,
    }
}

fn is_kept(value: &Value, filter: &Value) -> bool {
    matches!(
        (filter, value),
        (Value::Bool(true), _) | (Value::Object(_), Value::Object(_)) | (Value::Array(_), Value::Array(_))
    )
}

fn one_line(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_ERROR_CHARS).collect();
    clean.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn filter_keeps_only_listed_fields() {
        let value = json!({"ac": [{"hex": "a1", "lat": 1.5, "junk": 1}, {"hex": "b2"}], "now": 5});
        let filter = json!({"ac": [{"hex": true, "lat": true}]});
        assert_eq!(apply_filter(&value, &filter), json!({"ac": [{"hex": "a1", "lat": 1.5}, {"hex": "b2"}]}));
    }

    #[test]
    fn filter_supports_wildcard_and_skips_mismatched_types() {
        let filter = json!({"*": {"eur": true}});
        assert_eq!(apply_filter(&json!({"date": "x", "usd": {"eur": 0.9, "gbp": 0.8}}), &filter), json!({"usd": {"eur": 0.9}}));
    }

    #[test]
    fn unreachable_server_is_reported_with_exact_length() {
        let agent = ureq::agent();
        let line = handle(&agent, r#"{"id":7,"method":"GET","url":"http://127.0.0.1:1/","timeout_ms":2000}"#).unwrap();
        let parts: Vec<&str> = line.trim_end_matches('\n').splitn(5, ':').collect();
        assert_eq!(&parts[..3], &["HTTP_RES", "7", "0"]);
        assert_eq!(parts[3].parse::<usize>().unwrap(), parts[4].len());
    }

    #[test]
    fn rejects_other_schemes_and_garbage() {
        let agent = ureq::agent();
        assert!(handle(&agent, r#"{"id":1,"method":"GET","url":"file:///c:/x"}"#).unwrap().contains("Invalid URL"));
        assert!(handle(&agent, "not json").is_none());
    }
}
