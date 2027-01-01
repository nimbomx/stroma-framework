//! Several agents on one job: a team that passes the work along, and several that work at the same time.

use std::future::Future;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::agent::Baton;
use super::{Agent, Decision, End, Fault, Message, Reason, Run, Usage};
use crate::tools::Tool;

struct Member {
    name: String,
    does: String,
    agent: Agent,
}

/// Agents that take turns. The first member starts, and each one answers or leaves the work to another.
#[derive(Default)]
pub struct Team {
    members: Vec<Member>,
    max_passes: usize,
}

/// When the work changed hands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    /// Who had it.
    pub from: String,
    /// Who has it now.
    pub to: String,
    /// What the first one wrote for the second.
    pub note: String,
}

/// What a team did. It is JSON, as a `Run`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamRun {
    /// Who has the work now.
    pub by: String,
    /// The run of that member. `end` and `pending` are read there.
    pub run: Run,
    /// What the person asked, for whoever comes next.
    pub asked: String,
    /// When the work changed hands.
    pub passes: Vec<Pass>,
    /// What all the members spent on this request.
    pub usage: Usage,
}

impl Team {
    /// Without members yet. The work can change hands 6 times for one request.
    pub fn new() -> Self {
        Self { members: vec![], max_passes: 6 }
    }
    /// Adds an agent. `does` says what it is good at: the others read it to decide who follows.
    pub fn member(mut self, name: &str, does: &str, agent: Agent) -> Self {
        self.members.push(Member { name: name.into(), does: does.into(), agent });
        self
    }
    /// How many times the work can change hands for one request.
    pub fn max_passes(mut self, n: usize) -> Self {
        self.max_passes = n;
        self
    }

    fn find(&self, name: &str) -> Result<(&Member, Option<Baton>), Fault> {
        let m = self.members.iter().find(|m| m.name == name).ok_or_else(|| Fault::new(Reason::Request, format!("El equipo no tiene a `{name}`")))?;
        let others: Vec<&Member> = self.members.iter().filter(|o| o.name != name).collect();
        if others.is_empty() {
            return Ok((m, None));
        }
        let names: Vec<String> = others.iter().map(|m| m.name.clone()).collect();
        let who: String = others.iter().map(|m| format!(" {}: {}", m.name, m.does)).collect();
        let Value::Object(input_schema) = json!({
            "type": "object",
            "properties": {
                "to": { "type": "string", "enum": names },
                "note": { "type": "string", "description": "Lo que averiguaste y lo que falta. Es lo único que verá" },
            },
            "required": ["to", "note"], "additionalProperties": false,
        }) else {
            unreachable!()
        };
        let tool = Tool {
            name: "pasar_a".into(),
            description: format!("Deja el trabajo a otra persona del equipo cuando le toca a ella. Úsala sola, sin otras herramientas.{who}"),
            input_schema,
            read_only: false,
            destructive: false,
            scope: String::new(),
        };
        Ok((m, Some(Baton { tool, names })))
    }

    /// Gives the team a request.
    pub async fn run(&self, prompt: impl Into<Message>) -> Result<TeamRun, Fault> {
        let by = self.members.first().ok_or_else(|| Fault::new(Reason::Request, "El equipo no tiene a nadie"))?.name.clone();
        self.reply(&TeamRun { by, ..TeamRun::default() }, prompt).await
    }

    /// Continues the conversation with whoever had the work.
    pub async fn reply(&self, before: &TeamRun, prompt: impl Into<Message>) -> Result<TeamRun, Fault> {
        let (prompt, (m, baton)) = (prompt.into(), self.find(&before.by)?);
        let asked = prompt.text.clone();
        let run = m.agent.follow(&before.run, prompt, baton.as_ref()).await?;
        self.onward(TeamRun { by: m.name.clone(), asked, passes: vec![], usage: run.usage, run }).await
    }

    /// Continues a run that was `Waiting`, with what the person decided.
    pub async fn resume(&self, before: &TeamRun, decisions: &[Decision]) -> Result<TeamRun, Fault> {
        let (m, baton) = self.find(&before.by)?;
        let run = m.agent.go_on(before.run.clone(), decisions, baton.as_ref()).await?;
        // The cost of a run includes what it had before the pause.
        let usage = before.usage + run.usage.minus(before.run.usage);
        self.onward(TeamRun { run, usage, ..before.clone() }).await
    }

    /// Follows the work while it changes hands. Each member starts with a clean conversation: the request and the note.
    async fn onward(&self, mut t: TeamRun) -> Result<TeamRun, Fault> {
        while let End::Passed { to, note } = t.run.end.clone() {
            if t.passes.len() >= self.max_passes {
                t.run.end = End::Steps;
                break;
            }
            let (m, baton) = self.find(&to)?;
            let images = t.run.messages.get(t.run.last_request()).map_or(vec![], |m| m.images.clone());
            let first = Message { images, ..Message::user(format!("{}\n\n<nota de=\"{}\">\n{note}\n</nota>", t.asked, t.by)) };
            t.run = m.agent.go_on(Run { messages: vec![first], ..Run::default() }, &[], baton.as_ref()).await?;
            t.usage += t.run.usage;
            t.passes.push(Pass { from: std::mem::replace(&mut t.by, to.clone()), to, note });
        }
        Ok(t)
    }
}

/// Does all the jobs, at most `at_once` at the same time, and returns their results in the same order. One that fails does not stop the others.
///
/// ```
/// # tokio::runtime::Runtime::new().unwrap().block_on(async {
/// # use stroma::ai::{Agent, Answer, Model, together};
/// # let model = Model::script([Answer::say("Bien."), Answer::say("Bien.")]);
/// let (abogada, contador) = (Agent::new(&model, "Revisas contratos."), Agent::new(&model, "Revisas cuentas."));
/// let runs = together(4, [&abogada, &contador].map(|a| a.run("Revisa esto."))).await;
/// assert_eq!(runs.len(), 2);
/// # });
/// ```
pub async fn together<F: Future>(at_once: usize, jobs: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    futures_util::stream::iter(jobs).buffered(at_once.max(1)).collect().await
}
