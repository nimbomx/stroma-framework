//! The connector for OpenAI, over the Responses API.

use serde_json::{Value, json};

use super::wire::{self, list, number, text};
use super::{Answer, Call, Ear, Fault, Message, Provider, Raw, Reason, Request, Role, Stop, Usage};

/// The models of OpenAI, those of Codex included.
#[derive(Clone)]
pub struct OpenAi {
    key: String,
    model: String,
    effort: String,
    url: String,
}

impl OpenAi {
    /// Read the key from the environment.
    pub fn new(key: impl Into<String>, model: &str) -> Self {
        Self { key: key.into(), model: model.into(), effort: String::new(), url: "https://api.openai.com".into() }
    }
    /// `none`, `minimal`, `low`, `medium`, `high`, `xhigh` or `max`. Without it, the model uses its own.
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
        let mut o = json!({ "model": self.model });
        if !req.system.is_empty() {
            o["instructions"] = req.system.as_str().into();
        }
        o["input"] = req.messages.iter().flat_map(items).collect();
        o["max_output_tokens"] = req.max_tokens.into();
        // Nothing stays at OpenAI: the reasoning travels encrypted in each request.
        o["store"] = false.into();
        o["include"] = json!(["reasoning.encrypted_content"]);
        if !self.effort.is_empty() {
            o["reasoning"] = json!({ "effort": self.effort });
        }
        if !req.tools.is_empty() {
            let tool = |t: &crate::tools::Tool| json!({ "type": "function", "name": t.name, "description": t.description, "parameters": t.input_schema, "strict": false });
            o["tools"] = req.tools.iter().map(tool).collect();
        }
        if let Some(s) = &req.shape {
            o["text"] = json!({ "format": { "type": "json_schema", "name": s.name, "schema": s.schema } });
        }
        if live {
            o["stream"] = true.into();
        }
        o
    }
}

fn items(m: &Message) -> Vec<Value> {
    if let Some(r) = m.raw.as_ref().filter(|r| r.by == "openai") {
        return list(&r.json, "").to_vec();
    }
    let mut out = vec![];
    if !m.images.is_empty() {
        let mut c: Vec<Value> = m.images.iter().map(|i| json!({ "type": "input_image", "image_url": i.url() })).collect();
        if !m.text.is_empty() {
            c.push(json!({ "type": "input_text", "text": m.text }));
        }
        out.push(json!({ "role": "user", "content": c }));
    } else if !m.text.is_empty() {
        out.push(json!({ "role": if m.role == Role::User { "user" } else { "assistant" }, "content": m.text }));
    }
    out.extend(m.calls.iter().map(|c| json!({ "type": "function_call", "call_id": c.id, "name": c.name, "arguments": c.args.to_string() })));
    out.extend(m.results.iter().map(|r| json!({ "type": "function_call_output", "call_id": r.id, "output": marked(r) })));
    out
}

/// For the providers that have no place to say that a tool failed.
pub(super) fn marked(r: &super::Outcome) -> String {
    if r.is_error { format!("ERROR: {}", r.text) } else { r.text.clone() }
}

impl Provider for OpenAi {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let url = format!("{}/v1/responses", self.url);
        let r = wire::post(&url, &[("authorization", &format!("Bearer {}", self.key))], &self.body(req, ear.is_live())).await?;
        if ear.is_live() { gather(r.events(), ear).await } else { read(r.json().await?) }
    }
}

/// With a ChatGPT plan, OpenAI only takes tools inside a namespace, refuses a limit of tokens, and always answers piece by piece.
#[cfg(all(feature = "chatgpt", unix))]
impl OpenAi {
    pub(crate) async fn with_plan(&self, url: &str, token: &str, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let mut b = self.body(req, true);
        if let Some(o) = b.as_object_mut() {
            o.shift_remove("max_output_tokens");
            if let Some(t) = o.get_mut("tools") {
                *t = json!([{ "type": "namespace", "name": "app", "description": "Las herramientas de esta aplicación.", "tools": t.take() }]);
            }
            for i in o.get_mut("input").and_then(Value::as_array_mut).into_iter().flatten() {
                if i["type"] == "function_call" {
                    i["namespace"] = "app".into();
                }
            }
        }
        let r = wire::post(url, &[("authorization", &format!("Bearer {token}"))], &b).await?;
        gather(r.events(), ear).await
    }
}

async fn gather(mut events: wire::Events, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
    while let Some(mut e) = events.next().await? {
        match text(&e, "/type") {
            "response.output_text.delta" | "response.refusal.delta" => ear.hear(text(&e, "/delta")).await?,
            // The last event carries the whole answer...
            "response.completed" | "response.incomplete" => return read(e["response"].take()),
            "response.failed" => return Err(wire::broken(text(&e, "/response/error/code"), text(&e, "/response/error/message"))),
            "error" => return Err(wire::broken(text(&e, "/code"), text(&e, "/message"))),
            _ => {}
        }
    }
    Err(wire::cut())
}

fn read(mut v: Value) -> Result<Answer, Fault> {
    let mut out = Message::empty(Role::Assistant);
    let (mut refused, mut calls) = (false, vec![]);
    for i in list(&v, "/output") {
        match text(i, "/type") {
            "message" => {
                for c in list(i, "/content") {
                    refused |= text(c, "/type") == "refusal";
                    out.text += text(c, "/text");
                    out.text += text(c, "/refusal");
                }
            }
            "function_call" => calls.push((text(i, "/call_id"), text(i, "/name"), text(i, "/arguments"))),
            _ => {}
        }
    }
    let stop = match text(&v, "/status") {
        "completed" if refused => Stop::Refused,
        "completed" if !calls.is_empty() => Stop::Tools,
        "completed" => Stop::End,
        "incomplete" if text(&v, "/incomplete_details/reason") == "content_filter" => Stop::Refused,
        "incomplete" => Stop::MaxTokens,
        s => return Err(Fault::new(Reason::Down, format!("OpenAI terminó en `{s}`: {}", text(&v, "/error/message")))),
    };
    if stop == Stop::Tools {
        for (id, name, args) in calls {
            out.calls.push(Call { id: id.into(), name: name.into(), args: wire::args(args)? });
        }
    }
    let usage = Usage {
        input: number(&v, "/usage/input_tokens"),
        output: number(&v, "/usage/output_tokens"),
        cached: number(&v, "/usage/input_tokens_details/cached_tokens"),
        ..Usage::default()
    };
    out.raw = Some(Raw { by: "openai".into(), json: v["output"].take() });
    Ok(Answer { message: out, stop, usage, model: text(&v, "/model").into() })
}
