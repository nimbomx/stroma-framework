//! The documentation of an API, written from its own routes: OpenAPI for tools, Markdown for agents.

use axum::http::Method;
use schemars::{JsonSchema, Schema, SchemaGenerator, generate::SchemaSettings};
use serde_json::{Map, Value, json};

pub(crate) type Describe = fn(&mut SchemaGenerator) -> Schema;

#[derive(Debug, Clone)]
struct Param {
    name: String,
    place: &'static str,
    required: bool,
    schema: Describe,
    kind: String,
    doc: String,
}

#[derive(Debug, Clone)]
enum Content {
    None,
    Text,
    Json(Describe, String),
}

/// One route and everything that it receives and answers. `#[api]` writes it.
#[derive(Debug, Clone)]
pub struct Endpoint {
    /// Its verb.
    pub method: Method,
    /// Its path, with `{names}`.
    pub path: String,
    /// The name of the method.
    pub operation: String,
    /// The comment of the method.
    pub summary: String,
    fallible: bool,
    params: Vec<Param>,
    all: Vec<Describe>,
    body: Option<(&'static str, Describe, String)>,
    status: u16,
    answer: Content,
    private: bool,
}

fn kind_of<T: JsonSchema>() -> String {
    T::schema_name().into_owned()
}

impl Endpoint {
    #[doc(hidden)]
    pub fn new(method: Method, path: &str, operation: &str, summary: &str, fallible: bool) -> Self {
        Self {
            method,
            path: path.into(),
            operation: operation.into(),
            summary: summary.into(),
            fallible,
            params: vec![],
            all: vec![],
            body: None,
            status: 200,
            answer: Content::None,
            private: false,
        }
    }
    fn param<T: JsonSchema>(mut self, name: &str, place: &'static str, required: bool, doc: &str) -> Self {
        self.params.push(Param { name: name.into(), place, required, schema: |g| g.subschema_for::<T>(), kind: kind_of::<T>(), doc: doc.into() });
        self
    }
    #[doc(hidden)]
    pub fn path_param<T: JsonSchema>(self, name: &str, doc: &str) -> Self {
        self.param::<T>(name, "path", true, doc)
    }
    #[doc(hidden)]
    pub fn query_param<T: JsonSchema>(self, name: &str, required: bool, doc: &str) -> Self {
        self.param::<T>(name, "query", required, doc)
    }
    #[doc(hidden)]
    pub fn query_all<T: JsonSchema>(mut self) -> Self {
        self.all.push(|g| g.root_schema_for::<T>());
        self
    }
    #[doc(hidden)]
    pub fn body<T: JsonSchema>(mut self, mime: &'static str) -> Self {
        self.body = Some((mime, |g| g.subschema_for::<T>(), kind_of::<T>()));
        self
    }
    #[doc(hidden)]
    pub fn empty(mut self, status: u16) -> Self {
        self.status = status;
        self
    }
    #[doc(hidden)]
    pub fn text(mut self, status: u16) -> Self {
        self.answer = Content::Text;
        self.empty(status)
    }
    #[doc(hidden)]
    pub fn json<T: JsonSchema>(mut self, status: u16) -> Self {
        self.answer = Content::Json(|g| g.subschema_for::<T>(), kind_of::<T>());
        self.empty(status)
    }
    pub(crate) fn under(mut self, prefix: &str) -> Self {
        self.path = join(prefix, &self.path);
        self
    }
    pub(crate) fn guarded(mut self) -> Self {
        self.private = true;
        self
    }

    fn operation(&self, g: &mut SchemaGenerator) -> Value {
        let mut op = json!({ "operationId": self.operation });
        if !self.summary.is_empty() {
            op["summary"] = self.summary.as_str().into();
        }
        let mut params: Vec<Value> = self
            .params
            .iter()
            .map(|p| {
                let mut v = json!({ "name": p.name, "in": p.place, "required": p.required, "schema": (p.schema)(g) });
                if !p.doc.is_empty() {
                    v["description"] = p.doc.as_str().into();
                }
                v
            })
            .collect();
        for all in &self.all {
            let s = all(g).to_value();
            let needed: Vec<&Value> = s["required"].as_array().map(|r| r.iter().collect()).unwrap_or_default();
            for (name, schema) in s["properties"].as_object().into_iter().flatten() {
                params.push(json!({ "name": name, "in": "query", "required": needed.iter().any(|n| *n == name), "schema": schema }));
            }
        }
        if !params.is_empty() {
            op["parameters"] = params.into();
        }
        if let Some((mime, schema, _)) = &self.body {
            op["requestBody"] = json!({ "required": true, "content": { *mime: { "schema": schema(g) } } });
        }
        let mut good = json!({ "description": axum::http::StatusCode::from_u16(self.status).ok().and_then(|s| s.canonical_reason()).unwrap_or("OK") });
        match &self.answer {
            Content::None => {}
            Content::Text => good["content"] = json!({ "text/plain": { "schema": { "type": "string" } } }),
            Content::Json(s, _) => good["content"] = json!({ "application/json": { "schema": s(g) } }),
        }
        let mut answers = Map::from_iter([(self.status.to_string(), good)]);
        if self.fallible || self.private {
            answers.insert(
                "default".into(),
                json!({ "description": "Un fallo, con su motivo en `detail`", "content": { "application/problem+json": { "schema": { "type": "object" } } } }),
            );
        }
        op["responses"] = answers.into();
        if self.private {
            op["security"] = json!([{ "token": [] }]);
        }
        op
    }
}

pub(crate) fn join(prefix: &str, path: &str) -> String {
    let p = prefix.trim_end_matches('/');
    if path == "/" && !p.is_empty() { p.into() } else { format!("{p}{path}") }
}

/// An OpenAPI 3.1 document.
pub(crate) fn document(endpoints: &[Endpoint], shared: &[Describe], title: &str, version: &str, summary: &str) -> Value {
    let mut g = SchemaSettings::draft2020_12().with(|s| s.definitions_path = "/components/schemas".into()).into_generator();
    let mut paths = Map::new();
    for e in endpoints {
        let at = paths.entry(e.path.clone()).or_insert_with(|| json!({}));
        at[e.method.as_str().to_lowercase()] = e.operation(&mut g);
    }
    let mut doc = json!({ "openapi": "3.1.0", "info": { "title": title, "version": version }, "paths": paths });
    if !summary.is_empty() {
        doc["info"]["description"] = summary.into();
    }
    for s in shared {
        s(&mut g);
    }
    let schemas = g.take_definitions(true);
    doc["components"] = json!({ "schemas": schemas });
    if endpoints.iter().any(|e| e.private) {
        doc["components"]["securitySchemes"] = json!({ "token": { "type": "http", "scheme": "bearer" } });
    }
    doc
}

/// The same API as Markdown, short enough to hand to an agent.
pub fn markdown(endpoints: &[Endpoint], title: &str, summary: &str) -> String {
    let mut out = format!("# {title}\n");
    if !summary.is_empty() {
        out += &format!("\n{summary}\n");
    }
    for e in endpoints {
        out += &format!("\n## `{} {}`\n\n", e.method, e.path);
        if !e.summary.is_empty() {
            out += &format!("{}\n\n", e.summary);
        }
        for p in &e.params {
            let place = if p.place == "path" { "ruta" } else { "consulta" };
            out += &format!("- `{}` ({place}): `{}`{}\n", p.name, p.kind, if p.required { "" } else { ", opcional" });
        }
        if let Some((_, _, kind)) = &e.body {
            out += &format!("- Cuerpo: `{kind}`\n");
        }
        out += &format!("- Responde {}", e.status);
        match &e.answer {
            Content::None => {}
            Content::Text => out += ": texto",
            Content::Json(_, k) => out += &format!(": `{k}`"),
        }
        out += "\n";
    }
    let mut g = SchemaSettings::draft2020_12().into_generator();
    for e in endpoints {
        let answer = if let Content::Json(s, _) = &e.answer { Some(s) } else { None };
        for s in e.body.iter().map(|b| &b.1).chain(answer).chain(e.params.iter().map(|p| &p.schema)) {
            s(&mut g);
        }
    }
    let all = g.take_definitions(true);
    if !all.is_empty() {
        out += "\n## Datos\n";
    }
    for (name, s) in &all {
        out += &format!("\n### `{name}`\n\n");
        if let Some(d) = s["description"].as_str() {
            out += &format!("{d}\n\n");
        }
        let Some(fields) = s["properties"].as_object() else {
            out += &format!("{}\n", shape(s));
            continue;
        };
        let needed = |n: &str| s["required"].as_array().is_some_and(|r| r.iter().any(|x| x == n));
        for (n, f) in fields {
            let about = f["description"].as_str().map(|d| format!(". {}", d.split_whitespace().collect::<Vec<_>>().join(" "))).unwrap_or_default();
            out += &format!("- `{n}`: {}{}{about}\n", shape(f), if needed(n) { "" } else { ", opcional" });
        }
    }
    out
}

/// What a value is, in a few words.
fn shape(s: &Value) -> String {
    let named = |r: &str| format!("`{}`", r.rsplit('/').next().unwrap_or(r));
    if let Some(r) = s["$ref"].as_str() {
        return named(r);
    }
    if let Some(all) = s["enum"].as_array() {
        return all.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(" o ");
    }
    if let Some(v) = s.get("const") {
        return format!("`{v}`");
    }
    if let Some(any) = s["anyOf"].as_array().or(s["oneOf"].as_array()) {
        return any.iter().map(shape).collect::<Vec<_>>().join(" o ");
    }
    let one = |t: &str| match t {
        "string" => s["format"].as_str().map_or("texto".into(), |f| format!("texto `{f}`")),
        "integer" => "entero".into(),
        "number" => "número".into(),
        "boolean" => "`true` o `false`".into(),
        "null" => "`null`".into(),
        "array" => format!("lista de {}", shape(&s["items"])),
        _ => "objeto".to_string(),
    };
    match &s["type"] {
        Value::String(t) => one(t),
        Value::Array(all) => all.iter().filter_map(Value::as_str).map(one).collect::<Vec<_>>().join(" o "),
        _ => "cualquier valor".into(),
    }
}

/// One route per line, for a terminal.
pub fn lines(endpoints: &[Endpoint]) -> String {
    endpoints.iter().map(|e| format!("{:<7} {}  {}{}\n", e.method.as_str(), e.path, e.operation, if e.private { "  (con guard)" } else { "" })).collect()
}
