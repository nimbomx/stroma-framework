//! The operations of a service as tools for a model: one description for MCP and for agents.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::http::Extensions;
use schemars::{JsonSchema, Schema, generate::SchemaSettings};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::Problem;

/// One tool, as a model sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// Its name, which must not repeat.
    pub name: String,
    /// When to use it and what it does.
    pub description: String,
    /// A JSON Schema of the arguments. Always an object.
    pub input_schema: Map<String, Value>,
    /// It changes nothing, so a client may call it without asking.
    pub read_only: bool,
    /// It removes or publishes something, so a client should ask the person first.
    pub destructive: bool,
    /// The permission that it needs, or an empty text.
    pub scope: String,
}

/// What a tool answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// What the model reads.
    pub text: String,
    /// The tool could not do it. The model can try something else.
    pub is_error: bool,
    /// The program broke, and trying something else would not help: the run of an agent ends with a `Fault` instead of going on.
    pub broken: bool,
}

impl Reply {
    /// A good answer.
    pub fn ok(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: false, broken: false }
    }
    /// An answer that says what went wrong.
    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: true, broken: false }
    }
    /// The program broke. A `Problem` from 500 up becomes one by itself.
    pub fn broken(text: impl Into<String>) -> Self {
        Self { broken: true, ..Self::error(text) }
    }
    /// A good answer, as JSON.
    pub fn json<T: Serialize>(value: &T) -> Self {
        serde_json::to_string(value).map_or_else(|e| Self::error(e.to_string()), Self::ok)
    }
}

impl From<Problem> for Reply {
    fn from(p: Problem) -> Self {
        Self { broken: p.status >= 500, ..Self::error(p.text()) }
    }
}

/// Who calls a tool, and what they may do.
#[derive(Debug, Clone, Default)]
pub struct Cx {
    /// The permissions of who calls.
    pub scopes: Vec<String>,
    who: Extensions,
}

impl Cx {
    /// Nobody in particular.
    pub fn new() -> Self {
        Self::default()
    }
    /// Lets the tools that ask for a `T` receive this one.
    pub fn with<T: Clone + Send + Sync + 'static>(mut self, who: T) -> Self {
        self.who.insert(who);
        self
    }
    /// Adds permissions.
    pub fn allow<S: Into<String>>(mut self, scopes: impl IntoIterator<Item = S>) -> Self {
        self.scopes.extend(scopes.into_iter().map(Into::into));
        self
    }
    /// Whether a tool with this scope may run.
    pub fn may(&self, scope: &str) -> bool {
        scope.is_empty() || self.scopes.iter().any(|s| s == scope)
    }
    /// Who calls, when it is a `T`.
    pub fn who<T: Clone + Send + Sync + 'static>(&self) -> Result<T, Reply> {
        self.who.get::<T>().cloned().ok_or_else(|| Reply::error("Esta herramienta necesita saber quién la usa."))
    }
}

type Run = Arc<dyn Fn(Value, Cx) -> Pin<Box<dyn Future<Output = Result<Reply, Reply>> + Send>> + Send + Sync>;

/// All the tools at hand. Agents and the MCP server use this and nothing else, so a tool written once works in both.
#[derive(Clone, Default)]
pub struct Toolbox {
    all: Vec<(Arc<Tool>, Run)>,
}

/// What has tools. `#[api(tools = "...")]` and `#[tools]` write it.
pub trait Tools {
    /// The tools of this service.
    fn tools(self) -> Toolbox;
}

impl Tools for Toolbox {
    fn tools(self) -> Toolbox {
        self
    }
}

impl std::fmt::Debug for Toolbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.all.iter().map(|t| &t.0.name)).finish()
    }
}

impl Toolbox {
    /// Without tools yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one tool written by hand. A name that is already there is a mistake of the program, so it stops.
    pub fn with<F, Fut>(mut self, tool: Tool, run: F) -> Self
    where
        F: Fn(Value, Cx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Reply, Reply>> + Send + 'static,
    {
        assert!(!self.all.iter().any(|(t, _)| t.name == tool.name), "hay dos herramientas que se llaman `{}`: usa un prefijo", tool.name);
        self.all.push((Arc::new(tool), Arc::new(move |a, cx| Box::pin(run(a, cx)))));
        self
    }

    /// Adds every tool of a service.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, more: impl Tools) -> Self {
        for (t, run) in more.tools().all {
            assert!(!self.all.iter().any(|(o, _)| o.name == t.name), "hay dos herramientas que se llaman `{}`: usa un prefijo", t.name);
            self.all.push((t, run));
        }
        self
    }

    /// Leaves only the tools that are named. Any other does not exist.
    pub fn only(mut self, names: &[&str]) -> Self {
        self.all.retain(|(t, _)| names.contains(&t.name.as_str()));
        self
    }

    /// Leaves only the tools that change nothing.
    pub fn read_only(mut self) -> Self {
        self.all.retain(|(t, _)| t.read_only);
        self
    }

    /// Every tool, in order.
    pub fn list(&self) -> impl Iterator<Item = &Tool> {
        self.all.iter().map(|(t, _)| &**t)
    }

    /// The tool with this name.
    pub fn get(&self, name: &str) -> Option<&Tool> {
        self.list().find(|t| t.name == name)
    }

    /// Calls a tool. The permission is checked here, whoever calls and whatever list they saw.
    pub async fn call(&self, name: &str, args: Value, cx: &Cx) -> Reply {
        let Some((t, run)) = self.all.iter().find(|(t, _)| t.name == name) else {
            return Reply::error(format!("No existe la herramienta `{name}`."));
        };
        if !cx.may(&t.scope) {
            return Reply::error(format!("Falta el permiso `{}`.", t.scope));
        }
        run(args, cx.clone()).await.unwrap_or_else(|e| e)
    }
}

/// One argument with its schema.
#[doc(hidden)]
pub struct Param {
    name: &'static str,
    schema: fn(&mut schemars::SchemaGenerator) -> Schema,
    required: bool,
    doc: &'static str,
}

#[doc(hidden)]
pub fn param<T: JsonSchema>(name: &'static str, required: bool, doc: &'static str) -> Param {
    Param { name, schema: |g| g.subschema_for::<T>(), required, doc }
}

/// The arguments in one object, with every type written inside: some models do not follow references.
#[doc(hidden)]
pub fn schema(params: Vec<Param>) -> Map<String, Value> {
    let mut g = SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true).into_generator();
    let mut props = Map::new();
    let mut required = vec![];
    for p in params {
        let mut s = (p.schema)(&mut g).to_value();
        if let (false, Some(o)) = (p.doc.is_empty(), s.as_object_mut()) {
            o.insert("description".into(), p.doc.into());
        }
        props.insert(p.name.into(), s);
        if p.required {
            required.push(p.name);
        }
    }
    let Value::Object(mut o) = json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false }) else { unreachable!() };
    // Only a type that holds itself still needs them...
    let defs = g.take_definitions(true);
    if !defs.is_empty() {
        o.insert("$defs".into(), defs.into());
    }
    o
}

/// The arguments that a model sent.
#[doc(hidden)]
pub struct Args(Map<String, Value>);

impl Args {
    /// Refuses the ones that the tool does not have, so that a model finds out when it invents one.
    pub fn read(v: Value, known: &[&str]) -> Result<Self, Reply> {
        let m = match v {
            Value::Object(m) => m,
            Value::Null => Map::new(),
            _ => return Err(bad("deben ser un objeto")),
        };
        if let Some(k) = m.keys().find(|k| !known.contains(&k.as_str())) {
            return Err(bad(&format!("`{k}` no es un argumento. Los que hay: {}", known.join(", "))));
        }
        Ok(Self(m))
    }

    pub fn take<T: DeserializeOwned>(&mut self, name: &str) -> Result<T, Reply> {
        let found = self.0.remove(name);
        let missing = found.is_none();
        serde_json::from_value(found.unwrap_or_default())
            .map_err(|e| if missing { bad(&format!("falta `{name}`")) } else { bad(&format!("`{name}` no tiene la forma del esquema: {e}")) })
    }
}

fn bad(why: &str) -> Reply {
    Reply::error(format!("Argumentos no válidos: {why}."))
}
