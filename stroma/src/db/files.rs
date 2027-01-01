//! Migrations as files of a folder, and what joins them.
//!
//! ```text
//! migraciones/agenda/
//!   genesis.postgres.sql      what a new database runs instead of 0001..0020
//!   0021-0027-avisos.sql      a group: the files that it joins, one after another
//!   0028-precio.sql           a migration
//!   freezer/                  the files that were joined, as they were
//! ```
//!
//! A migration for only one of the databases is called `0028-precio.postgres.sql` or `0028-precio.sqlite.sql`.

use std::io;
use std::path::PathBuf;

use super::migrate::{Folder, sum};
use super::{Dialect, query};

/// The names of the databases in the files, in the order of `Dialect`.
pub(super) const BASES: [&str; 2] = ["postgres", "sqlite"];
const BOTH: [Dialect; 2] = [Dialect::Postgres, Dialect::Sqlite];

const GROUP: &str = "-- stroma group v1 ";
const GENESIS: &str = "-- stroma genesis v1 ";
const END: &str = "-- fin\n";
/// Goes before each file that a group joins.
const FILE: &str = "-- >> ";

/// One migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Step {
    /// The number of its file, such as `0021`.
    pub(super) number: String,
    pub(super) name: String,
    pub(super) sqlite: String,
    pub(super) postgres: String,
}

impl Step {
    /// What runs in that database, and what its checksum is made of.
    pub(super) fn sql(&self, d: Dialect) -> String {
        query::words(if d == Dialect::Postgres { &self.postgres } else { &self.sqlite }, d)
    }
    pub(super) fn sums(&self) -> [String; 2] {
        BOTH.map(|d| sum(&self.sql(d)))
    }
    /// Its files, with their names.
    pub(super) fn files(&self) -> Vec<(String, String)> {
        let base = format!("{}-{}", self.number, slug(&self.name));
        if self.sqlite == self.postgres {
            return vec![(format!("{base}.sql"), self.sqlite.clone())];
        }
        vec![(format!("{base}.postgres.sql"), self.postgres.clone()), (format!("{base}.sqlite.sql"), self.sqlite.clone())]
    }
}

/// Several migrations that are one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Group {
    pub(super) name: String,
    pub(super) steps: Vec<Step>,
}

/// What is known of a migration that genesis joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Frozen {
    pub(super) number: String,
    pub(super) name: String,
    /// Its checksum in each database, in the order of `BASES`.
    pub(super) sums: [String; 2],
}

/// The tables as they are after many migrations, for a new database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Genesis {
    pub(super) steps: Vec<Frozen>,
    /// The SQL for each database, in the order of `BASES`. A project may use only one.
    pub(super) bodies: [Option<String>; 2],
}

/// One line of the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Item {
    One(Step),
    Group(Group),
    Genesis(Genesis),
}

impl Item {
    /// The numbers that it has.
    pub(super) fn numbers(&self) -> Vec<&str> {
        match self {
            Self::One(s) => vec![&s.number],
            Self::Group(g) => g.steps.iter().map(|s| s.number.as_str()).collect(),
            Self::Genesis(g) => g.steps.iter().map(|s| s.number.as_str()).collect(),
        }
    }
}

/// The number of `0021` or `21`.
pub(super) fn number(s: &str) -> Option<u64> {
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok()).flatten()
}

/// What can go in the name of a file.
pub(super) fn slug(name: &str) -> String {
    let words: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    let out = words.split_whitespace().collect::<Vec<_>>().join("-");
    if out.is_empty() { "migracion".into() } else { out }
}

/// `0028-precio.sqlite.sql` is `0028`, `precio` and SQLite.
fn named(file: &str) -> Result<(String, String, Option<Dialect>), String> {
    let base = file.strip_suffix(".sql").unwrap_or(file);
    let of = BOTH.into_iter().find_map(|d| Some((base.strip_suffix(BASES[d as usize])?.strip_suffix('.')?, d)));
    let (base, d) = of.map_or((base, None), |(b, d)| (b, Some(d)));
    let digits = base.bytes().take_while(u8::is_ascii_digit).count();
    let (n, name) = base.split_at(digits);
    let name = name.trim_start_matches(['-', '_']);
    if number(n).is_none() || name.is_empty() {
        return Err(format!("{file} no empieza con su número, como en 0001-{}.sql.", slug(base)));
    }
    Ok((n.into(), name.into(), d))
}

/// The migrations of some files, in order.
fn steps(files: &[(String, String)]) -> Result<Vec<Step>, String> {
    let mut all: Vec<(u64, Step, [bool; 2])> = vec![];
    for (file, text) in files {
        let (n, name, d) = named(file)?;
        let value = number(&n).unwrap_or_default();
        let here = match all.iter_mut().find(|(v, ..)| *v == value) {
            Some((_, s, has)) if s.name == name && d.is_some_and(|d| !has[d as usize]) => (s, has),
            Some((_, s, _)) => return Err(format!("{file} y {}-{} tienen el mismo número.", s.number, s.name)),
            None => {
                all.push((value, Step { number: n, name, sqlite: String::new(), postgres: String::new() }, [false; 2]));
                let Some((_, s, has)) = all.last_mut() else { unreachable!() };
                (s, has)
            }
        };
        for d in d.map_or(BOTH.to_vec(), |d| vec![d]) {
            *(if d == Dialect::Postgres { &mut here.0.postgres } else { &mut here.0.sqlite }) = text.clone();
            here.1[d as usize] = true;
        }
    }
    all.sort_by_key(|(v, ..)| *v);
    Ok(all.into_iter().map(|(_, s, _)| s).collect())
}

/// Reads a folder. `files` has the name and the text of each one, in any order.
pub(super) fn items(module: &str, files: impl IntoIterator<Item = (String, String)>) -> Result<Vec<Item>, String> {
    let (mut plain, mut joined, mut genesis) = (vec![], vec![], None::<Genesis>);
    for (file, text) in files {
        // Git may change the ends of the lines in Windows, and then nothing would match...
        let text = text.replace("\r\n", "\n");
        if text.starts_with(GROUP) {
            joined.push(Item::Group(read_group(module, &text).map_err(|why| format!("{file} {why}"))?));
        } else if text.starts_with(GENESIS) {
            let g = read_genesis(module, &text).map_err(|why| format!("{file} {why}"))?;
            genesis = Some(match genesis {
                None => g,
                Some(old) if old.steps == g.steps => {
                    let [a, b] = old.bodies;
                    let [c, d] = g.bodies;
                    Genesis { steps: g.steps, bodies: [a.or(c), b.or(d)] }
                }
                Some(_) => return Err("los dos archivos de genesis no juntan lo mismo. Vuelve a escribirlos con `stroma optimize genesis`.".into()),
            });
        } else if file.starts_with("genesis.") {
            return Err(format!("{file} no lo escribió `stroma optimize genesis`, o alguien cambió su primera línea."));
        } else {
            plain.push((file, text));
        }
    }
    let mut all: Vec<Item> = steps(&plain)?.into_iter().map(Item::One).chain(joined).chain(genesis.map(Item::Genesis)).collect();
    all.sort_by_key(|i| i.numbers().first().and_then(|n| number(n)));
    // Each database keeps the place of a migration, so two cannot share one...
    let order: Vec<&str> = all.iter().flat_map(Item::numbers).collect();
    if let Some(w) = order.windows(2).find(|w| number(w[0]) >= number(w[1])) {
        return Err(format!("la {} y la {} se enciman: un archivo que ya se juntó volvió a la carpeta, o dos grupos comparten migraciones.", w[0], w[1]));
    }
    if let Some(i) = all.iter().position(|i| matches!(i, Item::Genesis(_))).filter(|i| *i > 0) {
        return Err(format!("la {} va antes de genesis, que ya se escribió. Ponle un número al final.", all[i - 1].numbers()[0]));
    }
    Ok(all)
}

/// The head of a file: what goes after its mark, and the line of each migration.
fn head<'a>(module: &str, mark: &str, text: &'a str) -> Result<(Vec<&'a str>, Vec<Frozen>, &'a str), String> {
    let bad = || "no se entiende: lo cambiaron a mano. Recupéralo de git.".to_string();
    let (head, body) = text.split_once(END).ok_or_else(bad)?;
    let first = head.lines().next().and_then(|l| l.strip_prefix(mark)).ok_or_else(bad)?;
    let said: Vec<&str> = first.split(' ').collect();
    if said.first() != Some(&module) {
        return Err(format!("es de {}, no de {module}.", said.first().unwrap_or(&"otro módulo")));
    }
    let line = |l: &str| {
        let [number, a, b, name] = l.splitn(4, ' ').collect::<Vec<_>>()[..] else { return None };
        Some(Frozen { number: number.into(), name: name.into(), sums: [a.into(), b.into()] })
    };
    let steps = head.lines().filter_map(|l| l.strip_prefix("--   ")).map(line).collect::<Option<Vec<_>>>().filter(|s| !s.is_empty()).ok_or_else(bad)?;
    Ok((said[1..].to_vec(), steps, body))
}

fn lines(steps: &[Frozen]) -> String {
    steps.iter().map(|s| format!("--   {} {} {} {}\n", s.number, s.sums[0], s.sums[1], s.name)).collect()
}

/// What is kept of a migration.
pub(super) fn freeze(s: &Step) -> Frozen {
    Frozen { number: s.number.clone(), name: s.name.clone(), sums: s.sums() }
}

/// The name and the text of the file of a group. `files` are those that it joins, as they are.
pub(super) fn write_group(module: &str, name: &str, files: &[(String, String)]) -> Result<(String, String), String> {
    let all = steps(files)?;
    let mut out = format!("{GROUP}{module} {name}\n-- Lo escribió `stroma optimize group` y no se edita. `stroma optimize ungroup {name}` lo deshace.\n");
    out += &lines(&all.iter().map(freeze).collect::<Vec<_>>());
    out += END;
    for (file, text) in files {
        if text.lines().any(|l| l.starts_with(FILE)) {
            return Err(format!("{file} tiene una línea que empieza con `{}`, que es lo que separa a las de un grupo.", FILE.trim()));
        }
        out += &format!("{FILE}{file}\n{text}\n");
    }
    let (Some(a), Some(b)) = (all.first(), all.last()) else { return Err("el grupo está vacío.".into()) };
    Ok((format!("{}-{}-{name}.sql", a.number, b.number), out))
}

/// The files that a group joins.
pub(super) fn files_of(text: &str) -> Vec<(String, String)> {
    let body = text.split_once(END).map_or("", |(_, b)| b);
    let mut all: Vec<(String, String)> = vec![];
    for l in body.split_inclusive('\n') {
        if let Some(name) = l.strip_prefix(FILE) {
            all.push((name.trim_end().into(), String::new()));
        } else if let Some((_, t)) = all.last_mut() {
            t.push_str(l);
        }
    }
    for (_, t) in &mut all {
        // The one that `write_group` added...
        t.truncate(t.strip_suffix('\n').unwrap_or(t).len());
    }
    all
}

fn read_group(module: &str, text: &str) -> Result<Group, String> {
    let (said, was, _) = head(module, GROUP, text)?;
    let all = steps(&files_of(text))?;
    if let Some((_, w)) = all.iter().map(freeze).zip(&was).find(|(s, w)| s != *w) {
        return Err(format!("no se edita, y la {} cambió. Recupéralo de git, o agrega otra migración.", w.number));
    }
    if all.len() != was.len() {
        return Err("no se entiende: le falta una parte. Recupéralo de git.".into());
    }
    Ok(Group { name: said.first().unwrap_or(&"").to_string(), steps: all })
}

/// The name and the text of the file of genesis for one database.
pub(super) fn write_genesis(module: &str, d: Dialect, steps: &[Frozen], body: &str) -> (String, String) {
    let (body, base) = (format!("{}\n", body.trim()), BASES[d as usize]);
    let text = format!(
        "{GENESIS}{module} {base} {}\n-- Lo escribió `stroma optimize genesis` y no se edita. Solo lo corre una base nueva; las originales están en freezer/.\n{}{END}{body}",
        sum(&body),
        lines(steps)
    );
    (format!("genesis.{base}.sql"), text)
}

fn read_genesis(module: &str, text: &str) -> Result<Genesis, String> {
    let (said, steps, body) = head(module, GENESIS, text)?;
    let d = BOTH.into_iter().find(|d| said.first() == Some(&BASES[*d as usize])).ok_or("es de una base que Stroma no conoce.")?;
    if said.get(1) != Some(&sum(body).as_str()) {
        return Err("no se edita, y cambió. Recupéralo de git, o vuelve a escribirlo con `stroma optimize genesis`.".into());
    }
    let mut bodies = [None, None];
    bodies[d as usize] = Some(body.to_string());
    Ok(Genesis { steps, bodies })
}

impl Folder {
    /// Where it is now: in the project if it is here, and if not, next to where the program runs.
    pub(super) fn here(&self) -> PathBuf {
        let of_project = PathBuf::from(self.project).join(self.path);
        if of_project.is_dir() { of_project } else { PathBuf::from(self.path) }
    }

    /// The files of the freezer, without those of the groups that genesis joined.
    pub(super) fn frozen(&self) -> Result<Vec<Step>, String> {
        let dir = self.here().join("freezer");
        let files = read(&dir).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => {
                format!("esa carpeta no está en {}. Corre `stroma db migrate` desde el proyecto, o copia la carpeta junto al programa.", dir.display())
            }
            _ => format!("no se pudo leer {}: {e}.", dir.display()),
        })?;
        steps(&files.into_iter().filter(|(_, t)| !t.starts_with(GROUP)).collect::<Vec<_>>())
    }
}

/// The `.sql` files of a folder, in order.
pub(super) fn read(dir: &std::path::Path) -> io::Result<Vec<(String, String)>> {
    let mut all = vec![];
    for e in std::fs::read_dir(dir)? {
        let path = e?.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()).filter(|n| n.ends_with(".sql") && path.is_file()) {
            all.push((name.to_string(), std::fs::read_to_string(&path)?.replace("\r\n", "\n")));
        }
    }
    all.sort();
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(all: &[(&str, &str)]) -> Vec<(String, String)> {
        all.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn lee_una_carpeta_en_orden() {
        let all = items("x", files(&[("10_b.sql", "B"), ("2-a.sqlite.sql", "L"), ("2-a.postgres.sql", "P"), ("00_cero.sql", "C\r\n")])).unwrap();
        let Item::One(a) = &all[1] else { panic!() };
        assert_eq!((a.number.as_str(), a.name.as_str(), a.sqlite.as_str(), a.postgres.as_str()), ("2", "a", "L", "P"));
        assert_eq!(all.iter().flat_map(Item::numbers).collect::<Vec<_>>(), ["00", "2", "10"]);
        for (bad, why) in [
            (&[("a.sql", "")][..], "no empieza con su número"),
            (&[("1-a.sql", ""), ("01-b.sql", "")], "mismo número"),
            (&[("genesis.sqlite.sql", "x")], "genesis"),
        ] {
            assert!(items("x", files(bad)).unwrap_err().contains(why));
        }
    }

    #[test]
    fn un_grupo_guarda_sus_archivos_tal_cual() {
        let own = files(&[("0002-a.sql", "CREATE TABLE a (id {id})\n\n"), ("0003-b.postgres.sql", "B -- sin salto"), ("0003-b.sqlite.sql", "")]);
        let (name, text) = write_group("x", "abecedario", &own).unwrap();
        assert_eq!(name, "0002-0003-abecedario.sql");
        assert_eq!(files_of(&text), own);
        let all = items("x", [(name.clone(), text.replace('\n', "\r\n"))]).unwrap();
        assert_eq!(all[0].numbers(), ["0002", "0003"]);
        assert!(items("x", [(name.clone(), text.replace("TABLE a", "TABLE z"))]).unwrap_err().contains("la 0002 cambió"));
        assert!(items("y", [(name.clone(), text.clone())]).unwrap_err().contains("es de x"));
        assert!(items("x", [(name, text), own[0].clone()]).unwrap_err().contains("se enciman"));
    }
}
