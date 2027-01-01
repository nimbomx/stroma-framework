use serde::Serialize;

use super::join::ends;
use super::{Db, MigrationError, Migrations, Piece, places, review};

/// From how many loose migrations on it is worth joining them.
const MANY: usize = 10;

/// Something that would make the project lighter. It works the same without it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Advice {
    /// What there is now.
    pub what: String,
    /// What would be better.
    pub gain: String,
    /// The command that shows the plan, or what to write.
    pub how: String,
}

/// What is worth optimizing in this project, or nothing. It changes nothing, and nobody needs to do it.
pub async fn advice(db: &Db, modules: &[Migrations]) -> Result<Vec<Advice>, MigrationError> {
    let mut all = vec![];
    let own = || modules.iter().filter(|m| !m.module.starts_with("stroma."));
    for p in places(db, modules).await?.iter().filter(|p| own().any(|m| m.module == p.module)) {
        // Genesis is one, and so is each group: what counts is how many parts a new database runs...
        let (parts, total): (usize, usize) = (p.all.len(), p.all.iter().map(|s| s.of).sum());
        let loose: Vec<&str> = p.all.iter().filter(|s| s.piece == Piece::One).map(|s| s.from.as_str()).collect();
        if parts < MANY {
            continue;
        }
        let module = if own().count() > 1 { format!(" --module {}", p.module) } else { String::new() };
        let in_code = modules.iter().any(|m| m.module == p.module && m.in_code());
        let first = if in_code { format!("stroma optimize files{module}, y después ") } else { String::new() };
        all.push(Advice {
            what: format!("Una base nueva corre {parts} migraciones de {}, una por una. {} están sueltas: {}.", p.module, loose.len(), ends(&loose)),
            gain: format!("Correría 1 en lugar de {parts}, y las tablas de hoy se leerían en un archivo. Las {total} originales se conservan."),
            how: format!("{first}stroma optimize genesis{module}"),
        });
    }
    for slow in review(db).await? {
        let (what, how) = slow.split_once(" Agrega ").unwrap_or((&slow, "un índice"));
        all.push(Advice { what: what.into(), gain: "Cada consulta leería solo sus filas.".into(), how: format!("una migración con {how}") });
    }
    Ok(all)
}
