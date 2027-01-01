//! What a command is going to do, before it does it.
//!
//! It is data: the terminal shows it in a few lines, and `--json` gives all of it, for an agent to explain.

use std::fmt::{self, Display, Formatter};
use std::path::PathBuf;

use serde::Serialize;
use tokio_postgres::config::Host;

use super::migrate::{Coming, sum, upcoming};
use super::risk::{Harm, Risk, risks, statements};
use super::{Db, JoinError, Link, MigrationError, Migrations, Piece, Place, Stretch};
use crate::sql;

/// What an agent needs to know to explain a plan and to apply it, for its instructions. `stroma mcp` says the same.
pub const EXPLAIN: &str = include_str!("explain.txt");

/// One thing that changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// What is done: `write`, `move` or `remove` a file, or `run` a migration.
    pub action: &'static str,
    /// The file, from the folder, or the migration.
    pub target: String,
    /// With `move`, where it goes. With `run`, its statements.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub detail: Vec<String>,
}

/// Which database it speaks of, without its address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Where {
    /// As a sentence says it.
    pub name: String,
    /// It is in this machine.
    pub local: bool,
}

/// What a command is going to do, already checked. Nothing happened yet.
#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    /// It changes if anything that the plan depends on changes. Give it back with `--id` to do exactly this.
    pub id: String,
    /// The command that does it, as it is written in the terminal.
    pub command: String,
    /// What it does, as a sentence.
    pub about: String,
    /// Each thing that changes.
    pub changes: Vec<Change>,
    /// What follows from it.
    pub implies: Vec<String>,
    /// What can go wrong with what this project has. Empty if nothing was found.
    pub risks: Vec<Risk>,
    /// What it is good for.
    pub benefits: Vec<String>,
    /// How to go back.
    pub undo: String,
    /// It deletes or changes data, or the database is in another machine: an agent cannot decide it alone.
    pub needs_person: bool,
    /// Which database it looked at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<Where>,
    /// Where that database is.
    pub places: Vec<Place>,
    /// The folder of the migrations, inside the project.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(skip)]
    pub(super) dir: PathBuf,
    /// Each file, by its name from the folder, with its text.
    #[serde(skip)]
    pub(super) writes: Vec<(String, String)>,
    #[serde(skip)]
    pub(super) removes: Vec<String>,
}

impl Plan {
    pub(super) fn new(command: String, about: String) -> Self {
        Self {
            id: String::new(),
            command,
            about,
            changes: vec![],
            implies: vec![],
            risks: vec![],
            benefits: vec![],
            undo: String::new(),
            needs_person: false,
            database: None,
            places: vec![],
            folder: String::new(),
            dir: PathBuf::new(),
            writes: vec![],
            removes: vec![],
        }
    }

    /// Says what happens with each file, and gives the plan its name.
    pub(super) fn sealed(mut self) -> Self {
        for (name, _) in &self.writes {
            // One that goes to the freezer, or comes back, is the same file in another place...
            let base = name.rsplit('/').next().unwrap_or(name);
            let from = self.removes.iter().find(|r| *r != name && r.rsplit('/').next() == Some(base));
            self.changes.push(match from {
                Some(r) => Change { action: "move", target: r.clone(), detail: vec![name.clone()] },
                None => Change { action: "write", target: name.clone(), detail: vec![] },
            });
        }
        for r in &self.removes {
            if !self.changes.iter().any(|c| c.action == "move" && c.target == *r) {
                self.changes.push(Change { action: "remove", target: r.clone(), detail: vec![] });
            }
        }
        let places: Vec<_> = self.places.iter().map(|p| (p.module, &p.all, &p.next, p.newer)).collect();
        let all = format!("{:?}", (&self.command, &self.about, &self.changes, &self.risks, &self.writes, &self.removes, &self.database, places));
        self.id = sum(&all)[..12].into();
        self
    }

    /// Writes its files. The new ones go first, so nothing is lost if it stops halfway. The plan of `db migrate` has none.
    pub fn write(&self) -> Result<(), JoinError> {
        for (name, text) in &self.writes {
            let path = self.dir.join(name);
            let done = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, text));
            done.map_err(|e| JoinError::File(path, e))?;
        }
        for name in &self.removes {
            let path = self.dir.join(name);
            std::fs::remove_file(&path).map_err(|e| JoinError::File(path, e))?;
        }
        // An empty freezer says nothing, and one with files stays...
        if self.removes.iter().any(|r| r.starts_with("freezer/")) {
            let _ = std::fs::remove_dir(self.dir.join("freezer"));
        }
        Ok(())
    }
}

/// In a few lines, for a terminal. The statements and the place of the database are only in the JSON.
impl Display for Plan {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.about)?;
        let mut line = |title: &str, text: &str| writeln!(f, "  {title:<9} {text}");
        for (action, title) in [("run", "Corre"), ("write", "Escribe"), ("move", "Mueve"), ("remove", "Quita")] {
            let all: Vec<&Change> = self.changes.iter().filter(|c| c.action == action).collect();
            let to = all.first().and_then(|c| c.detail.first()).and_then(|d| d.rsplit_once('/')).map_or("su carpeta", |(d, _)| d);
            match all.as_slice() {
                [] => {}
                [one] if action == "move" => line(title, &format!("{} a {to}", one.target))?,
                many if action == "move" => line(title, &format!("{} archivos a {to}", many.len()))?,
                many if many.len() > 4 => line(title, &format!("{}, {} y {} más", many[0].target, many[1].target, many.len() - 2))?,
                many => line(title, &many.iter().map(|c| c.target.as_str()).collect::<Vec<_>>().join(", "))?,
            }
        }
        for i in &self.implies {
            line("Implica", i)?;
        }
        if self.risks.is_empty() {
            line("Riesgos", "No encontré ninguno")?;
        }
        for r in &self.risks {
            line("Riesgo", &format!("{}: {}", r.migration, r.what))?;
        }
        for b in &self.benefits {
            line("Ganas", b)?;
        }
        line("Deshacer", &self.undo)
    }
}

impl Db {
    /// Which database it is, without its address nor its password.
    pub(super) async fn place(&self) -> Result<Where, super::Error> {
        if let Link::Pg(pg) = &self.link {
            let base: String = sql!("SELECT current_database()::text").scalar(self).await?;
            let maker = pg.itself().0;
            let here = |h: &Host| match h {
                Host::Tcp(h) => h == "localhost" || h.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()),
                #[cfg(unix)]
                Host::Unix(_) => true,
            };
            let local = maker.to.get_hosts().iter().all(here) && maker.to.get_hostaddrs().iter().all(std::net::IpAddr::is_loopback);
            return Ok(Where { name: format!("PostgreSQL en {}, base {base}", if local { "esta máquina" } else { "otra máquina" }), local });
        }
        let file: Option<String> = sql!("SELECT file FROM pragma_database_list WHERE name = 'main'").scalar(self).await?;
        let file = file.as_deref().and_then(|f| f.rsplit(['/', '\\']).next()).filter(|f| !f.is_empty()).unwrap_or("en memoria");
        Ok(Where { name: format!("SQLite en esta máquina, {file}"), local: true })
    }
}

/// `0021..0027 avisos`, or `0028 precio`.
pub(super) fn label(s: &Stretch) -> String {
    let numbers = if s.from == s.to { s.from.clone() } else { format!("{}..{}", s.from, s.to) };
    format!("{numbers} {}", s.name)
}

/// The place of a database in the migrations of a module, for a terminal.
impl Display for Place {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let (of, has) = self.all.iter().fold((0, 0), |(a, b), s| (a + s.of, b + s.applied));
        writeln!(f, "{}: {has} de {of}", self.module)?;
        for s in &self.all {
            let state = match s.applied {
                n if n == s.of => "lista",
                0 => "pendiente",
                _ => "a medias",
            };
            let more = match s.piece {
                Piece::One => String::new(),
                Piece::Group => format!("  (grupo, {} de {})", s.applied, s.of),
                Piece::Genesis => format!("  ({} de {})", s.applied, s.of),
            };
            writeln!(f, "  {state:<9}  {}{more}", label(s))?;
        }
        if self.newer > 0 {
            writeln!(f, "  La base tiene {} más, de un programa más nuevo.", self.newer)?;
        }
        if self.frozen > 0 {
            writeln!(f, "  En el freezer: {} archivos.", self.frozen)?;
        }
        if let Some(why) = &self.stuck {
            writeln!(f, "  `stroma db migrate` no puede seguir: {why}")?;
        } else if !self.next.is_empty() {
            writeln!(f, "  Sigue: {}.", self.next.iter().map(label).collect::<Vec<_>>().join(", "))?;
        }
        Ok(())
    }
}

/// What `migrate` would do to this database: which migrations, their statements, and what they cost to the data that it has now.
pub async fn plan(db: &Db, modules: &[Migrations]) -> Result<Plan, MigrationError> {
    let (places, coming, fresh) = upcoming(db, modules).await?;
    if let Some((p, why)) = places.iter().find_map(|p| Some((p, p.stuck.clone()?))) {
        return Err(MigrationError::Files { module: p.module, why });
    }
    let place = db.place().await?;
    let total: usize = coming.iter().map(|c| c.stretch.of).sum();
    let about = match total {
        0 => format!("{} ya está al día.", place.name),
        1 => format!("Corre una migración en {}.", place.name),
        n if n == coming.len() => format!("Corre {n} migraciones en {}.", place.name),
        n => format!("Pone {n} migraciones en {}, en {} pasos.", place.name, coming.len()),
    };
    let mut p = Plan::new("stroma db migrate".into(), about);
    for Coming { module, stretch, texts } in &coming {
        let name = label(stretch);
        let all: Vec<String> = texts.iter().flat_map(|(_, t)| statements(t)).collect();
        p.changes.push(Change { action: "run", target: format!("{module}: {name}"), detail: all });
        match stretch.piece {
            Piece::Genesis => {
                p.implies.push(format!("La base es nueva, así que {module} corre genesis en lugar de {} migraciones, y las da por hechas.", stretch.of))
            }
            Piece::Group => p.implies.push(format!("El grupo {} corre sus {} migraciones juntas: o quedan todas, o ninguna.", stretch.name, stretch.of)),
            Piece::One => {}
        }
        for (label, text) in texts {
            p.risks.extend(risks(db, &format!("{module} {label}"), text).await?);
        }
    }
    let loses = p.risks.iter().any(|r| matches!(r.harm, Harm::Loses | Harm::Changes | Harm::Unknown));
    if total > 0 {
        p.benefits.push("Las tablas quedan como las espera este programa.".into());
        if coming.len() > 1 {
            p.implies.push("Cada paso es una transacción: si uno falla, los anteriores se quedan.".into());
        }
    }
    p.undo = match (total, loses) {
        (0, _) => "No hay nada que deshacer.",
        (_, true) => "No hay vuelta atrás: saca un respaldo antes.",
        (_, false) => "Con otra migración que haga lo contrario.",
    }
    .into();
    // A table of a new database has nothing to lose, also when a block of code runs...
    if fresh {
        p.risks.clear();
        if total > 0 {
            p.undo = "Borra la base y créala otra vez: todavía no tiene nada.".into();
        }
    }
    p.needs_person = total > 0 && (!place.local || loses && !fresh);
    p.database = Some(place);
    p.places = places;
    Ok(p.sealed())
}
