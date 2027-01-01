//! `stroma upgrade`: which Stroma a project uses, and how it moves to the one of this command.

use std::fs;
use std::path::Path;

use crate::generate::{REPO, Said, rules, write};

/// What each version brought, the newest first.
const CHANGES: &str = include_str!("../../CHANGELOG.md");

/// Where a project takes Stroma from: the version of this command, or its commit if it was built between two versions.
pub fn source() -> String {
    match (env!("STROMA_TAG"), env!("STROMA_REV")) {
        ("", "") => format!("git = \"{REPO}\""),
        ("", rev) => format!("git = \"{REPO}\", rev = \"{rev}\""),
        (tag, _) => format!("git = \"{REPO}\", tag = \"{tag}\""),
    }
}

/// Moves the project of the folder to the version of this command. It touches Cargo.toml and the rules, never the code.
pub fn project(here: &Path) -> Said {
    let file = here.join("Cargo.toml");
    let was = fs::read_to_string(&file).unwrap_or_default();
    let (now, old) = moved(&was, &source())?;
    let new = changes(CHANGES, old.as_deref())?;
    if now == was {
        return Ok("Este proyecto ya usa la versión de este comando.\n\nPara subir a otra, instala primero su comando: stroma guide versiones".into());
    }
    // The rules go first: if they fail, the project still says the version that it had...
    let rules = rules(here)?;
    write(&file, &now)?;
    Ok(format!(
        "Listo: Cargo.toml ya pide {}.\n\n{rules}\n\nQué cambió:\n\n{new}\n\nSigue así:\n\n  cargo test\n  cargo run -- db migrate\n\nPara volver atrás, deshaz el cambio de Cargo.toml y Cargo.lock.",
        called()
    ))
}

fn called() -> &'static str {
    match (env!("STROMA_TAG"), env!("STROMA_REV")) {
        ("", "") => "lo último",
        ("", rev) => rev,
        (tag, _) => tag,
    }
}

/// The manifest with every package of Stroma taken from `source`, and the tag that it had.
fn moved(manifest: &str, source: &str) -> Result<(String, Option<String>), String> {
    let bad = "No encontré en Cargo.toml una línea como `stroma = { git = \"…\", tag = \"…\" }`, así que no toqué nada. Lee `stroma guide versiones`.";
    let (mut out, mut old, mut found) = (String::new(), None, false);
    for line in manifest.split_inclusive('\n') {
        if !line.split_once(" = {").is_some_and(|(name, _)| name == "stroma" || name.starts_with("stroma-")) {
            out += line;
            continue;
        }
        // The address may be an earlier one of Stroma, so any counts...
        let (head, rest) = line.split_once("git = \"").ok_or(bad)?;
        let (_, mut tail) = rest.split_once('"').ok_or(bad)?;
        for key in ["rev", "tag", "branch"] {
            if let Some((value, rest)) = tail.strip_prefix(&format!(", {key} = \"")).and_then(|t| t.split_once('"')) {
                if key == "tag" {
                    old = Some(value.to_string());
                }
                tail = rest;
                break;
            }
        }
        // Another one further on would leave two, and Cargo refuses that...
        if ["rev =", "tag =", "branch ="].iter().any(|k| tail.contains(k)) {
            return Err(bad.into());
        }
        found = true;
        out += &format!("{head}{source}{tail}");
    }
    if found { Ok((out, old)) } else { Err(bad.into()) }
}

/// What came after the version `old`. Without one, only the newest. It fails when `old` is newer than this command.
fn changes(all: &str, old: Option<&str>) -> Said {
    let mut out = vec![];
    for part in all.split("\n## ").skip(1) {
        let version = part.lines().next().unwrap_or_default().split_whitespace().next().unwrap_or_default();
        if old.is_some_and(|o| o.trim_start_matches('v') == version) {
            return Ok(out.join("\n\n"));
        }
        out.push(format!("## {}", part.trim_end()));
        if old.is_none() {
            break;
        }
    }
    match old {
        None => Ok(out.join("\n\n")),
        Some(o) => Err(format!(
            "El proyecto usa {o}, y este comando no la conoce: es de una versión anterior. No toqué nada.\n\nInstala el comando de la versión a la que quieres subir:\n\n  cargo install --locked --git {REPO} --tag {o} stroma-cli"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Copy, project as create};

    #[test]
    fn sube_solo_la_version() {
        let source = r#"git = "https://github.com/nimbomx/stroma-framework", tag = "v2""#;
        let antes = "[dependencies]\n# stroma = { git = \"https://github.com/nimbomx/stroma-framework\" }\nstroma = { git = \"https://github.com/nimbomx/stroma-framework\", tag = \"v1\", features = [\"mcp\"] }\nstroma-macros = { git = \"https://github.com/nimbomx/stroma-framework\", rev = \"abc\" }\nmaud = \"0.28\"\n";
        let (now, old) = moved(antes, source).unwrap();
        assert_eq!(old.as_deref(), Some("v1"));
        assert_eq!(now, antes.replace("tag = \"v1\"", "tag = \"v2\"").replace("rev = \"abc\"", "tag = \"v2\""));
        assert_eq!(moved(&now, source).unwrap(), (now.clone(), Some("v2".into())));
        for otro in [
            "stroma = { path = \"../stroma\" }\n",
            "[dependencies.stroma]\ngit = \"https://github.com/nimbomx/stroma-framework\"\ntag = \"v1\"\n",
            "stroma = { git = \"https://github.com/nimbomx/stroma-framework\", features = [], tag = \"v1\" }\n",
        ] {
            assert!(moved(otro, source).unwrap_err().contains("no toqué nada"), "{otro}");
        }
    }

    #[test]
    fn cuenta_lo_que_paso_desde_la_version_anterior() {
        let todo = "# Cambios\n\n## 3 (hoy)\n\ntres\n\n## 2\n\ndos\n\n## 1\n\nuno\n";
        assert_eq!(changes(todo, Some("v1")).unwrap(), "## 3 (hoy)\n\ntres\n\n## 2\n\ndos");
        assert_eq!(changes(todo, None).unwrap(), "## 3 (hoy)\n\ntres");
        assert_eq!(changes(todo, Some("v3")).unwrap(), "");
        assert!(changes(todo, Some("v4")).unwrap_err().contains("--tag v4"));
    }

    #[test]
    fn la_version_de_hoy_esta_en_los_cambios() {
        // What is not out yet comes before, without a number.
        let first = CHANGES.split("\n## ").skip(1).find(|part| !part.starts_with("Sin publicar")).unwrap();
        assert_eq!(first.lines().next(), Some(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn un_proyecto_recien_creado_ya_esta_al_dia() {
        let here = std::env::temp_dir().join(format!("stroma-upgrade-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        create(
            &here,
            "tienda",
            None,
            crate::generate::Recipe { copy: Copy::Demo, base: crate::generate::Base::Postgres, first: crate::generate::First::Token },
        )
        .unwrap();
        let t = here.join("tienda");
        assert!(project(&t).unwrap().contains("ya usa la versión"));
        let hoy = fs::read_to_string(t.join("Cargo.toml")).unwrap();
        write(&t.join("Cargo.toml"), &hoy.replace(&source(), &format!("git = \"{REPO}\", rev = \"abc\""))).unwrap();
        assert!(project(&t).unwrap().contains("cargo run -- db migrate"));
        assert_eq!(fs::read_to_string(t.join("Cargo.toml")).unwrap(), hoy);
        assert!(project(&here).is_err());
        fs::remove_dir_all(&here).unwrap();
    }
}
