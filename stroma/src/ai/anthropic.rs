//! The connector for Claude, over the Messages API.

use serde_json::{Value, json};

use super::wire::{self, list, number, text};
use super::{Answer, Call, Ear, Fault, Message, Provider, Raw, Reason, Request, Role, Stop, Usage};

/// Claude.
#[derive(Clone)]
pub struct Anthropic {
    key: String,
    model: String,
    effort: String,
    fallback: bool,
    url: String,
}

impl Anthropic {
    /// Read the key from the environment. The model is a name such as `claude-opus-5-6`.
    pub fn new(key: impl Into<String>, model: &str) -> Self {
        Self { key: key.into(), model: model.into(), effort: String::new(), fallback: !model.contains("haiku"), url: "https://api.anthropic.com".into() }
    }
    /// `low`, `medium`, `high`, `xhigh` or `max`. Without it, the model uses its own.
    pub fn effort(mut self, e: &str) -> Self {
        self.effort = e.into();
        self
    }
    /// If the model refuses for safety reasons, Anthropic asks another of its models. It is on, except for Claude Haiku, which does not have it.
    pub fn fallback(mut self, on: bool) -> Self {
        self.fallback = on;
        self
    }
    /// Another address, such as a proxy of yours.
    pub fn url(mut self, u: &str) -> Self {
        self.url = u.trim_end_matches('/').into();
        self
    }

    fn body(&self, req: &Request, live: bool) -> Value {
        // The beginning of a conversation repeats in each step, so it is read from the cache.
        let mut o = json!({ "model": self.model, "max_tokens": req.max_tokens, "cache_control": { "type": "ephemeral" } });
        if self.fallback {
            o["fallbacks"] = "default".into();
        }
        if !req.system.is_empty() {
            o["system"] = req.system.as_str().into();
        }
        o["messages"] = req.messages.iter().map(message).collect();
        if !req.tools.is_empty() {
            o["tools"] = req.tools.iter().map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.input_schema })).collect();
        }
        if !self.effort.is_empty() {
            o["output_config"]["effort"] = self.effort.as_str().into();
        }
        if let Some(s) = &req.shape {
            o["output_config"]["format"] = json!({ "type": "json_schema", "schema": s.schema });
        }
        if live {
            o["stream"] = true.into();
        }
        o
    }
}

fn message(m: &Message) -> Value {
    let role = if m.role == Role::User { "user" } else { "assistant" };
    if let Some(r) = m.raw.as_ref().filter(|r| r.by == "anthropic") {
        return json!({ "role": role, "content": r.json });
    }
    let mut c: Vec<Value> = m.images.iter().map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": i.mime, "data": i.data } })).collect();
    if !m.text.is_empty() {
        c.push(json!({ "type": "text", "text": m.text }));
    }
    c.extend(m.calls.iter().map(|x| json!({ "type": "tool_use", "id": x.id, "name": x.name, "input": x.args })));
    c.extend(m.results.iter().map(|r| json!({ "type": "tool_result", "tool_use_id": r.id, "content": r.text, "is_error": r.is_error })));
    json!({ "role": role, "content": c })
}

impl Provider for Anthropic {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let mut headers = vec![("x-api-key", self.key.as_str()), ("anthropic-version", "2026-10-21")];
        if self.fallback {
            headers.push(("anthropic-beta", "server-side-fallback-2026-07-01"));
        }
        let r = wire::post(&format!("{}/v1/messages", self.url), &headers, &self.body(req, ear.is_live())).await?;
        if ear.is_live() { gather(r.events(), ear).await } else { read(r.json().await?) }
    }
}

/// Builds the same JSON that arrives whole when nobody listens, so both are read in the same way.
async fn gather(mut events: wire::Events, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
    let mut head = Value::Null;
    // Each block, and its arguments, which arrive as pieces of JSON.
    let mut blocks: Vec<(Value, String)> = vec![];
    let mut half = false;
    while let Some(mut e) = events.next().await? {
        match text(&e, "/type") {
            "message_start" => head = e["message"].take(),
            "content_block_start" => {
                let b = e["content_block"].take();
                ear.hear(text(&b, "/text")).await?;
                blocks.push((b, String::new()));
            }
            "content_block_delta" => {
                let (Some((b, args)), d) = (blocks.last_mut(), &e["delta"]) else { continue };
                match text(d, "/type") {
                    "text_delta" => {
                        wire::grow(b, "text", text(d, "/text"));
                        ear.hear(text(d, "/text")).await?;
                    }
                    "thinking_delta" => wire::grow(b, "thinking", text(d, "/thinking")),
                    "signature_delta" => wire::grow(b, "signature", text(d, "/signature")),
                    "input_json_delta" => *args += text(d, "/partial_json"),
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let Some((b, args)) = blocks.last_mut().filter(|x| !x.1.is_empty()) {
                    match serde_json::from_str(args) {
                        Ok(v) => b["input"] = v,
                        Err(_) => half = true,
                    }
                }
            }
            "message_delta" => {
                head["stop_reason"] = e["delta"]["stop_reason"].take();
                if let Value::Object(u) = e["usage"].take() {
                    for (k, n) in u.into_iter().filter(|(_, n)| n.is_u64()) {
                        head["usage"][k] = n;
                    }
                }
            }
            "message_stop" => {
                head["content"] = blocks.into_iter().map(|b| b.0).collect();
                let a = read(head)?;
                // An answer that the limit cut may leave half an argument, and there no call runs.
                return if half && a.stop == Stop::Tools { Err(wire::half()) } else { Ok(a) };
            }
            "error" => return Err(wire::broken(text(&e, "/error/type"), text(&e, "/error/message"))),
            _ => {}
        }
    }
    Err(wire::cut())
}

fn read(mut v: Value) -> Result<Answer, Fault> {
    let stop = match text(&v, "/stop_reason") {
        "tool_use" => Stop::Tools,
        "max_tokens" | "model_context_window_exceeded" => Stop::MaxTokens,
        "refusal" => Stop::Refused,
        "pause_turn" => Stop::Paused,
        "schema_enforcement_failed" => return Err(Fault::new(Reason::Down, "El modelo no logró seguir el esquema. Vuelve a preguntar")),
        "" => return Err(Fault::new(Reason::Reply, "La respuesta no trae `stop_reason`")),
        _ => Stop::End,
    };
    let mut out = Message::empty(Role::Assistant);
    for c in list(&v, "/content") {
        match text(c, "/type") {
            "text" => out.text += text(c, "/text"),
            // A tool call that was cut in half must not run.
            "tool_use" if stop == Stop::Tools => out.calls.push(Call { id: text(c, "/id").into(), name: text(c, "/name").into(), args: c["input"].clone() }),
            _ => {}
        }
    }
    let cached = number(&v, "/usage/cache_read_input_tokens");
    let input = number(&v, "/usage/input_tokens") + cached + number(&v, "/usage/cache_creation_input_tokens");
    let usage = Usage { input, output: number(&v, "/usage/output_tokens"), cached, ..Usage::default() };
    out.raw = Some(Raw { by: "anthropic".into(), json: v["content"].take() });
    Ok(Answer { message: out, stop, usage, model: text(&v, "/model").into() })
}
