//! `stroma mcp`: an MCP server for the agent of who develops, in this machine.
//!
//! It knows nothing by itself. Each tool runs a command of the project with `--json`, so an agent and a terminal see the same plan.
//! It speaks by stdin and stdout with who started it, and no program that goes to a server has it.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::project;

/// The versions of the protocol that it speaks. What it uses is the same in all of them.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// A plan is for now. After this, the agent asks for another.
const RECENT: Duration = Duration::from_secs(30 * 60);

const HOW: &str = include_str!("../../stroma/src/db/explain.txt");

/// What the agent was told that it may apply.
struct Asked {
    args: Vec<String>,
    command: String,
    needs_person: bool,
    at: Instant,
}

/// Runs the command of the project and answers its stdout, or its stderr if it failed.
type Runner<'a> = Box<dyn Fn(&[String]) -> Result<String, String> + 'a>;

struct Server<'a> {
    run: Runner<'a>,
    plans: HashMap<String, Asked>,
}

fn text(v: &Value, name: &str) -> Option<String> {
    v[name].as_str().map(str::trim).filter(|s| !s.is_empty()).map(Into::into)
}

/// The words of the optimization that `v` asks for.
fn words(v: &Value) -> Result<Vec<String>, String> {
    let need = |n: &str| text(v, n).ok_or(format!("Falta `{n}`."));
    let what = need("command")?;
    let mut all = vec!["db".to_string(), "optimize".into(), what.clone()];
    let mut free = vec![];
    match what.as_str() {
        "files" => {}
        "genesis" => all.extend(text(v, "until").map(|u| format!("--until={u}"))),
        "group" => {
            free.push(need("name")?);
            let said = v["migrations"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(Into::into));
            free.extend(said.chain(text(v, "migrations")));
            if free.len() < 2 {
                return Err("Falta `migrations`, como [\"0021..0027\"].".into());
            }
        }
        "ungroup" => free.push(need("name")?),
        other => return Err(format!("`{other}` no es un comando de estos: genesis, group, ungroup o files.")),
    }
    all.extend(text(v, "module").map(|m| format!("--module={m}")));
    // After the flags, and apart, so that a name that begins with a dash is only a name...
    if !free.is_empty() {
        all.push("--".into());
        all.extend(free);
    }
    Ok(all)
}

/// `args` with more flags, before what goes after `--`.
fn with(args: &[String], more: &[&str]) -> Vec<String> {
    let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args[..at].iter().cloned().chain(more.iter().map(ToString::to_string)).chain(args[at..].iter().cloned()).collect()
}

fn tools() -> Value {
    let only = "Es una optimización: úsala solo si la persona la pide o pide optimizar, nunca por tu cuenta.";
    json!([
        {
            "name": "db_status",
            "title": "Ver en qué punto está la base",
            "description": "Dice qué migraciones tiene la base, cuáles faltan y qué correría `migrate`. No cambia nada.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": "db_plan",
            "title": "Pedir el plan de las migraciones que faltan",
            "description": "Dice exactamente qué haría `stroma db migrate` en esta base: sentencias, riesgos con los datos de hoy, beneficios y cómo deshacerlo. No cambia nada.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": "optimize_review",
            "title": "Revisar qué conviene optimizar",
            "description": format!("Revisa el proyecto y dice qué convendría y qué se ganaría. No cambia nada. {only}"),
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": "optimize_plan",
            "title": "Pedir el plan de una optimización",
            "description": format!("Dice qué haría, ya comprobado, sin cambiar nada. `genesis` junta las migraciones desde el inicio en una, que solo corre una base nueva. `group` junta unas seguidas. `ungroup` deshace un grupo, o genesis. `files` pasa a archivos las que están en el código. {only}"),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "command": { "type": "string", "enum": ["genesis", "group", "ungroup", "files"] },
                    "until": { "type": "string", "description": "Con genesis: hasta cuál, como 0020. Sin él, todas." },
                    "name": { "type": "string", "description": "Con group y ungroup: el nombre del grupo. Para deshacer genesis, `genesis`." },
                    "migrations": { "type": "array", "items": { "type": "string" }, "description": "Con group: cuáles, como [\"0021..0027\"] o una por una." },
                    "module": { "type": "string", "description": "De qué módulo, si el proyecto tiene varios." }
                },
                "required": ["command"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": "db_apply",
            "title": "Hacer lo que dice un plan",
            "description": "Hace un plan de db_plan o de optimize_plan, después de que la persona lo aceptó. Se niega si algo cambió desde entonces, si el plan tiene más de 30 minutos, o si borra o cambia datos, o la base está en otra máquina: eso lo corre una persona.",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string", "description": "El `id` del plan." } },
                "required": ["id"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false }
        }
    ])
}

impl Server<'_> {
    fn call(&mut self, name: &str, v: &Value) -> Result<String, String> {
        match name {
            "db_status" => (self.run)(&["db".into(), "status".into(), "--json".into()]),
            "optimize_review" => (self.run)(&["db".into(), "optimize".into(), "--json".into()]),
            "db_plan" | "optimize_plan" => {
                let args = if name == "db_plan" { vec!["db".to_string(), "migrate".into()] } else { words(v)? };
                let said = (self.run)(&with(&args, &["--json"]))?;
                let plan: Value =
                    serde_json::from_str(&said).map_err(|_| "El programa no respondió con un plan. Súbelo a esta versión de Stroma con `stroma upgrade`.")?;
                if let (Some(id), Some(command)) = (text(&plan, "id"), text(&plan, "command")) {
                    self.plans.insert(id, Asked { args, command, needs_person: plan["needs_person"] != json!(false), at: Instant::now() });
                }
                Ok(said)
            }
            "db_apply" => {
                let id = text(v, "id").ok_or("Falta `id`.")?;
                let Some(p) = self.plans.get(&id).filter(|p| p.at.elapsed() < RECENT) else {
                    return Err(format!("No hay un plan reciente {id}. Pide otro y enséñaselo a la persona."));
                };
                if p.needs_person {
                    return Err(format!(
                        "Este plan lo corre una persona, porque borra o cambia datos, o la base está en otra máquina. No se hizo nada. El comando es: {} --id {id}",
                        p.command
                    ));
                }
                let flag = format!("--id={id}");
                let more: &[&str] = if p.args[1] == "migrate" { &["--json", &flag] } else { &["--json", "--force", &flag] };
                (self.run)(&with(&p.args, more))?;
                let done = format!("Listo: {}", p.command);
                self.plans.remove(&id);
                Ok(done)
            }
            other => Err(format!("No hay una herramienta {other}.")),
        }
    }

    /// The answer to a message, or nothing if it does not want one.
    fn answer(&mut self, line: &str) -> Option<Value> {
        let fail = |id: &Value, code: i32, why: &str| Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why } }));
        let Ok(m) = serde_json::from_str::<Value>(line) else { return fail(&Value::Null, -32700, "No es JSON.") };
        let id = m.get("id").filter(|i| !i.is_null())?;
        let p = &m["params"];
        let result = match m["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let theirs = p["protocolVersion"].as_str().and_then(|v| VERSIONS.iter().find(|x| **x == v)).unwrap_or(&VERSIONS[0]);
                json!({
                    "protocolVersion": theirs,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "stroma", "title": "Stroma", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": HOW.trim()
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tools() }),
            "tools/call" => {
                let r = self.call(p["name"].as_str().unwrap_or_default(), &p["arguments"]);
                let bad = r.is_err();
                let (Ok(said) | Err(said)) = r;
                json!({ "content": [{ "type": "text", "text": said.trim() }], "isError": bad })
            }
            "" => return None,
            _ => return fail(id, -32601, "Ese método no existe aquí."),
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }
}

/// Builds the project and runs one of its commands.
fn in_project(root: &Path, bin: Option<&str>, args: &[String]) -> Result<String, String> {
    let exe = project::program(root, bin).map_err(|e| format!("{e} Revísalo con `stroma check`."))?;
    let out = Command::new(exe).args(args).current_dir(root).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let said = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if out.status.success() { Ok(said(&out.stdout)) } else { Err(said(&out.stderr)) }
}

/// Listens until who started it goes away.
pub fn serve(from: &Path, bin: Option<&str>) -> Result<(), String> {
    let root: PathBuf = project::root(from).ok_or("Aquí no hay un proyecto de Stroma. Entra a su carpeta.")?;
    let mut server = Server { run: Box::new(|args| in_project(&root, bin, args)), plans: HashMap::new() };
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(a) = server.answer(&line) {
            writeln!(out, "{a}").and_then(|()| out.flush()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn ask(s: &mut Server<'_>, tool: &str, args: &Value) -> (bool, String) {
        let m = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let a = s.answer(&m.to_string()).unwrap();
        (a["result"]["isError"] == json!(false), a["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }

    #[test]
    fn solo_hace_un_plan_que_dio_y_que_no_pide_a_una_persona() {
        let ran = RefCell::new(vec![]);
        let run = |args: &[String]| {
            ran.borrow_mut().push(args.join(" "));
            let needs = args[1] == "migrate";
            let what = args[1..].iter().take_while(|a| !a.starts_with('-')).cloned().collect::<Vec<_>>().join(" ");
            Ok(json!({ "id": if needs { "aaa" } else { "bbb" }, "command": format!("stroma {what}"), "needs_person": needs }).to_string())
        };
        let mut s = Server { run: Box::new(run), plans: HashMap::new() };
        assert!(!ask(&mut s, "db_apply", &json!({ "id": "bbb" })).0);
        assert!(ask(&mut s, "optimize_plan", &json!({ "command": "group", "name": "--force", "migrations": ["1..2"] })).0);
        assert_eq!(ran.borrow_mut().pop().unwrap(), "db optimize group --json -- --force 1..2");
        assert_eq!(ask(&mut s, "db_apply", &json!({ "id": "bbb" })), (true, "Listo: stroma optimize group".into()));
        assert_eq!(ran.borrow_mut().pop().unwrap(), "db optimize group --json --force --id=bbb -- --force 1..2");
        // Once done, the plan is over.
        assert!(!ask(&mut s, "db_apply", &json!({ "id": "bbb" })).0);
        assert!(ask(&mut s, "db_plan", &json!({})).0);
        ran.borrow_mut().clear();
        let (good, why) = ask(&mut s, "db_apply", &json!({ "id": "aaa" }));
        assert!(!good && why.contains("lo corre una persona") && why.contains("--id aaa"), "{why}");
        for bad in [json!({ "command": "reset" }), json!({ "command": "group", "name": "a" }), json!({})] {
            assert!(!ask(&mut s, "optimize_plan", &bad).0);
        }
        assert!(ran.borrow().is_empty());
    }

    #[test]
    fn habla_mcp() {
        let mut s = Server { run: Box::new(|_| Err("no".into())), plans: HashMap::new() };
        let a = s.answer(r#"{"jsonrpc":"2.0","id":"x","method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#).unwrap();
        assert_eq!((a["id"].as_str(), a["result"]["protocolVersion"].as_str()), (Some("x"), Some("2025-06-18")));
        assert!(s.answer(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        assert_eq!(s.answer(r#"{"id":2,"method":"tools/list"}"#).unwrap()["result"]["tools"].as_array().unwrap().len(), 5);
        assert_eq!(s.answer(r#"{"id":3,"method":"resources/list"}"#).unwrap()["error"]["code"], -32601);
        assert_eq!(s.answer("hola").unwrap()["error"]["code"], -32700);
    }
}
