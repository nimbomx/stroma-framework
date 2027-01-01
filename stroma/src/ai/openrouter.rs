//! The connector for OpenRouter, and for any server that speaks Chat Completions.

use serde_json::{Value, json};

use super::wire::{self, list, number, text};
use super::{Answer, Call, Ear, Fault, Message, Provider, Raw, Reason, Request, Role, Stop, Usage, openai::marked};

/// The models of OpenRouter. With another `url` it serves for a model on your own machine.
#[derive(Clone)]
pub struct OpenRouter {
    key: String,
    model: String,
    effort: String,
    url: String,
}

impl OpenRouter {
    /// Read the key from the environment. The model has the company and the name, such as `anthropic/claude-opus-5.6`.
    pub fn new(key: impl Into<String>, model: &str) -> Self {
        Self { key: key.into(), model: model.into(), effort: String::new(), url: "https://openrouter.ai/api/v1".into() }
    }
    /// `low`, `medium` or `high`. Without it, the model uses its own.
    pub fn effort(mut self, e: &str) -> Self {
        self.effort = e.into();
        self
    }
    /// Another server, such as `http://localhost:11434/v1`.
    pub fn url(mut self, u: &str) -> Self {
        self.url = u.trim_end_matches('/').into();
        self
    }

    fn body(&self, req: &Request, live: bool) -> Value {
        let mut messages: Vec<Value> = vec![];
        if !req.system.is_empty() {
            messages.push(json!({ "role": "system", "content": req.system }));
        }
        messages.extend(req.messages.iter().flat_map(chat));
        let mut o = json!({ "model": self.model, "messages": messages, "max_completion_tokens": req.max_tokens });
        if !self.effort.is_empty() {
            o["reasoning"] = json!({ "effort": self.effort });
        }
        if !req.tools.is_empty() {
            let tool = |t: &crate::tools::Tool| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.input_schema } });
            o["tools"] = req.tools.iter().map(tool).collect();
        }
        if let Some(s) = &req.shape {
            o["response_format"] = json!({ "type": "json_schema", "json_schema": { "name": s.name, "schema": s.schema } });
        }
        if live {
            o["stream"] = true.into();
            o["stream_options"] = json!({ "include_usage": true });
        }
        o
    }
}

fn chat(m: &Message) -> Vec<Value> {
    if let Some(r) = m.raw.as_ref().filter(|r| r.by == "chat") {
        return vec![r.json.clone()];
    }
    let mut out: Vec<Value> = m.results.iter().map(|r| json!({ "role": "tool", "tool_call_id": r.id, "content": marked(r) })).collect();
    if m.text.is_empty() && m.images.is_empty() && m.calls.is_empty() {
        return out;
    }
    let mut o = json!({ "role": if m.role == Role::User { "user" } else { "assistant" }, "content": m.text });
    if !m.images.is_empty() {
        let mut parts = vec![];
        if !m.text.is_empty() {
            parts.push(json!({ "type": "text", "text": m.text }));
        }
        parts.extend(m.images.iter().map(|i| json!({ "type": "image_url", "image_url": { "url": i.url() } })));
        o["content"] = parts.into();
    }
    if !m.calls.is_empty() {
        let call = |c: &Call| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.args.to_string() } });
        o["tool_calls"] = m.calls.iter().map(call).collect();
    }
    out.push(o);
    out
}

impl Provider for OpenRouter {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let key = format!("Bearer {}", self.key);
        let headers = [("authorization", key.as_str())];
        let r = wire::post(&format!("{}/chat/completions", self.url), if self.key.is_empty() { &[] } else { &headers }, &self.body(req, ear.is_live())).await?;
        if ear.is_live() { gather(r.events(), ear).await } else { read(r.json().await?) }
    }
}

/// Builds the message that arrives whole when nobody listens. The reasoning goes back piece by piece, in the order in which it came.
async fn gather(mut events: wire::Events, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
    let (mut model, mut finish, mut said, mut usage) = (String::new(), String::new(), String::new(), Value::Null);
    let mut thoughts: Vec<Value> = vec![];
    let mut calls: Vec<[String; 3]> = vec![];
    // The cost arrives after the reason to stop, so the end is the end of the stream.
    while let Some(mut e) = events.next().await? {
        if e.pointer("/error/message").is_some() {
            return Err(wire::broken(text(&e, "/error/code"), text(&e, "/error/message")));
        }
        if !text(&e, "/model").is_empty() {
            model = text(&e, "/model").into();
        }
        for c in list(&e, "/choices") {
            if !text(c, "/finish_reason").is_empty() {
                finish = text(c, "/finish_reason").into();
            }
            thoughts.extend_from_slice(list(c, "/delta/reasoning_details"));
            for t in list(c, "/delta/tool_calls") {
                // The number says which call this piece belongs to. One out of order is not ours to guess.
                let i = number(t, "/index") as usize;
                if i == calls.len() {
                    calls.push(Default::default());
                }
                let Some([id, name, args]) = calls.get_mut(i) else { continue };
                if !text(t, "/id").is_empty() {
                    *id = text(t, "/id").into();
                }
                if !text(t, "/function/name").is_empty() {
                    *name = text(t, "/function/name").into();
                }
                *args += text(t, "/function/arguments");
            }
            let piece = text(c, "/delta/content");
            said += piece;
            ear.hear(piece).await?;
        }
        if e["usage"].is_object() {
            usage = e["usage"].take();
        }
    }
    if finish.is_empty() {
        return Err(wire::cut());
    }
    let mut m = json!({ "role": "assistant", "content": said });
    if !calls.is_empty() {
        m["tool_calls"] =
            calls.iter().map(|[id, name, args]| json!({ "id": id, "type": "function", "function": { "name": name, "arguments": args } })).collect();
    }
    if !thoughts.is_empty() {
        m["reasoning_details"] = thoughts.into();
    }
    read(json!({ "model": model, "choices": [{ "finish_reason": finish, "message": m }], "usage": usage }))
}

fn read(mut v: Value) -> Result<Answer, Fault> {
    let Some(c) = v.pointer_mut("/choices/0").map(Value::take) else {
        return Err(Fault::new(Reason::Down, format!("El proveedor no eligió respuesta: {}", text(&v, "/error/message"))));
    };
    let stop = match text(&c, "/finish_reason") {
        "tool_calls" => Stop::Tools,
        "length" => Stop::MaxTokens,
        "content_filter" => Stop::Refused,
        "error" => return Err(Fault::new(Reason::Down, format!("El proveedor falló: {}", text(&c, "/error/message")))),
        _ => Stop::End,
    };
    let m = &c["message"];
    let mut out = Message { text: text(m, "/content").into(), raw: Some(Raw { by: "chat".into(), json: m.clone() }), ..Message::empty(Role::Assistant) };
    if stop == Stop::Tools {
        for t in list(m, "/tool_calls") {
            out.calls.push(Call { id: text(t, "/id").into(), name: text(t, "/function/name").into(), args: wire::args(text(t, "/function/arguments"))? });
        }
    }
    let usage = Usage {
        input: number(&v, "/usage/prompt_tokens"),
        output: number(&v, "/usage/completion_tokens"),
        cached: number(&v, "/usage/prompt_tokens_details/cached_tokens"),
        // It comes in dollars, with decimals...
        cost: v.pointer("/usage/cost").and_then(Value::as_f64).filter(|c| *c >= 0.0).map(|c| (c * 1e9).round() as u64),
    };
    Ok(Answer { message: out, stop, usage, model: text(&v, "/model").into() })
}
