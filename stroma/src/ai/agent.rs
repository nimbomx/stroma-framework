//! The loop of an agent: ask the model, run the tools that it wants, and repeat until it answers.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::guard::AnyGuard;
use super::{Call, Ear, Fault, Guardrail, Message, Model, Outcome, Reason, Request, Role, Stop, Usage, Verdict};
use crate::tools::{Cx, Reply, Tool, Toolbox, Tools};

/// Something that just happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The model starts to write. What it wrote before was a step and not the answer, so a screen can clear it.
    Turn,
    /// The next piece of the text.
    Text(String),
    /// The model wants to use a tool. A guardrail can still say no.
    Tool(String),
}

type Watch = Arc<dyn Fn(Event) -> BoxFuture<'static, bool> + Send + Sync>;

/// Joins the pieces of text until they have `size` bytes, so that each word is not a message of its own.
/// The last piece may not arrive: when the agent ends, send the whole text of its [`Run`].
pub fn grouped<F, Fut>(size: usize, f: F) -> impl Fn(Event) -> BoxFuture<'static, bool> + Send + Sync + 'static
where
    F: Fn(Event) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = bool> + Send + 'static,
{
    let (kept, f) = (Mutex::new(String::new()), Arc::new(f));
    move |e| {
        let mut out = vec![];
        let mut k = kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Event::Text(t) = &e {
            *k += t;
        }
        let text = matches!(e, Event::Text(_));
        if !k.is_empty() && (!text || k.len() >= size) {
            out.push(Event::Text(std::mem::take(&mut k)));
        }
        if !text {
            out.push(e);
        }
        let f = f.clone();
        Box::pin(async move {
            for e in out {
                if !f(e).await {
                    return false;
                }
            }
            true
        })
    }
}

/// An agent, with limits that always apply. Cloning it is cheap, so each request can add who asks and who watches.
///
/// ```
/// # tokio::runtime::Runtime::new().unwrap().block_on(async {
/// use stroma::ai::{Agent, Answer, AskFirst, Model};
/// use stroma::tools::Toolbox;
/// # let api = Toolbox::new();
/// # let model = Model::script([Answer::say("Hola.")]);
/// let vendedor = Agent::new(&model, "Vendes pan.").tools(api).guard(AskFirst).max_steps(8);
/// let run = vendedor.run("Hola").await.unwrap();
/// assert_eq!(run.text, "Hola.");
/// # });
/// ```
#[derive(Clone)]
pub struct Agent {
    model: Model,
    instructions: String,
    tools: Toolbox,
    guards: Vec<Arc<dyn AnyGuard>>,
    cx: Cx,
    watch: Option<Watch>,
    max_steps: u32,
    max_tokens: u64,
    max_answer: u32,
    summarize_at: u64,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// It answered.
    #[default]
    Finished,
    /// A person must decide about `Run::pending`. Continue with `resume`.
    Waiting,
    /// `max_steps` ran out.
    Steps,
    /// `max_tokens` ran out.
    Tokens,
    /// A guardrail stopped it, and says why.
    Blocked(String),
    /// The model refused.
    Refused,
    /// Whoever was listening asked to stop.
    Stopped,
    /// It left the work to another member of its `Team`.
    Passed {
        /// Who has the work now.
        to: String,
        /// What they need to know.
        note: String,
    },
}

/// A tool that already ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// What the model asked for.
    pub call: Call,
    /// What the tool answered.
    pub reply: Outcome,
}

/// A run: the answer, and everything needed to review it or to continue it. Save it as JSON to keep a conversation.
///
/// It decides what runs next, so do not take one from a browser.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    /// The answer.
    pub text: String,
    /// How it ended.
    pub end: End,
    /// The conversation.
    pub messages: Vec<Message>,
    /// The tools of this run, in order.
    pub done: Vec<Done>,
    /// The calls that wait for a person.
    pub pending: Vec<Call>,
    /// How many times it asked the model.
    pub steps: u32,
    /// What it cost.
    pub usage: Usage,
    /// The same cost for each model that answered, by its name. There are several when one is the backup of another.
    pub models: BTreeMap<String, Usage>,
    /// How big the conversation is, in tokens.
    pub size: u64,
    /// How many times it was summarized. After one, `messages` starts with the summary: keep your own copy of what people read.
    pub summaries: u32,
}

impl Run {
    /// The calls of the last message, if nobody has answered them.
    fn unanswered(&self) -> Vec<Call> {
        self.messages.last().filter(|m| m.role == Role::Assistant).map_or(vec![], |m| m.calls.clone())
    }
    fn spend(&mut self, a: &super::Answer) {
        self.usage += a.usage;
        *self.models.entry(a.model.clone()).or_default() += a.usage;
    }
    /// Where the person last spoke.
    pub(super) fn last_request(&self) -> usize {
        self.messages.iter().rposition(|m| m.role == Role::User && m.results.is_empty()).unwrap_or(0)
    }
}

/// What a person decided about one pending call.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
pub struct Decision {
    /// The `id` of the call.
    pub id: String,
    /// If it may run.
    pub allow: bool,
    /// For the model, if the answer is no.
    #[serde(default)]
    pub note: String,
}

impl Decision {
    /// It may run.
    pub fn yes(id: &str) -> Self {
        Self { id: id.into(), allow: true, note: String::new() }
    }
    /// It may not, and why.
    pub fn no(id: &str, note: &str) -> Self {
        Self { id: id.into(), allow: false, note: note.into() }
    }
}

const NOT_ALLOWED: &str = "La persona no lo autorizó.";

/// The tool with which a member of a team leaves the work to another.
pub(super) struct Baton {
    pub tool: Tool,
    pub names: Vec<String>,
}

impl Baton {
    fn passed(&self, calls: &[Call]) -> Option<End> {
        let c = calls.iter().find(|c| c.name == self.tool.name && self.names.iter().any(|n| c.args["to"] == n.as_str()))?;
        Some(End::Passed { to: c.args["to"].as_str()?.into(), note: c.args["note"].as_str().unwrap_or("").into() })
    }
}

impl Agent {
    /// `instructions` say who it is and how it works: the system prompt.
    pub fn new(model: &Model, instructions: &str) -> Self {
        Self {
            model: model.clone(),
            instructions: instructions.into(),
            tools: Toolbox::new(),
            guards: vec![],
            cx: Cx::new(),
            watch: None,
            max_steps: 12,
            max_tokens: 200_000,
            max_answer: 16_000,
            summarize_at: 100_000,
        }
    }
    /// Adds the tools of a service, the same ones that your MCP server has.
    pub fn tools(mut self, t: impl Tools) -> Self {
        self.tools = self.tools.add(t);
        self
    }
    /// Adds a guardrail.
    pub fn guard(mut self, g: impl Guardrail) -> Self {
        self.guards.push(Arc::new(g));
        self
    }
    /// For whom it works. The tools receive it, and the ones that it has no permission for do not exist for the model.
    pub fn acting_for(mut self, cx: Cx) -> Self {
        self.cx = cx;
        self
    }
    /// Tells `f` what happens while it happens. If it answers `false`, the agent stops. It keeps quiet about what is not for a person:
    /// summaries, and the answers that a guardrail must review first.
    pub fn watch<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Event) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = bool> + Send + 'static,
    {
        self.watch = Some(Arc::new(move |e| Box::pin(f(e))));
        self
    }
    /// How many times it can ask the model. 12 at first.
    pub fn max_steps(mut self, n: u32) -> Self {
        self.max_steps = n;
        self
    }
    /// How many tokens it can spend, read and written. It is checked before each step, so the last one can go over. 200,000 at first.
    pub fn max_tokens(mut self, n: u64) -> Self {
        self.max_tokens = n;
        self
    }
    /// The limit of one answer of the model, reasoning included. 16,000 at first.
    pub fn max_answer(mut self, n: u32) -> Self {
        self.max_answer = n;
        self
    }
    /// When the conversation passes this many tokens, the model writes a summary and goes on from it. 100,000 at first, and zero never does.
    pub fn summarize_at(mut self, n: u64) -> Self {
        self.summarize_at = n;
        self
    }

    /// Gives the agent a task.
    pub async fn run(&self, prompt: impl Into<Message>) -> Result<Run, Fault> {
        self.reply(&Run::default(), prompt).await
    }

    /// Continues a conversation with a new message. The limits start again. A guardrail reads the text, not the pictures.
    pub async fn reply(&self, before: &Run, prompt: impl Into<Message>) -> Result<Run, Fault> {
        self.follow(before, prompt.into(), None).await
    }

    /// Continues a run that was `Waiting`, with what the person decided. A call without a decision keeps waiting.
    pub async fn resume(&self, before: &Run, decisions: &[Decision]) -> Result<Run, Fault> {
        self.go_on(before.clone(), decisions, None).await
    }

    pub(super) async fn follow(&self, before: &Run, prompt: Message, team: Option<&Baton>) -> Result<Run, Fault> {
        let mut run = Run { messages: before.messages.clone(), size: before.size, summaries: before.summaries, ..Run::default() };
        for g in &self.guards {
            if let Verdict::Guide(why) | Verdict::Ask(why) | Verdict::Block(why) = g.input(&prompt.text).await {
                run.end = End::Blocked(why);
                return Ok(run);
            }
        }
        // A question over an unanswered request leaves that request without permission.
        let open = run.unanswered();
        if !open.is_empty() {
            run.messages.push(Message::tools(open.into_iter().map(|c| refused(c, NOT_ALLOWED.into())).collect()));
        }
        run.messages.push(prompt);
        self.go_on(run, &[], team).await
    }

    async fn verdict(&self, t: &Tool, c: &Call, done: &[Done]) -> Verdict {
        let mut ask = Verdict::Pass;
        for g in &self.guards {
            match g.tool(t, c, done).await {
                Verdict::Pass => {}
                v @ Verdict::Ask(_) if ask == Verdict::Pass => ask = v,
                Verdict::Ask(_) => {}
                v => return v,
            }
        }
        ask
    }

    /// Reviews all the calls first, so that nothing runs if one of them has to wait. Returns if the run goes on.
    async fn run_tools(&self, run: &mut Run, calls: Vec<Call>, decisions: &[Decision], team: Option<&Baton>) -> Result<bool, Fault> {
        let mut denied: Vec<Option<String>> = vec![];
        for c in &calls {
            let mut why = None;
            if let Some(d) = decisions.iter().find(|d| d.id == c.id) {
                if !d.allow {
                    why = Some(if d.note.is_empty() { NOT_ALLOWED.into() } else { format!("La persona no lo autorizó: {}", d.note) });
                }
            } else if let Some(t) = self.tools.get(&c.name) {
                match self.verdict(t, c, &run.done).await {
                    Verdict::Pass => {}
                    Verdict::Guide(w) => why = Some(w),
                    Verdict::Ask(_) => run.pending.push(c.clone()),
                    Verdict::Block(w) => {
                        run.end = End::Blocked(w);
                        return Ok(false);
                    }
                }
            }
            denied.push(why);
        }
        if !run.pending.is_empty() {
            run.end = End::Waiting;
            return Ok(false);
        }
        let mut results = vec![];
        for (c, why) in calls.into_iter().zip(denied) {
            let r = match (why, team.filter(|b| b.tool.name == c.name)) {
                (Some(w), _) => refused(c, w),
                (_, Some(b)) => refused(c, format!("`to` debe ser uno de estos: {}.", b.names.join(", "))),
                _ => {
                    let r = self.tools.call(&c.name, c.args.clone(), &self.cx).await;
                    if r.broken {
                        return Err(Fault::new(Reason::Tool, format!("la herramienta `{}` falló: {}", c.name, r.text)));
                    }
                    let reply = Outcome { id: c.id.clone(), name: c.name.clone(), text: r.text, is_error: r.is_error };
                    run.done.push(Done { call: c, reply: reply.clone() });
                    reply
                }
            };
            results.push(r);
        }
        run.messages.push(Message::tools(results));
        Ok(true)
    }

    pub(super) async fn go_on(&self, mut run: Run, decisions: &[Decision], team: Option<&Baton>) -> Result<Run, Fault> {
        run.end = End::Finished;
        run.pending.clear();
        let mut req = Request::new(vec![]);
        req.system = self.instructions.clone();
        req.max_tokens = self.max_answer;
        req.tools = self.tools.list().filter(|t| self.cx.may(&t.scope)).cloned().chain(team.map(|b| b.tool.clone())).collect();
        let (mut spent, mut steps) = (Usage::default(), 0);
        loop {
            let open = run.unanswered();
            if let Some(end) = team.and_then(|b| b.passed(&open)) {
                run.end = end;
                return Ok(run);
            }
            if !open.is_empty() && !self.run_tools(&mut run, open, decisions, team).await? {
                return Ok(run);
            }
            if steps >= self.max_steps {
                run.end = End::Steps;
                return Ok(run);
            }
            if spent.total() >= self.max_tokens {
                run.end = End::Tokens;
                return Ok(run);
            }
            if self.summarize_at > 0 && run.size >= self.summarize_at && run.messages.len() > 1 {
                spent += self.summarize(&mut run, &mut req).await?;
            }
            // The conversation goes to the request and comes back, so a long one is not copied in each step.
            req.messages = std::mem::take(&mut run.messages);
            let a = self.ask(&req).await;
            run.messages = std::mem::take(&mut req.messages);
            let a = match a {
                Err(f) if f.reason == Reason::Stopped => {
                    run.end = End::Stopped;
                    return Ok(run);
                }
                a => a?,
            };
            run.size = a.usage.total();
            steps += 1;
            run.steps += 1;
            spent += a.usage;
            run.spend(&a);
            run.text = a.message.text.clone();
            match a.stop {
                Stop::Tools | Stop::Paused => run.messages.push(a.message),
                // Neither stays in the conversation, so that it can continue.
                Stop::Refused => {
                    run.end = End::Refused;
                    return Ok(run);
                }
                Stop::MaxTokens => {
                    run.end = End::Tokens;
                    return Ok(run);
                }
                Stop::End => {
                    run.messages.push(a.message);
                    let mut again = None;
                    for g in &self.guards {
                        match g.output(&run.text, &run.done).await {
                            Verdict::Pass => {}
                            Verdict::Guide(why) => {
                                again = Some(why);
                                break;
                            }
                            Verdict::Ask(why) | Verdict::Block(why) => {
                                run.text.clear();
                                run.end = End::Blocked(why);
                                return Ok(run);
                            }
                        }
                    }
                    match again {
                        None => return Ok(run),
                        Some(why) => run.messages.push(Message::user(why)),
                    }
                }
            }
        }
    }

    async fn ask(&self, req: &Request) -> Result<super::Answer, Fault> {
        let Some(w) = self.watch.as_ref().filter(|_| !self.guards.iter().any(|g| g.reviews())) else { return self.model.ask(req).await };
        let enough = || Fault::new(Reason::Stopped, "Quien escuchaba pidió parar");
        if !w(Event::Turn).await {
            return Err(enough());
        }
        let a = self.model.stream(req, &mut Ear::new(|t| w(Event::Text(t)))).await?;
        // Before the tools run, so that a `false` here arrives in time.
        for c in &a.message.calls {
            if !w(Event::Tool(c.name.clone())).await {
                return Err(enough());
            }
        }
        Ok(a)
    }

    /// Changes a long conversation for its summary and the last thing that the person asked, word for word. Returns what it cost.
    /// It asks over the same conversation, so the provider reads it from its cache.
    /// Nothing old is kept half way: a provider refuses its own reasoning when what came before it changed.
    async fn summarize(&self, run: &mut Run, req: &mut Request) -> Result<Usage, Fault> {
        let i = run.last_request();
        // The new message of the person is not part of the past.
        let fresh = i + 1 == run.messages.len();
        req.messages = run.messages[..if fresh { i } else { run.messages.len() }].to_vec();
        req.messages.push(Message::user("Escribe un resumen de esta conversación para seguir sin leerla otra vez. Incluye lo que pidió la persona, lo que se decidió, lo que ya se hizo con cada herramienta, los datos exactos que harán falta (nombres, números, ids), lo que la persona no autorizó y lo que falta. No uses herramientas y no saludes."));
        let a = self.model.ask(req).await?;
        run.spend(&a);
        // Without a good summary the conversation stays as it was, and the next turn tries again.
        run.size = 0;
        if a.stop != Stop::End || a.message.text.trim().is_empty() {
            return Ok(a.usage);
        }
        let go_on = if fresh { "" } else { "\n\nYa empezaste a atender este mensaje. Sigue desde donde dice el resumen." };
        let asked = run.messages.swap_remove(i);
        let text = format!("<resumen>\n{}\n</resumen>\nEs el resumen de lo que hablamos antes.{go_on}\n\n{}", a.message.text, asked.text);
        run.messages = vec![Message { images: asked.images, ..Message::user(text) }];
        run.summaries += 1;
        Ok(a.usage)
    }

    /// This agent as one more tool of another one. It works for whoever that one works for, with its own tools and guardrails.
    /// It cannot ask a person, so what needs a permission stays undone.
    pub fn as_tool(&self, name: &str, description: &str) -> Toolbox {
        let Value::Object(input_schema) = json!({
            "type": "object", "properties": { "task": { "type": "string", "description": "La tarea completa, con todo lo que hace falta para hacerla" } },
            "required": ["task"], "additionalProperties": false,
        }) else {
            unreachable!()
        };
        let tool = Tool { name: name.into(), description: description.into(), input_schema, read_only: false, destructive: false, scope: String::new() };
        let (agent, name) = (self.clone(), name.to_string());
        Toolbox::new().with(tool, move |args: Value, cx| {
            let (agent, name) = (agent.clone().acting_for(cx), name.clone());
            async move {
                let task = args.as_object().unwrap_or(&Map::new()).get("task").and_then(Value::as_str).unwrap_or("").to_string();
                if task.is_empty() {
                    return Err(Reply::error("Falta `task`, un texto con la tarea."));
                }
                // An agent can be inside another, so the type of this future would never end...
                let run: BoxFuture<'_, Result<Run, Fault>> = Box::pin(agent.run(task));
                let run = run.await.map_err(|e| {
                    tracing::warn!(reason = %e, agent = name, "un especialista falló");
                    if e.reason == Reason::Tool {
                        return Reply::broken(e.detail);
                    }
                    Reply::error(format!("`{name}` no pudo responder."))
                })?;
                Err(Reply::error(match run.end {
                    End::Finished => return Ok(Reply::ok(run.text)),
                    End::Waiting => format!("`{name}` necesita el permiso de una persona para seguir."),
                    End::Blocked(why) => format!("`{name}` se detuvo: {why}"),
                    _ => format!("`{name}` no terminó. Lo último que dijo: {}", run.text),
                }))
            }
        })
    }
}

fn refused(c: Call, text: String) -> Outcome {
    Outcome { id: c.id, name: c.name, text, is_error: true }
}
