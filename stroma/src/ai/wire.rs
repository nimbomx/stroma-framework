//! What the connectors share. Useful to write another [`Provider`](super::Provider).

use std::sync::LazyLock;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{HeaderName, HeaderValue};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::Value;

use super::{Fault, Reason};

static CLIENT: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(600))
        // A redirect would take the key somewhere else...
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())
});

/// The one that everybody shares.
pub(crate) fn client() -> Result<&'static reqwest::Client, Fault> {
    CLIENT.as_ref().map_err(|e| Fault::new(Reason::Down, e.clone()))
}

/// An answer that is not read yet.
pub struct Reply(reqwest::Response);

/// Sends the body. A bad status is already a failure, with the message of the provider. The key goes in `headers` and never in a failure.
pub async fn post(url: &str, headers: &[(&str, &str)], body: &Value) -> Result<Reply, Fault> {
    if !safe(url) {
        return Err(Fault::new(Reason::Request, "Con `http://` la llave viaja a la vista. Usa `https://`, o una dirección de esta máquina"));
    }
    let mut r = client()?.post(url).json(body);
    for (k, v) in headers {
        let bad = || Fault::new(Reason::Key, format!("La cabecera `{k}` tiene caracteres que no valen"));
        let mut v = HeaderValue::from_str(v).map_err(|_| bad())?;
        v.set_sensitive(true);
        r = r.header(HeaderName::from_bytes(k.as_bytes()).map_err(|_| bad())?, v);
    }
    let r = r.send().await.map_err(|e| Fault::new(Reason::Down, format!("No hay respuesta de {url}: {}", causes(&e))))?;
    let status = r.status().as_u16();
    if r.status().is_success() {
        return Ok(Reply(r));
    }
    let reason = match status {
        401 | 403 => Reason::Key,
        429 => Reason::Busy,
        408 | 409 | 500.. => Reason::Down,
        _ => Reason::Request,
    };
    let text = r.text().await.unwrap_or_default();
    Err(Fault::new(reason, format!("{status}: {}", message_of(&text))))
}

/// `https`, or this same machine.
fn safe(u: &str) -> bool {
    url::Url::parse(u).is_ok_and(|u| {
        u.scheme() == "https"
            || match u.host() {
                Some(url::Host::Domain(d)) => d == "localhost",
                Some(url::Host::Ipv4(i)) => i.is_loopback(),
                Some(url::Host::Ipv6(i)) => i.is_loopback(),
                None => false,
            }
    })
}

/// `reqwest` hides the reason in the causes.
fn causes(e: &reqwest::Error) -> String {
    let mut out = e.to_string();
    let mut e: &dyn std::error::Error = e;
    while let Some(s) = e.source() {
        out = s.to_string();
        e = s;
    }
    out
}

impl Reply {
    /// The whole answer.
    pub async fn json(self) -> Result<Value, Fault> {
        self.0.json().await.map_err(|e| if e.is_decode() { Fault::new(Reason::Reply, "La respuesta no es JSON") } else { gone(&e) })
    }

    /// The events of an answer that is still being written. Dropping them tells the provider to stop.
    pub fn events(self) -> Events {
        Events { body: self.0.bytes_stream().boxed(), kept: vec![], data: String::new() }
    }
}

fn gone(e: &reqwest::Error) -> Fault {
    Fault::new(Reason::Down, format!("La respuesta se cortó: {}", causes(e)))
}

/// Server-sent events.
pub struct Events {
    body: futures_util::stream::BoxStream<'static, reqwest::Result<bytes::Bytes>>,
    kept: Vec<u8>,
    data: String,
}

impl Events {
    /// The next event as JSON, or `None` at the end. What is not JSON, such as the final `[DONE]`, is left out.
    pub async fn next(&mut self) -> Result<Option<Value>, Fault> {
        const TOO_BIG: usize = 32 * 1024 * 1024;
        loop {
            while let Some(i) = self.kept.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.kept.drain(..=i).collect();
                let line = String::from_utf8_lossy(&line);
                let line = line.trim_end_matches(['\n', '\r']);
                if let Some(d) = line.strip_prefix("data:") {
                    self.data += d.strip_prefix(' ').unwrap_or(d);
                    self.data.push('\n');
                } else if line.is_empty()
                    && let Ok(v) = serde_json::from_str(&std::mem::take(&mut self.data))
                {
                    return Ok(Some(v));
                }
            }
            if self.kept.len() + self.data.len() > TOO_BIG {
                return Err(Fault::new(Reason::Reply, "La respuesta trae un evento demasiado grande"));
            }
            match self.body.next().await {
                None => return Ok(None),
                Some(Ok(b)) => self.kept.extend_from_slice(&b),
                Some(Err(e)) => return Err(gone(&e)),
            }
        }
    }
}

/// The failure of a stream that ended before its last event.
pub fn cut() -> Fault {
    Fault::new(Reason::Down, "La respuesta se cortó antes de terminar")
}

/// The failure of a tool call whose arguments are not whole. It must not run.
pub fn half() -> Fault {
    Fault::new(Reason::Reply, "Los argumentos de una herramienta llegaron rotos")
}

/// The arguments that a provider sends as text. Empty ones are an empty object.
pub fn args(text: &str) -> Result<Value, Fault> {
    if text.trim().is_empty() { Ok(Value::Object(Default::default())) } else { serde_json::from_str(text).map_err(|_| half()) }
}

/// The failure that a provider sends in the middle of an answer.
pub fn broken(kind: &str, message: &str) -> Fault {
    let reason = if ["rate_limit", "overloaded", "usage_limit"].iter().any(|k| kind.contains(k)) {
        Reason::Busy
    } else if kind.contains("invalid_request") {
        Reason::Request
    } else {
        Reason::Down
    };
    Fault::new(reason, message)
}

/// The providers all use `{"error":{"message":..}}`, and Gemini puts it in a list.
fn message_of(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    text(v.get(0).unwrap_or(&v), "/error/message").into()
}

/// The text at a JSON pointer, or an empty one.
pub fn text<'a>(v: &'a Value, at: &str) -> &'a str {
    v.pointer(at).and_then(Value::as_str).unwrap_or("")
}
/// The number at a JSON pointer, or zero.
pub fn number(v: &Value, at: &str) -> u64 {
    v.pointer(at).and_then(Value::as_u64).unwrap_or(0)
}
/// The list at a JSON pointer, or an empty one.
pub fn list<'a>(v: &'a Value, at: &str) -> &'a [Value] {
    v.pointer(at).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}
/// Adds text to the text that is in `key`.
pub(super) fn grow(v: &mut Value, key: &str, more: &str) {
    let all = format!("{}{more}", v[key].as_str().unwrap_or(""));
    v[key] = all.into();
}

/// The schema of a type in the form that the providers take: everything inside, no extra keys, and without the limits that they refuse.
/// The limits are not lost, because the type checks them when it reads the answer.
pub fn schema<T: JsonSchema>() -> Value {
    let mut v = SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true).into_generator().into_root_schema_for::<T>().to_value();
    if let Some(o) = v.as_object_mut() {
        o.shift_remove("$schema");
        o.shift_remove("title");
    }
    close(&mut v);
    v
}

fn close(v: &mut Value) {
    const LIMITS: [&str; 11] = [
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "multipleOf",
        "minLength",
        "maxLength",
        "minItems",
        "maxItems",
        "uniqueItems",
        "default",
    ];
    match v {
        Value::Array(a) => a.iter_mut().for_each(close),
        Value::Object(o) => {
            for k in LIMITS {
                o.shift_remove(k);
            }
            if o.get("format").and_then(Value::as_str).is_some_and(|f| f.starts_with("int") || f.starts_with("uint") || f == "float" || f == "double") {
                o.shift_remove("format");
            }
            for (k, x) in o.iter_mut() {
                match (k.as_str(), x) {
                    // A property may be called `minimum`, so the names inside are kept...
                    ("properties" | "$defs", Value::Object(p)) => p.values_mut().for_each(close),
                    ("enum" | "const" | "required", _) => {}
                    (_, x) => close(x),
                }
            }
            if o.contains_key("properties") && !o.contains_key("additionalProperties") {
                o.insert("additionalProperties".into(), false.into());
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn el_esquema_queda_como_lo_piden() {
        #[derive(JsonSchema)]
        #[allow(dead_code)]
        struct Caja {
            /// Cuántas hay.
            minimum: u8,
            dentro: Option<Vec<Cosa>>,
        }
        #[derive(JsonSchema)]
        #[allow(dead_code)]
        struct Cosa {
            nombre: String,
        }
        let v = schema::<Caja>();
        assert_eq!(v["properties"]["minimum"], json!({"type": "integer", "description": "Cuántas hay."}));
        assert_eq!(v["properties"]["dentro"]["items"]["additionalProperties"], json!(false));
        assert_eq!((&v["additionalProperties"], &v["required"]), (&json!(false), &json!(["minimum"])));
    }

    #[test]
    fn una_llave_no_viaja_a_la_vista() {
        assert!(safe("https://a.test") && safe("http://127.0.0.1:4000/x") && safe("http://localhost:1"));
        assert!(!safe("http://a.test") && !safe("http://localhost.a.test") && !safe("x"));
        assert_eq!(message_of(r#"[{"error":{"code":400,"message":"llave mala"}}]"#), "llave mala");
    }
}
