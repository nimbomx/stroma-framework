//! The connector for Gemini, over the Interactions API.

use serde_json::{Value, json};

use super::wire::{self, list, number, text};
use super::{Answer, Call, Ear, Fault, Message, Provider, Raw, Reason, Request, Role, Stop, Usage};

/// Gemini.
#[derive(Clone)]
pub struct Gemini {
    key: String,
    model: String,
    effort: String,
    url: String,
}

impl Gemini {
    /// Read the key from the environment.
    pub fn new(key: impl Into<String>, model: &str) -> Self {
        Self { key: key.into(), model: model.into(), effort: String::new(), url: "https://generativelanguage.googleapis.com".into() }
    }
    /// `minimal`, `low`, `medium` or `high`. Without it, the model uses its own.
    pub fn effort(mut self, e: &str) -> Self {
        self.effort = e.into();
        self
    }
    /// Another address, such as a proxy of yours.
    pub fn url(mut self, u: &str) -> Self {
        self.url = u.trim_end_matches('/').into();
        self
    }

    fn body(&self, req: &Request, live: bool) -> Value {
        let mut o = json!({ "model": self.model, "input": req.messages.iter().flat_map(steps).collect::<Vec<_>>(), "store": false });
        if !req.system.is_empty() {
            o["system_instruction"] = req.system.as_str().into();
        }
        o["generation_config"] = json!({ "max_output_tokens": req.max_tokens });
        if !self.effort.is_empty() {
            o["generation_config"]["thinking_level"] = self.effort.as_str().into();
        }
        if !req.tools.is_empty() {
            let tool = |t: &crate::tools::Tool| json!({ "type": "function", "name": t.name, "description": t.description, "parameters": t.input_schema });
            o["tools"] = req.tools.iter().map(tool).collect();
        }
        if let Some(s) = &req.shape {
            o["response_format"] = json!({ "type": "text", "mime_type": "application/json", "schema": s.schema });
        }
        if live {
            o["stream"] = true.into();
        }
        o
    }
}

fn steps(m: &Message) -> Vec<Value> {
    if let Some(r) = m.raw.as_ref().filter(|r| r.by == "gemini") {
        return list(&r.json, "").to_vec();
    }
    let mut out = vec![];
    let mut parts: Vec<Value> = m.images.iter().map(|i| json!({ "type": "image", "mime_type": i.mime, "data": i.data })).collect();
    if !m.text.is_empty() {
        parts.push(json!({ "type": "text", "text": m.text }));
    }
    if !parts.is_empty() {
        out.push(json!({ "type": if m.role == Role::User { "user_input" } else { "model_output" }, "content": parts }));
    }
    out.extend(m.calls.iter().map(|c| json!({ "type": "function_call", "id": c.id, "name": c.name, "arguments": c.args })));
    out.extend(m.results.iter().map(|r| {
        let mut o = json!({ "type": "function_result", "name": r.name, "call_id": r.id, "result": [{ "type": "text", "text": r.text }] });
        if r.is_error {
            o["is_error"] = true.into();
        }
        o
    }));
    out
}

/// One step of an answer that is still arriving.
#[derive(Default)]
struct Growing {
    step: Value,
    text: String,
    signature: String,
    args: String,
}

impl Provider for Gemini {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let headers = [("x-goog-api-key", self.key.as_str()), ("api-revision", "2026-05-20")];
        let r = wire::post(&format!("{}/v1beta/interactions", self.url), &headers, &self.body(req, ear.is_live())).await?;
        if ear.is_live() { gather(r.events(), ear).await } else { read(&r.json().await?) }
    }
}

/// The last event comes without the steps, so they are put together here.
async fn gather(mut events: wire::Events, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
    let mut steps: Vec<Growing> = vec![];
    while let Some(mut e) = events.next().await? {
        match text(&e, "/event_type") {
            "step.start" => steps.push(Growing { step: e["step"].take(), ..Default::default() }),
            "step.delta" => {
                let (Some(g), d) = (steps.last_mut(), &e["delta"]) else { continue };
                match text(d, "/type") {
                    "text" => {
                        g.text += text(d, "/text");
                        ear.hear(text(d, "/text")).await?;
                    }
                    "thought_signature" => g.signature += text(d, "/signature"),
                    "arguments_delta" => g.args += text(d, "/arguments"),
                    _ => {}
                }
            }
            "interaction.completed" => {
                let mut whole = e["interaction"].take();
                let mut half = false;
                for g in &mut steps {
                    if !g.text.is_empty() {
                        g.step["content"] = json!([{ "type": "text", "text": g.text }]);
                    }
                    if !g.signature.is_empty() {
                        g.step["signature"] = g.signature.as_str().into();
                    }
                    if !g.args.is_empty() {
                        match serde_json::from_str(&g.args) {
                            Ok(v) => g.step["arguments"] = v,
                            Err(_) => half = true,
                        }
                    }
                }
                whole["steps"] = steps.into_iter().map(|g| g.step).collect();
                let a = read(&whole)?;
                return if half && a.stop == Stop::Tools { Err(wire::half()) } else { Ok(a) };
            }
            "error" => return Err(wire::broken(text(&e, "/error/code"), text(&e, "/error/message"))),
            _ => {}
        }
    }
    Err(wire::cut())
}

fn read(v: &Value) -> Result<Answer, Fault> {
    let stop = match text(v, "/status") {
        "requires_action" => Stop::Tools,
        "completed" => Stop::End,
        "incomplete" => Stop::MaxTokens,
        s => return Err(Fault::new(Reason::Down, format!("Gemini terminó en `{s}`"))),
    };
    // The answer can repeat what we sent, and only what comes after it is new.
    let all = list(v, "/steps");
    let fresh = &all[all.iter().rposition(|s| ["user_input", "function_result"].contains(&text(s, "/type"))).map_or(0, |i| i + 1)..];
    let mut out = Message::empty(Role::Assistant);
    for s in fresh {
        match text(s, "/type") {
            "model_output" => list(s, "/content").iter().for_each(|c| out.text += text(c, "/text")),
            "function_call" if stop == Stop::Tools => {
                out.calls.push(Call { id: text(s, "/id").into(), name: text(s, "/name").into(), args: s["arguments"].clone() });
            }
            _ => {}
        }
    }
    out.raw = Some(Raw { by: "gemini".into(), json: fresh.to_vec().into() });
    let usage = Usage {
        input: number(v, "/usage/total_input_tokens"),
        output: number(v, "/usage/total_output_tokens") + number(v, "/usage/total_thought_tokens"),
        cached: number(v, "/usage/total_cached_tokens"),
        ..Usage::default()
    };
    Ok(Answer { message: out, stop, usage, model: text(v, "/model").into() })
}
