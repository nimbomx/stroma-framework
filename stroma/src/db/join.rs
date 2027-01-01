//! What `stroma optimize genesis`, `group`, `ungroup` and `files` do to the folder of a module.
//!
//! Each one answers with a plan that was already tried. Nothing changes in the folder until `Plan::write`, and nothing ever in `db`.

use std::path::PathBuf;

use super::files::{Frozen, Item, Step, files_of, freeze, items, number, read, slug, write_genesis, write_group};
use super::lab::{Trial, no};
use super::migrate::{Folder, Source};
use super::plan::Plan;
use super::risk::{locks, statements};
use super::{Db, Dialect, Error, MigrationError, Migrations, places};

/// Why it was not done. Nothing was written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum JoinError {
    /// It cannot be done, or the result would not be the same.
    #[error("{0}")]
    No(String),
    /// A migration failed in the database made to try it, or its files do not make sense.
    #[error(transparent)]
    Migration(#[from] MigrationError),
    /// The database did not answer.
    #[error(transparent)]
    Db(#[from] Error),
    /// A file could not be read or written.
    #[error("{0}: {1}")]
    File(PathBuf, std::io::Error),
}

/// The folder of a module, as it is in the disk.
struct Open<'a> {
    /// The person said which module.
    named: bool,
    before: &'a [Migrations],
    module: &'static str,
    folder: Folder,
    dir: PathBuf,
    files: Vec<(String, String)>,
    frozen: Vec<(String, String)>,
    items: Vec<Item>,
}

/// The module that was named, or the only one that is not of Stroma.
fn find<'a>(modules: &'a [Migrations], name: Option<&str>) -> Result<(&'a [Migrations], &'a Migrations), JoinError> {
    let own: Vec<&Migrations> = modules.iter().filter(|m| !m.module.starts_with("stroma.")).collect();
    let all = || own.iter().map(|m| m.module).collect::<Vec<_>>().join(", ");
    let module = match (name, own.as_slice()) {
        (Some(n), _) if n.starts_with("stroma.") => return no(format!("Las migraciones de {n} son de Stroma y no se juntan.")),
        (Some(n), _) => match own.iter().find(|m| m.module == n) {
            Some(m) => m.module,
            None => return no(format!("No hay migraciones de {n}. Hay de: {}.", all())),
        },
        (None, [m]) => m.module,
        (None, []) => return no("Este proyecto no tiene migraciones propias."),
        (None, _) => return no(format!("Di de qué módulo con --module. Hay de: {}.", all())),
    };
    let at = modules.iter().position(|m| m.module == module).unwrap_or_default();
    Ok((&modules[..at], &modules[at]))
}

impl<'a> Open<'a> {
    fn new(modules: &'a [Migrations], name: Option<&str>) -> Result<Self, JoinError> {
        let (before, m) = find(modules, name)?;
        let module = m.module;
        let Source::Folder(folder) = m.from else {
            return no(format!(
                "Las migraciones de {module} están en el código. Pásalas a archivos con `stroma optimize files --module {module}`, y luego ya se pueden juntar."
            ));
        };
        let dir = PathBuf::from(folder.project).join(folder.path);
        let files = read(&dir).map_err(|e| JoinError::File(dir.clone(), e))?;
        let mut compiled: Vec<(String, String)> = folder.files.iter().map(|(n, t)| (n.to_string(), t.replace("\r\n", "\n"))).collect();
        compiled.sort();
        if compiled != files {
            return no(format!(
                "{} cambió desde que se compiló el programa. Agrega `println!(\"cargo:rerun-if-changed={}\");` a tu build.rs y vuelve a correrlo.",
                folder.path, folder.path
            ));
        }
        let freezer = dir.join("freezer");
        let frozen = if freezer.is_dir() { read(&freezer).map_err(|e| JoinError::File(freezer, e))? } else { vec![] };
        Ok(Self { named: name.is_some(), before, module, folder, dir, files, frozen, items: m.items()? })
    }

    /// `command` is what comes after `stroma optimize`.
    fn plan(&self, command: String, about: String) -> Plan {
        let named = if self.named { format!(" --module {}", self.module) } else { String::new() };
        let mut p = Plan::new(format!("stroma optimize {command}{named} --force"), about);
        p.folder = self.folder.path.into();
        p.dir = self.dir.clone();
        p
    }

    /// The files of these numbers, among some.
    fn of(files: &[(String, String)], wanted: &[Frozen]) -> Vec<(String, String)> {
        let has =
            |f: &str| number(f.split(|c: char| !c.is_ascii_digit()).next().unwrap_or("")).is_some_and(|n| wanted.iter().any(|w| number(&w.number) == Some(n)));
        files.iter().filter(|(f, t)| has(f) && !t.starts_with("-- stroma ")).cloned().collect()
    }

    /// The migrations behind an item, one by one. Those of genesis come from the freezer.
    fn steps(&self, item: &Item) -> Result<Vec<Step>, JoinError> {
        match item {
            Item::One(s) => Ok(vec![s.clone()]),
            Item::Group(g) => Ok(g.steps.clone()),
            Item::Genesis(g) => {
                let all = items(self.module, Self::of(&self.frozen, &g.steps)).map_err(JoinError::No)?;
                let all: Vec<Step> = all.into_iter().filter_map(|i| if let Item::One(s) = i { Some(s) } else { None }).collect();
                for w in &g.steps {
                    match all.iter().find(|s| s.number == w.number) {
                        Some(s) if freeze(s) == *w => {}
                        Some(_) => return no(format!("La {} del freezer cambió desde que se guardó. Recupérala de git.", w.number)),
                        None => return no(format!("Falta la {} en {}/freezer. Recupérala de git.", w.number, self.folder.path)),
                    }
                }
                Ok(all)
            }
        }
    }

    fn file_of_group(&self, name: &str) -> Option<&(String, String)> {
        let first = format!("-- stroma group v1 {} {name}", self.module);
        self.files.iter().find(|(_, t)| t.lines().next() == Some(&first))
    }
}

/// Finds a number that the person wrote, such as `21` or `0021`.
fn seek(items: &[Item], said: &str) -> Result<(usize, usize), JoinError> {
    let Some(n) = number(said) else { return no(format!("`{said}` no es el número de una migración, como 0021.")) };
    for (i, item) in items.iter().enumerate() {
        if let Some(j) = item.numbers().iter().position(|x| number(x) == Some(n)) {
            return Ok((i, j));
        }
    }
    no(format!("No hay una migración {said}."))
}

pub(super) fn ends(numbers: &[&str]) -> String {
    match numbers {
        [] => String::new(),
        [one] => one.to_string(),
        [a, .., b] => format!("{a}..{b}"),
    }
}

/// Joins everything from the start until the migration `until`, or until the last one, in what a new database runs.
/// The originals go to the freezer. It can be done again later, to reach a newer one.
///
/// With SQLite in `db`, it also writes the one of PostgreSQL if `also` has a server for it.
pub async fn genesis(db: &Db, also: Option<&Db>, modules: &[Migrations], module: Option<&str>, until: Option<&str>) -> Result<Plan, JoinError> {
    let o = Open::new(modules, module)?;
    let last = match until {
        None => o.items.len().checked_sub(1),
        Some(u) => {
            let (i, j) = seek(&o.items, u)?;
            let numbers = o.items[i].numbers();
            if j + 1 < numbers.len() {
                let what = match &o.items[i] {
                    Item::Group(g) => format!("dentro del grupo {} ({})", g.name, ends(&numbers)),
                    _ => format!("dentro de genesis ({})", ends(&numbers)),
                };
                return no(format!("La {u} está {what}. Termina en {}, o deshazlo antes.", numbers[numbers.len() - 1]));
            }
            Some(i)
        }
    };
    let Some(last) = last else { return no(format!("{} no tiene migraciones.", o.module)) };
    let joined = &o.items[..=last];
    let mut steps = vec![];
    for i in joined {
        steps.extend(o.steps(i)?);
    }
    if steps.len() < 2 {
        return no("Hacen falta al menos dos migraciones para juntarlas.");
    }
    let frozen: Vec<Frozen> = steps.iter().map(freeze).collect();
    let numbers: Vec<&str> = steps.iter().map(|s| s.number.as_str()).collect();
    let said = until.map_or(String::new(), |_| format!(" --until {}", numbers[numbers.len() - 1]));
    let mut plan = o.plan(format!("genesis{said}"), format!("genesis junta {} migraciones de {}: {}.", steps.len(), o.module, ends(&numbers)));

    let trial = |db| Trial { db, before: o.before, module: o.module, steps: &steps };
    let (body, mut roles) = trial(db).genesis().await?;
    plan.writes.push(write_genesis(o.module, db.dialect(), &frozen, &body));
    let other = match (db.dialect(), also) {
        // It costs nothing to try, and a project that does not use SQLite may have things that only PostgreSQL understands...
        (Dialect::Postgres, _) => trial(&Db::memory().await).genesis().await.ok().map(|(b, _)| (Dialect::Sqlite, b)),
        (Dialect::Sqlite, Some(pg)) if pg.dialect() == Dialect::Postgres => {
            let (b, r) = trial(pg).genesis().await?;
            roles = r;
            Some((Dialect::Postgres, b))
        }
        _ => None,
    };
    match other {
        Some((d, b)) => plan.writes.push(write_genesis(o.module, d, &frozen, &b)),
        None if db.dialect() == Dialect::Sqlite => {
            plan.implies.push("Sirve para SQLite. Para que también sirva para PostgreSQL, pon un servidor en STROMA_PRUEBAS_PG.".into())
        }
        None => plan.implies.push("Sirve para PostgreSQL. En SQLite estas migraciones no corren.".into()),
    }
    if !roles.is_empty() {
        plan.implies.push(format!("Al probarlo, tus migraciones crearon roles en el servidor, y ahí siguen: {}.", roles.join(", ")));
    }
    for i in joined {
        let files = match i {
            Item::One(_) => Open::of(&o.files, &[freeze(&o.steps(i)?[0])]),
            Item::Group(g) => o.file_of_group(&g.name).into_iter().cloned().collect(),
            // Its migrations are already in the freezer...
            Item::Genesis(_) => o
                .files
                .iter()
                .filter(|(n, _)| n.starts_with("genesis.") && !plan.writes.iter().any(|(w, _)| w == n))
                .map(|(n, _)| (n.clone(), String::new()))
                .collect(),
        };
        for (name, text) in files {
            if !matches!(i, Item::Genesis(_)) {
                plan.writes.push((format!("freezer/{name}"), text));
            }
            plan.removes.push(name);
        }
    }
    plan.benefits.push(format!("Una base nueva corre un archivo en lugar de {} migraciones.", steps.len()));
    plan.benefits.push("Las tablas de hoy se leen en un archivo, sin seguir sus cambios.".into());
    plan.implies.push(
        "Una base que ya corrió todas no nota nada. Una que va a medias termina con las originales, así que freezer/ se sube a git y va con el programa."
            .into(),
    );
    let seeded: Vec<String> = seeds(&body);
    if !seeded.is_empty() {
        plan.implies.push(format!("Guarda las filas que tus migraciones ponen en {}.", seeded.join(", ")));
    }
    plan.undo = "stroma optimize ungroup genesis --force. Ninguna base cambia.".into();
    o.agrees(&plan)?;
    plan.with(db, modules).await
}

/// The tables that have rows from the start, with how many.
fn seeds(body: &str) -> Vec<String> {
    let mut all: Vec<(String, usize)> = vec![];
    for s in statements(body) {
        let Some(table) = s.strip_prefix("INSERT INTO ").and_then(|r| r.split(' ').next()) else { continue };
        let table = table.trim_matches('"').to_string();
        match all.iter_mut().find(|(t, _)| *t == table) {
            _ if table == "sqlite_sequence" => {}
            Some((_, n)) => *n += 1,
            None => all.push((table, 1)),
        }
    }
    all.into_iter().map(|(t, n)| format!("{t} ({n})")).collect()
}

impl Plan {
    /// Adds where the database is, and closes it.
    async fn with(mut self, db: &Db, modules: &[Migrations]) -> Result<Self, JoinError> {
        self.places = places(db, modules).await?;
        self.database = Some(db.place().await?);
        Ok(self.sealed())
    }
}

/// The places of `said`, which has numbers and ranges such as `0021..0027`.
fn chosen(items: &[Item], said: &[String]) -> Result<Vec<usize>, JoinError> {
    let mut all = vec![];
    for s in said.iter().flat_map(|s| s.split(',')).map(str::trim).filter(|s| !s.is_empty()) {
        let (a, b) = s.split_once("..").unwrap_or((s, s));
        let ((a, _), (b, _)) = (seek(items, a)?, seek(items, b.trim_start_matches(['.', '=']))?);
        if b < a {
            return no(format!("`{s}` va al revés."));
        }
        all.extend(a..=b);
    }
    all.sort_unstable();
    all.dedup();
    if let Some(w) = all.windows(2).find(|w| w[1] > w[0] + 1) {
        let missing: Vec<&str> = (w[0] + 1..w[1]).flat_map(|i| items[i].numbers()).collect();
        return no(format!("Falta la {}: un grupo solo junta migraciones seguidas.", ends(&missing)));
    }
    Ok(all)
}

/// Joins the migrations `said`, which have to be one after another, in a group called `name`. The originals go to the freezer.
pub async fn group(db: &Db, modules: &[Migrations], module: Option<&str>, name: &str, said: &[String]) -> Result<Plan, JoinError> {
    let o = Open::new(modules, module)?;
    if name != slug(name) || name == "genesis" || number(name).is_some() {
        return no(format!("`{name}` no sirve como nombre de un grupo. Usa minúsculas y guiones, como en agenda-nueva."));
    }
    if o.items.iter().any(|i| matches!(i, Item::Group(g) if g.name == name))
        || o.frozen.iter().any(|(_, t)| t.lines().next() == Some(&format!("-- stroma group v1 {} {name}", o.module)))
    {
        return no(format!("Ya hay un grupo {name}."));
    }
    let places = chosen(&o.items, said)?;
    for i in &places {
        match &o.items[*i] {
            Item::One(_) => {}
            Item::Group(g) => {
                return no(format!("La {} ya está en el grupo {}. Deshazlo antes con `stroma optimize ungroup {}`.", g.steps[0].number, g.name, g.name));
            }
            Item::Genesis(_) => return no(format!("Hasta la {} ya están en genesis.", o.items[*i].numbers().last().unwrap_or(&""))),
        }
    }
    let (Some(first), true) = (places.first(), places.len() > 1) else { return no("Hacen falta al menos dos migraciones para un grupo.") };
    let mut steps = vec![];
    for i in &o.items[..first + places.len()] {
        steps.extend(o.steps(i)?);
    }
    let own = &steps[steps.len() - places.len()..];
    let files = Open::of(&o.files, &own.iter().map(freeze).collect::<Vec<_>>());
    let roles = Trial { db, before: o.before, module: o.module, steps: &steps }.group(places.len()).await?;
    let numbers: Vec<&str> = own.iter().map(|s| s.number.as_str()).collect();
    let mut plan =
        o.plan(format!("group {name} {}", ends(&numbers)), format!("El grupo {name} junta {} migraciones de {}: {}.", own.len(), o.module, ends(&numbers)));
    if !roles.is_empty() {
        plan.implies.push(format!("Al probarlo, tus migraciones crearon roles en el servidor, y ahí siguen: {}.", roles.join(", ")));
    }
    plan.writes.push(write_group(o.module, name, &files).map_err(JoinError::No)?);
    plan.writes.extend(files.iter().map(|(n, t)| (format!("freezer/{n}"), t.clone())));
    plan.removes.extend(files.into_iter().map(|(n, _)| n));
    plan.benefits.push(format!(
        "La carpeta tiene {} archivos en lugar de {}, y lo que se hizo para {name} se lee junto.",
        o.items.len() - places.len() + 1,
        o.items.len()
    ));
    plan.implies.push("Una base que no corrió ninguna las corre juntas: o quedan todas, o ninguna. Una que va a medias termina con las que le faltan.".into());
    let texts: Vec<String> = own.iter().map(|s| s.sql(db.dialect())).collect();
    let stopped = locks(&texts);
    if !stopped.is_empty() {
        let (what, can) = (stopped.join(" y "), if stopped.len() > 1 { "pueden" } else { "puede" });
        plan.implies.push(format!("Al correr en una base con datos, {what} no se {can} usar hasta que termina la última del grupo."));
    }
    plan.undo = format!("stroma optimize ungroup {name} --force. Ninguna base cambia.");
    o.agrees(&plan)?;
    plan.with(db, modules).await
}

impl Open<'_> {
    /// What the folder would have runs the same as now, in the same order. Every database has its checksums written.
    fn agrees(&self, plan: &Plan) -> Result<(), JoinError> {
        let kept = self.files.iter().filter(|(n, _)| !plan.removes.contains(n) && !plan.writes.iter().any(|(w, _)| w == n)).cloned();
        let new = plan.writes.iter().filter(|(n, _)| !n.contains('/')).cloned();
        let after = items(self.module, kept.chain(new)).map_err(JoinError::No)?;
        let sums = |all: &[Item]| {
            let of = |i: &Item| match i {
                Item::One(s) => vec![s.sums()],
                Item::Group(g) => g.steps.iter().map(Step::sums).collect(),
                Item::Genesis(g) => g.steps.iter().map(|s| s.sums.clone()).collect(),
            };
            all.iter().flat_map(of).collect::<Vec<_>>()
        };
        if sums(&after) == sums(&self.items) { Ok(()) } else { no("El resultado no corre lo mismo que ahora, así que no se escribió.") }
    }
}

/// Undoes a group, or genesis if that is its name: the originals come back from the freezer. It does not touch any database.
pub fn ungroup(modules: &[Migrations], module: Option<&str>, name: &str) -> Result<Plan, JoinError> {
    let o = Open::new(modules, module)?;
    let wanted = |i: &&Item| match i {
        Item::Genesis(_) => name == "genesis",
        Item::Group(g) => g.name == name,
        Item::One(_) => false,
    };
    let Some(item) = o.items.iter().find(wanted) else {
        if o.frozen.iter().any(|(_, t)| t.lines().next() == Some(&format!("-- stroma group v1 {} {name}", o.module))) {
            return no(format!("El grupo {name} está dentro de genesis. Deshaz antes genesis, con `stroma optimize ungroup genesis`."));
        }
        let names: Vec<&str> = o
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Group(g) => Some(g.name.as_str()),
                Item::Genesis(_) => Some("genesis"),
                Item::One(_) => None,
            })
            .collect();
        return no(if names.is_empty() {
            format!("{} no tiene grupos ni genesis.", o.module)
        } else {
            format!("No hay un grupo {name}. Hay: {}.", names.join(", "))
        });
    };
    let steps = o.steps(item)?;
    let mut plan =
        o.plan(format!("ungroup {name}"), format!("Deshace {name}: vuelven {} migraciones de {}, {}.", steps.len(), o.module, ends(&item.numbers())));
    let mut wanted: Vec<Frozen> = steps.iter().map(freeze).collect();
    let back = match item {
        Item::Group(g) => {
            let Some((file, text)) = o.file_of_group(&g.name) else { return no(format!("No encuentro el archivo del grupo {name}.")) };
            plan.removes.push(file.clone());
            // They are also inside of it, already checked...
            files_of(text)
        }
        _ => {
            plan.removes.extend(o.files.iter().filter(|(n, _)| n.starts_with("genesis.")).map(|(n, _)| n.clone()));
            let mut back = vec![];
            // A group that was joined comes back as a group, and its migrations stay in the freezer...
            for (file, text) in o.frozen.iter().filter(|(_, t)| t.starts_with("-- stroma group")) {
                let inside = items(o.module, [(file.clone(), text.clone())]).map_err(JoinError::No)?;
                let numbers: Vec<&str> = inside.iter().flat_map(Item::numbers).collect();
                if numbers.iter().all(|n| wanted.iter().any(|w| w.number == *n)) {
                    wanted.retain(|w| !numbers.contains(&w.number.as_str()));
                    plan.removes.push(format!("freezer/{file}"));
                    back.push((file.clone(), text.clone()));
                }
            }
            back.extend(Open::of(&o.frozen, &wanted));
            back
        }
    };
    plan.removes.extend(Open::of(&o.frozen, &wanted).into_iter().map(|(n, _)| format!("freezer/{n}")));
    plan.writes = back;
    plan.implies.push(
        "Ninguna base cambia, ni sus datos: la que ya corrió el grupo tiene anotadas las originales."
            .replace("el grupo", if name == "genesis" { "genesis" } else { "el grupo" }),
    );
    plan.benefits.push("Puedes agruparlas de otra forma.".into());
    plan.undo = match item {
        Item::Group(_) => format!("stroma optimize group {name} {} --force", ends(&item.numbers())),
        _ => format!("stroma optimize genesis --until {} --force", item.numbers().last().unwrap_or(&"")),
    };
    o.agrees(&plan)?;
    Ok(plan.sealed())
}

/// Writes in files the migrations that are in the code, so that they can be joined. Each database keeps what it has: they are the same.
/// `project` is where the project is.
pub fn to_files(modules: &[Migrations], module: Option<&str>, project: &std::path::Path) -> Result<Plan, JoinError> {
    let (_, m) = find(modules, module)?;
    let name = m.module;
    let Source::Code(all) = &m.from else { return no(format!("Las migraciones de {name} ya están en archivos.")) };
    let folder = format!("migraciones/{}", slug(name));
    let dir = project.join(&folder);
    if dir.exists() {
        return no(format!("Ya existe {folder}. Bórrala o cámbiale el nombre antes."));
    }
    let writes: Vec<(String, String)> = all.iter().flat_map(|i| if let Item::One(s) = i { s.files() } else { vec![] }).collect();
    let after = items(name, writes.clone()).map_err(JoinError::No)?;
    let sums = |all: &[Item]| all.iter().filter_map(|i| if let Item::One(s) = i { Some(s.sums()) } else { None }).collect::<Vec<_>>();
    if all.is_empty() || sums(&after) != sums(all) {
        return no(format!("Las migraciones de {name} no quedarían iguales en archivos, así que no se escribieron."));
    }
    let mut notes = vec![format!("En el código, cambia `Migrations::new(\"{name}\")` y sus pasos por `stroma::migrations!(\"{name}\", \"{folder}\")`.")];
    let line = "println!(\"cargo:rerun-if-changed=migraciones\");";
    let build = project.join("build.rs");
    if !std::fs::read_to_string(build).is_ok_and(|t| t.contains("rerun-if-changed=migraciones")) {
        notes.push(format!("Para que un archivo nuevo se compile, crea build.rs junto a Cargo.toml con `fn main() {{ {line} }}`."));
    }
    let about = format!("Pasa {} migraciones de {name} a archivos.", all.len());
    let named = module.map_or(String::new(), |m| format!(" --module {m}"));
    let mut plan = Plan::new(format!("stroma optimize files{named} --force"), about);
    plan.implies = notes;
    plan.implies.push("Ninguna base cambia: el SQL es el mismo, letra por letra.".into());
    plan.benefits.push("Ya puedes juntarlas con `stroma optimize group` y `stroma optimize genesis`.".into());
    plan.undo = format!("Borra {folder} y deja el código como estaba.");
    (plan.folder, plan.dir, plan.writes) = (folder, dir, writes);
    Ok(plan.sealed())
}
