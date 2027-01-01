//! Asking a model, whatever the company behind it, and agents that use your tools.
//!
//! A program chooses the company in one line and passes the [`Model`] to whoever needs it:
//!
//! ```no_run
//! # async fn e() -> Result<(), stroma::ai::Fault> {
//! use stroma::ai::{Anthropic, Model};
//! let model = Model::new(Anthropic::new(std::env::var("ANTHROPIC_API_KEY").unwrap_or_default(), "claude-opus-5-6"));
//! println!("{}", model.say("¿Qué es un estroma?").await?);
//! # Ok(()) }
//! ```

mod agent;
mod anthropic;
mod embed;
mod gemini;
mod guard;
pub mod library;
mod openai;
mod openrouter;
mod team;
pub mod wire;

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::BoxFuture;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use agent::{Agent, Decision, Done, End, Event, Run, grouped};
pub use anthropic::Anthropic;
pub use embed::{Embedder, Vector};
pub use gemini::Gemini;
pub use guard::{AskFirst, Guardrail, NoLoops, Opinion, Rule, Verdict, judge};
pub use library::Library;
pub use openai::OpenAi;
pub use openrouter::OpenRouter;
pub use team::{Pass, Team, TeamRun, together};

use crate::tools::Tool;

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// The person, or the program.
    User,
    /// The model.
    Assistant,
}

/// A tool that the model wants to use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// It ties the call with its answer.
    pub id: String,
    /// The tool.
    pub name: String,
    /// A JSON object.
    pub args: Value,
}

/// What a tool answered to the call with the same `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// The `id` of the call.
    pub id: String,
    /// The tool.
    pub name: String,
    /// What the model reads.
    pub text: String,
    /// It could not be done.
    #[serde(default)]
    pub is_error: bool,
}

/// The answer as the provider sent it. It goes back to the same provider unchanged, because it carries reasoning that only they can read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Raw {
    /// The provider that wrote it.
    pub by: String,
    /// What it wrote.
    pub json: Value,
}

/// A picture for the model, in base64 so that it travels with the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    /// Such as `image/png`.
    pub mime: String,
    /// The bytes, in base64.
    pub data: String,
}

impl Image {
    /// Reads the kind of picture from its first bytes. It takes JPEG, PNG and WebP, which all the companies read.
    pub fn of(bytes: &[u8]) -> Result<Self, Fault> {
        let mime = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            "image/jpeg"
        } else if bytes.starts_with(b"\x89PNG\r\n") {
            "image/png"
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            return Err(Fault::new(Reason::Request, "La imagen no es JPEG, PNG ni WebP"));
        };
        Ok(Self { mime: mime.into(), data: STANDARD.encode(bytes) })
    }
    fn url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.data)
    }
}

/// One turn of a conversation. It can be saved as JSON and continued another day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// Who wrote it.
    pub role: Role,
    /// What it says.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The pictures of the person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    /// The tools that the model wants to use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<Call>,
    /// The answers of the tools.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<Outcome>,
    /// The same message, as the provider wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<Raw>,
}

impl Message {
    fn empty(role: Role) -> Self {
        Self { role, text: String::new(), images: vec![], calls: vec![], results: vec![], raw: None }
    }
    /// What a person, or the program, says.
    pub fn user(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::empty(Role::User) }
    }
    /// What the model said, to continue a conversation that you kept as text.
    pub fn assistant(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::empty(Role::Assistant) }
    }
    /// Adds a picture.
    pub fn image(mut self, i: Image) -> Self {
        self.images.push(i);
        self
    }
    /// The answers of the tools.
    pub fn tools(results: Vec<Outcome>) -> Self {
        Self { results, ..Self::empty(Role::User) }
    }
}
impl From<&str> for Message {
    fn from(t: &str) -> Self {
        Self::user(t)
    }
}
impl From<String> for Message {
    fn from(t: String) -> Self {
        Self::user(t)
    }
}

/// The form that an answer must have.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// A short name for the provider.
    pub name: String,
    /// A JSON Schema.
    pub schema: Value,
}

/// What is asked of a model.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The rules of the model.
    pub system: String,
    /// The conversation.
    pub messages: Vec<Message>,
    /// What it can use.
    pub tools: Vec<Tool>,
    /// The form of the answer, if it must be data.
    pub shape: Option<Shape>,
    /// The limit of one answer, reasoning included. 16,000 at first.
    pub max_tokens: u32,
}

impl Request {
    /// A question without tools.
    pub fn new(messages: Vec<Message>) -> Self {
        Self { system: String::new(), messages, tools: vec![], shape: None, max_tokens: 16_000 }
    }
}

/// Why the model stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stop {
    /// It answered.
    End,
    /// It wants to use tools.
    Tools,
    /// The answer did not fit.
    MaxTokens,
    /// It did not want to answer.
    Refused,
    /// It needs another turn to go on.
    Paused,
}

/// What an answer cost, in tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    /// What it read, with the `cached` ones.
    pub input: u64,
    /// What it wrote.
    pub output: u64,
    /// What it read from the cache, which costs less.
    pub cached: u64,
    /// What the company says that it charged, in billionths of a dollar. Only OpenRouter says it. In a sum it is `None` if any part did not say it.
    #[serde(default)]
    pub cost: Option<u64>,
}

impl Usage {
    /// The `cost` in dollars, to show it. Add up the whole numbers, not these.
    pub fn dollars(self) -> Option<f64> {
        self.cost.map(|c| c as f64 / 1e9)
    }
    fn both(self, o: Self, f: fn(u64, u64) -> u64) -> Option<u64> {
        match (self.cost, o.cost) {
            (Some(a), Some(b)) => Some(f(a, b)),
            // Nothing was used on that side, so there is nothing to miss...
            (a, _) if o == Self::default() => a,
            (_, b) if self == Self::default() => b,
            _ => None,
        }
    }
    /// Everything that was read and written.
    pub fn total(self) -> u64 {
        self.input + self.output
    }
    fn minus(self, o: Self) -> Self {
        Self {
            input: self.input.saturating_sub(o.input),
            output: self.output.saturating_sub(o.output),
            cached: self.cached.saturating_sub(o.cached),
            cost: self.both(o, u64::saturating_sub),
        }
    }
}
impl std::ops::Add for Usage {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self { input: self.input + o.input, output: self.output + o.output, cached: self.cached + o.cached, cost: self.both(o, u64::saturating_add) }
    }
}
impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, o: Self) {
        *self = *self + o;
    }
}

/// What a model answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// What it said, and the tools that it wants.
    pub message: Message,
    /// Why it stopped.
    pub stop: Stop,
    /// What it cost.
    pub usage: Usage,
    /// The model that answered, which can be another one after a fallback.
    pub model: String,
}

impl Answer {
    /// An answer with only text. For [`Model::script`].
    pub fn say(text: impl Into<String>) -> Self {
        Self { message: Message { text: text.into(), ..Message::empty(Role::Assistant) }, stop: Stop::End, usage: Usage::default(), model: String::new() }
    }
    /// An answer that uses a tool. For [`Model::script`].
    pub fn call(name: &str, args: Value) -> Self {
        let mut a = Self::say("");
        a.message.calls = vec![Call { id: format!("call_{name}"), name: name.into(), args }];
        a.stop = Stop::Tools;
        a
    }
    /// The same answer with a cost.
    pub fn costing(mut self, input: u64, output: u64) -> Self {
        self.usage = Usage { input, output, ..Usage::default() };
        self
    }
    /// The text of an answer that is whole.
    fn whole(&self) -> Result<&str, Fault> {
        match self.stop {
            Stop::Refused => Err(Fault::new(Reason::Reply, "El modelo no quiso responder")),
            Stop::MaxTokens => Err(Fault::new(Reason::Reply, "La respuesta no cabe en `max_tokens`")),
            _ => Ok(&self.message.text),
        }
    }
}

/// The kinds of failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// The key is missing, wrong, or has no permission.
    Key,
    /// Too many requests.
    Busy,
    /// The provider did not answer, or failed.
    Down,
    /// The provider did not accept the request.
    Request,
    /// The answer is not what was expected.
    Reply,
    /// Whoever was listening asked to stop.
    Stopped,
    /// A tool of yours broke, for example because the database did not answer. The model did nothing wrong.
    Tool,
}

/// Why there is no answer. The key never appears here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{detail}")]
pub struct Fault {
    /// The kind.
    pub reason: Reason,
    /// For the log.
    pub detail: String,
}

impl Fault {
    /// A failure of your own provider.
    pub fn new(reason: Reason, detail: impl Into<String>) -> Self {
        Self { reason, detail: detail.into() }
    }
    /// If it makes sense to ask again, or to ask another provider.
    pub fn is_temporary(&self) -> bool {
        matches!(self.reason, Reason::Busy | Reason::Down | Reason::Tool)
    }
}

/// So that a route can use `?`: the person reads a sentence, and the reason goes to the log.
impl From<Fault> for crate::Problem {
    fn from(f: Fault) -> Self {
        let status = if f.is_temporary() { 503 } else { 502 };
        tracing::error!(reason = %f, "un modelo no respondió");
        Self::new(status, "El modelo no pudo responder.")
    }
}

type Hear<'a> = Box<dyn FnMut(String) -> BoxFuture<'a, bool> + Send + 'a>;

/// Whoever listens to an answer while it is written, or nobody.
pub struct Ear<'a> {
    to: Option<Hear<'a>>,
    heard: bool,
}

impl<'a> Ear<'a> {
    /// Nobody listens, so the answer can come whole.
    pub fn deaf() -> Self {
        Self { to: None, heard: false }
    }
    /// Gives each piece to `f`. If it answers `false`, the model stops there.
    pub fn new<F, Fut>(mut f: F) -> Self
    where
        F: FnMut(String) -> Fut + Send + 'a,
        Fut: Future<Output = bool> + Send + 'a,
    {
        Self { to: Some(Box::new(move |t| Box::pin(f(t)))), heard: false }
    }
    /// If the provider should answer piece by piece.
    pub fn is_live(&self) -> bool {
        self.to.is_some()
    }
    /// Gives the next piece. The failure says that nobody wants more.
    pub async fn hear(&mut self, piece: &str) -> Result<(), Fault> {
        let Some(f) = self.to.as_mut().filter(|_| !piece.is_empty()) else { return Ok(()) };
        self.heard = true;
        if f(piece.into()).await { Ok(()) } else { Err(Fault::new(Reason::Stopped, "Quien escuchaba pidió parar")) }
    }
}

/// A company, or a server of your own. The ready ones are [`Anthropic`], [`OpenAi`], [`Gemini`] and [`OpenRouter`].
pub trait Provider: Send + Sync + 'static {
    /// Answers, and gives each piece of text to `ear` if somebody listens. An answer that was cut is a failure.
    fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> impl Future<Output = Result<Answer, Fault>> + Send;
}

trait Any: Send + Sync {
    fn answer<'a>(&'a self, req: &'a Request, ear: &'a mut Ear<'_>) -> BoxFuture<'a, Result<Answer, Fault>>;
}
impl<P: Provider> Any for P {
    fn answer<'a>(&'a self, req: &'a Request, ear: &'a mut Ear<'_>) -> BoxFuture<'a, Result<Answer, Fault>> {
        Box::pin(Provider::answer(self, req, ear))
    }
}

/// A model. Your services receive one, and `main` chooses which. Cloning it is cheap.
#[derive(Clone)]
pub struct Model(Arc<dyn Any>);

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Model")
    }
}

impl Model {
    /// The model of a provider.
    pub fn new(p: impl Provider) -> Self {
        Self(Arc::new(p))
    }

    /// Answers what you wrote, in order. For tests: no network and no key.
    pub fn script(answers: impl IntoIterator<Item = Answer>) -> Self {
        Self::new(Script { answers: answers.into_iter().collect(), next: AtomicUsize::new(0) })
    }

    /// Another model that answers when this one is busy or down. Not when the request is wrong, nor when somebody already heard a part.
    pub fn or(self, other: Model) -> Self {
        Self::new(Either(self, other))
    }

    /// Asks again up to `times` times when the provider is busy or down, waiting 1, 2, 4... seconds.
    pub fn retry(self, times: u32) -> Self {
        Self::new(Again(self, times))
    }

    /// Asks and waits for the whole answer.
    pub async fn ask(&self, req: &Request) -> Result<Answer, Fault> {
        self.0.answer(req, &mut Ear::deaf()).await
    }

    /// Like `ask`, and gives each piece of text to `ear` as the model writes it. After a failure, the pieces already given are not an answer.
    pub async fn stream(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        self.0.answer(req, ear).await
    }

    /// One question and its text.
    pub async fn say(&self, prompt: impl Into<Message>) -> Result<String, Fault> {
        Ok(self.ask(&Request::new(vec![prompt.into()])).await?.whole()?.to_string())
    }

    /// Asks for a value of type `T`, following `rules`. The `///` comments of its fields reach the model.
    /// If what arrives does not fit, it tells the model why and asks once more.
    pub async fn extract<T: DeserializeOwned + JsonSchema>(&self, rules: &str, prompt: impl Into<Message>) -> Result<T, Fault> {
        let mut req = Request::new(vec![prompt.into()]);
        req.system = rules.into();
        req.shape = Some(Shape { name: "respuesta".into(), schema: wire::schema::<T>() });
        let mut last = String::new();
        for _ in 0..2 {
            let a = self.ask(&req).await?;
            match serde_json::from_str(a.whole()?) {
                Ok(v) => return Ok(v),
                Err(e) => last = e.to_string(),
            }
            req.messages.push(a.message);
            req.messages.push(Message::user(format!("Ese JSON no sirve: {last}. Responde otra vez, solo con el JSON.")));
        }
        Err(Fault::new(Reason::Reply, format!("El JSON no tiene la forma pedida: {last}")))
    }
}

struct Script {
    answers: Vec<Answer>,
    next: AtomicUsize,
}
impl Provider for Script {
    async fn answer(&self, _: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let a = self.answers.get(self.next.fetch_add(1, Ordering::AcqRel));
        let a = a.ok_or_else(|| Fault::new(Reason::Reply, format!("El guion solo tiene {} respuestas", self.answers.len())))?;
        for w in a.message.text.split_inclusive(' ') {
            ear.hear(w).await?;
        }
        Ok(a.clone())
    }
}

struct Either(Model, Model);
impl Provider for Either {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        match self.0.0.answer(req, ear).await {
            Err(f) if f.is_temporary() && !ear.heard => {
                tracing::warn!(reason = %f, "el modelo no contestó y entra el respaldo");
                self.1.0.answer(req, ear).await
            }
            r => r,
        }
    }
}

struct Again(Model, u32);
impl Provider for Again {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let mut n = 0;
        loop {
            match self.0.0.answer(req, ear).await {
                Err(f) if f.is_temporary() && !ear.heard && n < self.1 => tokio::time::sleep(Duration::from_secs(1 << n.min(6))).await,
                r => return r,
            }
            n += 1;
        }
    }
}
