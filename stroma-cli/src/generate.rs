//! What each command writes. Every function returns what to tell the person.

use std::fs;
use std::path::Path;

use crate::upgrade;

/// Claude reads this file and the others read AGENTS.md. One points to the other, so they never say different things.
const CLAUDE: &str = "@AGENTS.md\n";
/// The templates are written with it, so the first `cargo fmt` changes nothing.
const STYLE: &str = include_str!("../../rustfmt.toml");

/// The templates are real packages, compiled and tested with the others.
const FILES: [(&str, &str); 12] = [
    ("Cargo.toml", include_str!("../plantilla/Cargo.toml")),
    ("src/lib.rs", include_str!("../plantilla/src/lib.rs")),
    ("src/main.rs", include_str!("../plantilla/src/main.rs")),
    ("src/ajustes.rs", include_str!("../plantilla/src/ajustes.rs")),
    ("src/notas.rs", include_str!("../plantilla/src/notas.rs")),
    ("src/paginas.rs", include_str!("../plantilla/src/paginas.rs")),
    ("tests/plantilla.rs", include_str!("../plantilla/tests/plantilla.rs")),
    ("AGENTS.md", include_str!("../plantilla/agents.md")),
    ("CLAUDE.md", CLAUDE),
    ("rustfmt.toml", STYLE),
    (".env.example", include_str!("../plantilla/env.example")),
    (".gitignore", include_str!("../plantilla/gitignore.txt")),
];
/// The shop that shows every piece at work.
const DEMO: [(&str, &str); 17] = [
    ("Cargo.toml", include_str!("../demo/Cargo.toml")),
    ("src/lib.rs", include_str!("../demo/src/lib.rs")),
    ("src/main.rs", include_str!("../demo/src/main.rs")),
    ("src/ajustes.rs", include_str!("../demo/src/ajustes.rs")),
    ("src/tienda.rs", include_str!("../demo/src/tienda.rs")),
    ("src/sala.rs", include_str!("../demo/src/sala.rs")),
    ("src/cuenta.rs", include_str!("../demo/src/cuenta.rs")),
    ("src/medir.rs", include_str!("../demo/src/medir.rs")),
    ("src/paginas.rs", include_str!("../demo/src/paginas.rs")),
    ("src/demo.css", include_str!("../demo/src/demo.css")),
    ("src/demo.js", include_str!("../demo/src/demo.js")),
    ("tests/tienda_demo.rs", include_str!("../demo/tests/tienda_demo.rs")),
    ("AGENTS.md", include_str!("../demo/agents.md")),
    ("CLAUDE.md", CLAUDE),
    ("rustfmt.toml", STYLE),
    (".env.example", include_str!("../demo/env.example")),
    (".gitignore", include_str!("../demo/gitignore.txt")),
];
/// The rules that agents follow when they build pages, one file for each subject. The guide is the only copy that we write.
const RULES: [(&str, &str); 4] = [
    ("interfaz", include_str!("../../docs/interfaz.md")),
    ("accesibilidad", include_str!("../../docs/accesibilidad.md")),
    ("nativo", include_str!("../../docs/nativo.md")),
    ("encontrar", include_str!("../../docs/encontrar.md")),
];
/// What the project decides, which wins over the rules.
const OWN_RULES: &str = include_str!("../reglas/proyecto.md");
const AGENT: &str = include_str!("../agente/src/ayudante.rs");

/// How the new project compiles. A package inside a workspace cannot say it, so the templates do not have it.
const PROFILES: &str = r#"
[profile.dev]
debug = "line-tables-only"

# Sin esto, las bibliotecas ocupan el doble en `target`.
[profile.dev.package."*"]
debug = false

[profile.release]
lto = "thin"
codegen-units = 1
"#;

pub type Said = Result<String, String>;

/// A name that works for a package, a table and a file.
fn check(name: &str) -> Result<(), String> {
    let good = name.len() <= 40
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if good { Ok(()) } else { Err(format!("`{name}` no sirve de nombre: usa minúsculas sin acentos, números y _.")) }
}

/// `citas-muestra` as `citas_muestra`: people write the hyphen, and Rust does not take it.
pub fn tidy(name: &str) -> String {
    name.replace('-', "_")
}

/// `citas_muestra` as `Citas muestra`, for people.
fn title(name: &str) -> String {
    let words = name.replace('_', " ");
    let words = words.trim();
    format!("{}{}", words[..1].to_uppercase(), &words[1..])
}

/// `linea_de_pago` as `LineaDePago`.
fn camel(name: &str) -> String {
    name.split('_').filter(|p| !p.is_empty()).map(|p| format!("{}{}", p[..1].to_uppercase(), &p[1..])).collect()
}

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    let up = path.parent().map_or(Ok(()), fs::create_dir_all);
    up.and_then(|()| fs::write(path, text)).map_err(|e| format!("No pude escribir {}: {e}", path.display()))
}

/// What a new project starts with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Copy {
    /// Accounts and one example module.
    Clean,
    /// The shop.
    Demo,
}

/// How the first account of a new project is created.
#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
pub enum First {
    /// Con un token que solo tú conoces
    Token,
    /// La primera persona que entra desde esta misma máquina
    Open,
}

/// Where a new project keeps its data.
#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
pub enum Base {
    /// PostgreSQL, el principal: tú pones su dirección en .env
    Postgres,
    /// SQLite: un archivo en la carpeta, sin instalar nada
    Sqlite,
}

/// What a person answered to «postgres o sqlite».
pub fn base(said: &str) -> Option<Base> {
    match said.trim().to_lowercase().as_str() {
        "" | "1" | "postgres" | "postgresql" | "p" => Some(Base::Postgres),
        "2" | "sqlite" | "s" => Some(Base::Sqlite),
        _ => None,
    }
}

/// What a new project is made of.
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    pub copy: Copy,
    pub base: Base,
    pub first: First,
}

/// What a person answered to «token o abierto».
pub fn first(said: &str) -> Option<First> {
    match said.trim().to_lowercase().as_str() {
        "" | "1" | "token" | "t" => Some(First::Token),
        "2" | "abierto" | "a" => Some(First::Open),
        _ => None,
    }
}

/// The settings of this machine, with a token of its own when it needs one.
fn settings(example: &str, r: Recipe) -> String {
    let example = match (r.base, example.split_once("\n# Sin PostgreSQL: ")) {
        // The first line is the one of PostgreSQL, and it stays as a comment...
        (Base::Sqlite, Some((postgres, rest))) => {
            let (lite, rest) = rest.split_once('\n').unwrap_or((rest, ""));
            format!("{lite}\n# Con PostgreSQL: {postgres}\n{rest}")
        }
        _ => example.to_string(),
    };
    match r.first {
        First::Token => example.replace("# TOKEN_INICIO=", &format!("TOKEN_INICIO={:032x}", rand::random::<u128>())),
        First::Open => example.replace("PRIMER_ACCESO=token", "PRIMER_ACCESO=abierto"),
    }
}

/// Where new projects get Stroma from: `repository` in the root `Cargo.toml`.
pub const REPO: &str = env!("CARGO_PKG_REPOSITORY");

/// What a person answered to «limpia o demo». `None` is an answer that says neither.
pub fn answer(said: &str) -> Option<Copy> {
    match said.trim().to_lowercase().as_str() {
        "" | "1" | "limpia" | "l" => Some(Copy::Clean),
        "2" | "demo" | "d" => Some(Copy::Demo),
        _ => None,
    }
}

/// Whether `name` can be a new project here. It is asked before the question, so nobody answers for nothing.
pub fn free(here: &Path, name: &str) -> Result<(), String> {
    check(name)?;
    if ["stroma", "test", "core", "std"].contains(&name) {
        return Err(format!("`{name}` ya es el nombre de otro paquete."));
    }
    if here.join(name).exists() {
        return Err(format!("Ya existe algo llamado {name} en esta carpeta."));
    }
    Ok(())
}

/// Creates the project `name` in a folder with that name.
pub fn project(here: &Path, name: &str, path: Option<&Path>, r: Recipe) -> Said {
    free(here, name)?;
    let to = here.join(name);
    let stroma = match path {
        Some(p) => {
            let p = p.canonicalize().map_err(|e| format!("No encuentro {}: {e}", p.display()))?;
            format!("path = {:?}", p.display().to_string())
        }
        None => upgrade::source(),
    };
    let (files, was): (&[(&str, &str)], _) = match r.copy {
        Copy::Clean => (&FILES, "plantilla"),
        Copy::Demo => (&DEMO, "tienda_demo"),
    };
    for (file, text) in files {
        let text = text.replace(r#"NOMBRE: &str = "plantilla""#, &format!("NOMBRE: &str = {:?}", title(name)));
        let text = text.replace(r#"path = "../../stroma""#, &stroma).replace(was, name);
        if *file == ".env.example" {
            let own = to.join(".env");
            write(&own, &settings(&text, r))?;
            #[cfg(unix)]
            let _ = fs::set_permissions(&own, std::os::unix::fs::PermissionsExt::from_mode(0o600));
        }
        write(&to.join(file.replace(was, name)), &if *file == "Cargo.toml" { text + PROFILES } else { text })?;
    }
    for (subject, text) in RULES {
        write(&to.join(format!("reglas/base/{subject}.md")), &stamped(text))?;
    }
    write(&to.join("reglas/proyecto.md"), &OWN_RULES.replace("plantilla", name))?;
    let key = if r.first == First::Token { " Te pedirá el TOKEN_INICIO que está en .env." } else { "" };
    let base = if r.base == Base::Postgres { "\n  # en .env, pon en BASE_URL la dirección de tu PostgreSQL" } else { "" };
    let panel = if cfg!(all(feature = "panel", unix)) {
        "\n\nSi prefieres botones, `stroma panel` lo enciende, lo vigila y lo publica desde el navegador."
    } else {
        ""
    };
    Ok(format!(
        r#"Listo: {name}/

  cd {name}
  cargo test{base}
  cargo run -- db migrate
  cargo run -- serve

Con el programa encendido, abre http://localhost:8080/setup y crea tu cuenta.{key}{panel}"#
    ))
}

const STAMP: &str = "<!-- stroma rules ";

/// Tells whether a text is the one we wrote, whatever the line endings (FNV-1a).
fn print(text: &str) -> String {
    let hash = text.trim().bytes().filter(|b| *b != b'\r').fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

/// The rules with their print on the first line, so that later we know whether the person changed them.
fn stamped(rules: &str) -> String {
    format!("{STAMP}{} -->\n{}\n", print(rules), rules.trim())
}

/// Brings the rules of this version to the project. What the person changed is never overwritten.
pub fn rules(here: &Path) -> Said {
    renew(here, &RULES)
}

fn renew(here: &Path, rules: &[(&str, &str)]) -> Said {
    if !fs::read_to_string(here.join("Cargo.toml")).unwrap_or_default().contains("stroma") {
        return Err("Aquí no hay un proyecto de Stroma. Entra a su carpeta.".into());
    }
    let read = |file: &str| match fs::read_to_string(here.join(file)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("No pude leer {file}: {e}")),
    };
    let mut said = vec![];
    for (subject, text) in rules {
        let (base, new) = (format!("reglas/base/{subject}.md"), format!("reglas/nuevas/{subject}.md"));
        let old = read(&base)?;
        let (first, body) = old.as_deref().map_or(("", ""), |o| o.split_once('\n').unwrap_or((o, "")));
        let from = first.trim().strip_prefix(STAMP).and_then(|s| s.strip_suffix(" -->")).unwrap_or("");
        if from == print(text) {
            said.push(format!("{base} ya parte de esta versión."));
        } else if old.is_none() || from == print(body) {
            write(&here.join(&base), &stamped(text))?;
            said.push(format!("Listo: {base}, con las reglas de esta versión."));
        } else {
            write(&here.join(&new), &stamped(text))?;
            said.push(format!("Cambiaste {base}, así que no lo toqué. La de esta versión está en {new}: pasa a la tuya lo que te sirva, con su primera línea, y borra la nueva."));
        }
    }
    let own = "reglas/proyecto.md";
    if read(own)?.is_none() {
        write(&here.join(own), &OWN_RULES.replace("plantilla", "este proyecto"))?;
        said.push(format!("Listo: {own}, para lo que decidas tú."));
    }
    if !read("AGENTS.md")?.unwrap_or_default().contains(own) {
        said.push(format!("\nAgrega esto a AGENTS.md, o tu agente no las leerá:\n\n    Antes de tocar una página, un texto o un estilo, lee `reglas/base/` y `{own}`. Manda el segundo."));
    }
    Ok(said.join("\n"))
}

/// The folder has to be a project, and the file must not exist yet.
fn fresh(here: &Path, name: &str) -> Result<String, String> {
    check(name)?;
    let manifest = fs::read_to_string(here.join("Cargo.toml")).unwrap_or_default();
    if !manifest.contains("stroma") || !here.join("src/lib.rs").exists() {
        return Err("Aquí no hay un proyecto de Stroma. Entra a su carpeta.".into());
    }
    if here.join(format!("src/{name}.rs")).exists() {
        return Err(format!("Ya existe src/{name}.rs."));
    }
    Ok(manifest)
}

/// The `lib.rs` of a project with the module `name` in its three places, or `None` when the file no longer looks like ours.
fn mount(lib: &str, name: &str) -> Option<String> {
    let mut out = lib.to_string();
    let after = |s: &str, start: &str, mark: &str| -> Option<usize> { s.find(start).and_then(|i| s[i..].find(mark).map(|j| i + j + mark.len())) };
    let last = out.rfind("\npub mod ")? + 1;
    let line = last + out[last..].find('\n')?;
    out.insert_str(line, &format!("\npub mod {name};"));

    let app = after(&out, "pub fn app(", "{")?;
    let head = &out[out.find("pub fn app(")?..app];
    let (db, accounts) = match head {
        h if h.contains("db: &Db") && h.contains("cuentas: &Accounts") => ("db", "cuentas"),
        h if h.contains("p: &Piezas") => ("&p.db", "p.cuentas"),
        _ => return None,
    };
    let docs = app + out[app..].find(".docs()")?;
    let one = format!(".mount(\"/{name}\", {name}::{}::new({db}).guard({accounts}.door().needs(\"{name}\")))\n        ", camel(name));
    out.insert_str(docs, &one);

    // A list may end with a comma or not...
    let add = |out: &mut String, from: usize, what: &str| -> Option<()> {
        let end = from + out[from..].find(']')?;
        let filled = out[from..end].trim_end();
        let (at, comma) = (from + filled.len(), if filled.is_empty() || filled.ends_with(',') { "" } else { ", " });
        out.insert_str(at, &format!("{comma}{what}"));
        Some(())
    };
    let from = after(&out, "pub fn tablas()", "vec![")?;
    add(&mut out, from, &format!("{name}::tablas()"))?;
    let from = after(&out, "pub fn reglas(", ".role(PRIMERO, &[")?;
    add(&mut out, from, &format!("\"{name}\""))?;
    Some(out)
}

/// Adds a module to the project and mounts it. When `lib.rs` changed too much to do it well, it does not touch it and says what to add.
pub fn module(here: &Path, name: &str, one: &str) -> Said {
    fresh(here, name)?;
    check(one)?;
    let text = FILES.iter().find(|f| f.0 == "src/notas.rs").map_or("", |f| f.1);
    let body = text.replace("Notas", &camel(name)).replace("Nota", &camel(one)).replace("notas", name);
    write(&here.join(format!("src/{name}.rs")), &body)?;
    let lib = here.join("src/lib.rs");
    if let Some(new) = fs::read_to_string(&lib).ok().and_then(|l| mount(&l, name)) {
        write(&lib, &new)?;
        return Ok(format!(
            r#"Listo: src/{name}.rs, montado en /{name} desde src/lib.rs.

Solo el papel `desarrollador` puede usarlo. En `reglas`, agrega "{name}" a los demás que lo necesiten.
Luego crea su tabla con `cargo run -- db migrate`."#
        ));
    }
    let service = camel(name);
    Ok(format!(
        r#"Listo: src/{name}.rs. Tu src/lib.rs cambió de forma, así que no lo toqué. Agrégale esto.

Arriba:

    pub mod {name};

En `tablas`:

    {name}::tablas()

En `app`, junto a los demás módulos:

    .mount("/{name}", {name}::{service}::new(db).guard(cuentas.door().needs("{name}")))

En `reglas`, agrega el permiso "{name}" a los papeles que lo usan."#
    ))
}

/// Adds an agent to the project. It does not edit your files: it says what to add.
pub fn agent(here: &Path, name: &str) -> Said {
    let manifest = fresh(here, name)?;
    write(&here.join(format!("src/{name}.rs")), &AGENT.replace("ayudante", name))?;
    let crate_name = manifest.lines().find_map(|l| l.strip_prefix("name = ")).map_or("", |n| n.trim().trim_matches('"')).replace('-', "_");
    let feature = if manifest.contains("\"ai\"") { String::new() } else { "En Cargo.toml, agrega `features = [\"ai\"]` a la línea de stroma.\n\n".into() };
    Ok(format!(
        r#"Listo: src/{name}.rs.

{feature}En src/lib.rs:

    pub mod {name};

En `Comando`, en src/main.rs:

    /// Mide si el agente acierta
    #[command(subcommand)]
    Evals(stroma::evals::Command),

Y su rama en `correr`:

    Comando::Evals(e) => {{
        let modelo = {crate_name}::{name}::modelo(command::env::<command::Secret>("ANTHROPIC_API_KEY")?.expose());
        e.run({crate_name}::{name}::casos(&modelo), &{crate_name}::{name}::{name}(&modelo, herramientas)).await?;
    }}

`herramientas` son las de tus módulos: `Notas::new(&db).tools()`. Las evals las usan de verdad, así que dales `Db::memory()`. Lee `stroma guide agentes`."#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_proyecto_un_modulo_y_un_agente() {
        let here = std::env::temp_dir().join(format!("stroma-cli-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        project(&here, "tienda", None, Recipe { copy: Copy::Clean, base: Base::Postgres, first: First::Token }).unwrap();
        assert!(project(&here, "tienda", None, Recipe { copy: Copy::Clean, base: Base::Postgres, first: First::Token }).unwrap_err().contains("Ya existe"));
        let t = here.join("tienda");
        let leer = |f: &str| fs::read_to_string(t.join(f)).unwrap();
        assert!(leer("Cargo.toml").contains(&format!("stroma = {{ git = {REPO:?}")));
        assert!(leer("src/main.rs").contains("use tienda::") && leer(".gitignore").contains(".env"));
        assert!(!leer("tests/tienda.rs").contains("plantilla") && leer("src/paginas.rs").contains(r#"NOMBRE: &str = "Tienda""#));

        // The token is of this project, and it is not in what git keeps...
        let own = leer(".env");
        let token = own.lines().find_map(|l| l.strip_prefix("TOKEN_INICIO=")).unwrap();
        assert!(token.len() == 32 && !leer(".env.example").contains(token) && own.contains("PRIMER_ACCESO=token"));

        assert!(module(&here, "facturas", "factura").is_err());
        assert!(module(&t, "lineas_de_pago", "linea_de_pago").unwrap().contains("montado en /lineas_de_pago"));
        let lib = leer("src/lib.rs");
        for parte in [
            "\npub mod lineas_de_pago;\n",
            r#".mount("/lineas_de_pago", lineas_de_pago::LineasDePago::new(db).guard(cuentas.door().needs("lineas_de_pago")))"#,
            "vec![auth::migrations(), notas::tablas(), lineas_de_pago::tablas()]",
            r#".role(PRIMERO, &[ACCOUNTS, "notas", "lineas_de_pago"]).role("miembro", &["notas"])"#,
        ] {
            assert!(lib.contains(parte), "{parte}\n{lib}");
        }
        // A file that is no longer ours stays as it is, and the person reads what to add...
        write(&t.join("src/lib.rs"), "pub mod notas;\n").unwrap();
        assert!(module(&t, "ventas", "venta").unwrap().contains("ventas::Ventas::new(db)") && leer("src/lib.rs") == "pub mod notas;\n");
        let m = leer("src/lineas_de_pago.rs");
        assert!(m.contains("struct LineaDePago") && m.contains("CREATE TABLE lineas_de_pago") && !m.to_lowercase().contains("nota"));
        assert!(agent(&t, "vendedor").unwrap().contains("features = [\"ai\"]") && leer("src/vendedor.rs").contains("pub fn vendedor("));
        fs::remove_file(t.join("src/vendedor.rs")).unwrap();
        assert!(agent(&t, "vendedor").unwrap().contains("tienda::vendedor::casos("));
        fs::remove_dir_all(&here).unwrap();
    }

    #[test]
    fn la_copia_con_demo_y_la_pregunta() {
        let here = std::env::temp_dir().join(format!("stroma-demo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        assert!(project(&here, "tazas", None, Recipe { copy: Copy::Demo, base: Base::Postgres, first: First::Open }).unwrap().contains("localhost:8080"));
        let leer = |f: &str| fs::read_to_string(here.join("tazas").join(f)).unwrap();
        assert!(leer(".env").contains("\nPRIMER_ACCESO=abierto\n# TOKEN_INICIO=") && leer(".env.example").contains("\nPRIMER_ACCESO=token\n"));
        assert!(module(&here.join("tazas"), "ventas", "venta").unwrap().contains("montado"));
        assert!(leer("src/lib.rs").contains("ventas::Ventas::new(&p.db).guard(p.cuentas.door()") && leer("Cargo.toml").contains("[profile.dev]"));
        assert!(leer("src/main.rs").contains("use tazas::") && !leer("tests/tazas.rs").contains("tienda_demo"));
        fs::remove_dir_all(&here).unwrap();
        // Nobody forgets a file of the demo...
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/src");
        for f in fs::read_dir(src).unwrap() {
            let f = format!("src/{}", f.unwrap().file_name().display());
            assert!(DEMO.iter().any(|d| d.0 == f), "falta {f} en DEMO");
        }
        assert_eq!([answer("\n"), answer("Demo\n"), answer("2"), answer("no sé")], [Some(Copy::Clean), Some(Copy::Demo), Some(Copy::Demo), None]);
        assert_eq!([first("\n"), first("Abierto\n"), first("no sé")], [Some(First::Token), Some(First::Open), None]);
    }

    #[test]
    fn las_reglas_respetan_lo_que_cambio_la_persona() {
        let here = std::env::temp_dir().join(format!("stroma-reglas-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        assert!(rules(&here).is_err());
        for (name, copy) in [("limpia", Copy::Clean), ("con_demo", Copy::Demo)] {
            project(&here, name, None, Recipe { copy, base: Base::Postgres, first: First::Token }).unwrap();
            let p = here.join(name);
            let leer = |f: &str| fs::read_to_string(p.join(f)).unwrap();
            assert!(leer("AGENTS.md").contains("reglas/proyecto.md") && leer("reglas/proyecto.md").contains(name));
            assert!(rules(&p).unwrap().contains("ya parte de"));

            // Nobody touched the old rules, so the new ones take their place, also with the line endings of Windows...
            fs::write(p.join("reglas/base/interfaz.md"), stamped("# Viejas\n\nUna regla").replace('\n', "\r\n")).unwrap();
            assert!(renew(&p, &[("interfaz", "# Nuevas")]).unwrap().contains("con las reglas") && leer("reglas/base/interfaz.md").ends_with("# Nuevas\n"));

            // The person changed them...
            let mia = leer("reglas/base/interfaz.md") + "Y una mía\n";
            fs::write(p.join("reglas/base/interfaz.md"), &mia).unwrap();
            assert!(renew(&p, &[("interfaz", "# Nuevas")]).unwrap().contains("ya parte de"));
            assert!(rules(&p).unwrap().contains("no lo toqué") && leer("reglas/base/interfaz.md") == mia);
            assert_eq!(leer("reglas/nuevas/interfaz.md"), stamped(RULES[0].1));
        }
        // A project from before the rules...
        let p = here.join("limpia");
        fs::remove_dir_all(p.join("reglas")).unwrap();
        fs::write(p.join("AGENTS.md"), "Lo mío").unwrap();
        assert!(rules(&p).unwrap().contains("Agrega esto a AGENTS.md") && p.join("reglas/proyecto.md").exists());
        fs::remove_dir_all(&here).unwrap();
    }

    #[test]
    fn sin_postgres_queda_listo_para_correr() {
        for files in [&FILES[..], &DEMO[..]] {
            let example = files.iter().find(|f| f.0 == ".env.example").unwrap().1;
            let r = Recipe { copy: Copy::Clean, base: Base::Sqlite, first: First::Open };
            let own = settings(example, r);
            let lines: Vec<&str> = own.lines().collect();
            assert!(lines[0].starts_with("BASE_URL=sqlite:") && lines[1].starts_with("# Con PostgreSQL: BASE_URL=postgres://"), "{own}");
            assert_eq!(lines.len(), example.lines().count());
            assert!(settings(example, Recipe { base: Base::Postgres, ..r }).starts_with("BASE_URL=postgres://"));
        }
        assert_eq!([base("\n"), base("SQLite\n"), base("no sé")], [Some(Base::Postgres), Some(Base::Sqlite), None]);
    }

    #[test]
    fn un_nombre_sirve_de_paquete_y_de_tabla() {
        assert_eq!((tidy("citas-muestra").as_str(), title("citas_muestra").as_str()), ("citas_muestra", "Citas muestra"));
        assert_eq!(camel("linea_de_pago"), "LineaDePago");
        for malo in ["", "Ventas", "año", "2x", "a-b", "../x"] {
            assert!(check(malo).is_err(), "{malo}");
        }
    }
}
