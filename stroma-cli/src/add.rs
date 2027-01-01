//! `stroma add r2`: turns on a piece that a project does not have at first. Its code is already written and tested, and only the
//! chosen one enters the program.

use std::fs;
use std::path::Path;

use crate::generate::{Said, write};

/// Something that can be turned on. To offer another one, add its row to `PIECES`.
pub struct Piece {
    /// What the person writes.
    pub name: &'static str,
    /// What it is, in one line.
    pub about: &'static str,
    /// Turns it on in the project of the folder.
    pub add: fn(&Path) -> Said,
}

/// Every piece, in the order in which the question shows them.
pub const PIECES: &[Piece] = &[
    Piece { name: "carpeta", about: "Guardar archivos en una carpeta de este servidor", add: |p| files(p, "carpeta") },
    Piece { name: "r2", about: "Guardar archivos en Cloudflare R2", add: |p| files(p, "r2") },
    Piece { name: "s3", about: "Guardar archivos en Amazon S3, o en otro servidor compatible", add: |p| files(p, "s3") },
    Piece { name: "respaldos", about: "Respaldos cifrados de la base, en una carpeta o en tu bucket", add: backups },
    Piece { name: "imagenes", about: "Varios tamaños de cada foto. No instala nada", add: images },
    Piece { name: "video", about: "Video para la web, con el FFmpeg del servidor", add: video },
    Piece { name: "preact", about: "Partes de una página con JavaScript, hechas con Preact. La que sugerimos", add: |p| islands(p, "preact") },
    Piece { name: "solid", about: "Lo mismo con Solid 2.0", add: |p| islands(p, "solid") },
    Piece { name: "404", about: "La página de una dirección que no existe, en un HTML tuyo", add: lost },
    Piece { name: "docker", about: "Instalarlo en un servidor con Docker: PostgreSQL, https, copias y regreso", add: docker },
    Piece { name: "ci", about: "Probar y compilar para Linux en GitHub Actions, y publicar. Sin Docker", add: ci },
];

/// What the question shows.
pub fn menu() -> String {
    PIECES.iter().enumerate().map(|(i, p)| format!("  {}  {:<10}{}\n", i + 1, p.name, p.about)).collect()
}

/// The piece that the person names, by its name or its number in the menu.
pub fn named(said: &str) -> Option<&'static Piece> {
    let said = said.trim().to_lowercase();
    PIECES.iter().enumerate().find(|(i, p)| p.name == said || (i + 1).to_string() == said).map(|(_, p)| p)
}

/// The part of `archivos.rs` that changes, and the variables of each place with what to say about them.
type Place = (&'static str, &'static str, &'static [(&'static str, &'static str)]);
const PLACES: [Place; 3] = [
    ("carpeta", "Files::folder(env::<String>(\"ARCHIVOS_CARPETA\")?)", &[]),
    (
        "r2",
        "Files::r2(R2 { account: env(\"R2_CUENTA\")?, bucket: env(\"R2_BUCKET\")?, key: env(\"R2_LLAVE\")?, secret: env(\"R2_SECRETO\")? })?",
        &[
            ("R2_CUENTA", "El ID de tu cuenta de Cloudflare. Si el bucket es de la jurisdicción europea, agrégale .eu"),
            ("R2_BUCKET", ""),
            ("R2_LLAVE", ""),
            ("R2_SECRETO", ""),
        ],
    ),
    (
        "s3",
        "Files::s3(S3 {\n        region: env(\"S3_REGION\")?,\n        bucket: env(\"S3_BUCKET\")?,\n        key: env(\"S3_LLAVE\")?,\n        secret: env(\"S3_SECRETO\")?,\n        endpoint: env(\"S3_ENDPOINT\").ok(),\n    })?",
        &[
            ("S3_REGION", "Como us-east-1"),
            ("S3_BUCKET", ""),
            ("S3_LLAVE", ""),
            ("S3_SECRETO", ""),
            ("S3_ENDPOINT", "Solo si no es Amazon, como http://localhost:9000"),
        ],
    ),
];
const MARK: &str = "// Lo escribió `stroma add ";

/// `src/archivos.rs` for a place.
fn module(place: &str, open: &str) -> String {
    let (uses, local) = if place == "carpeta" {
        ("Files".into(), "")
    } else {
        (
            format!("{{Files, {}}}", place.to_uppercase()),
            "    // En tu máquina: con esta variable van a una carpeta, y no hacen falta llaves.\n    if let Ok(carpeta) = env::<String>(\"ARCHIVOS_CARPETA\") {\n        return Ok(Files::folder(carpeta));\n    }\n",
        )
    };
    format!(
        "//! Dónde guarda archivos el proyecto.\n{MARK}{place}`. Si lo cambias, borra esta línea: así otro `add` no lo reemplaza.\n\nuse stroma::command::env;\nuse stroma::files::{uses};\n\n/// Abre el lugar. Pásalo a los módulos que guardan archivos.\npub fn archivos() -> Result<Files, Box<dyn std::error::Error + Send + Sync>> {{\n{local}    Ok({open})\n}}\n"
    )
}

/// The line of `stroma` in Cargo.toml with `on` among its features. A place takes the turn of the other places. `None` if it is not in one line.
fn features(manifest: &str, on: &str) -> Option<String> {
    let line = manifest.lines().find(|l| l.starts_with("stroma = {") && l.trim_end().ends_with('}'))?;
    let (head, mut list, tail) = match line.split_once("features = [") {
        Some((a, b)) => {
            let (inside, rest) = b.split_once(']')?;
            (a.to_string(), inside.split(',').map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect::<Vec<_>>(), rest.to_string())
        }
        None => (format!("{}, ", line.trim_end().strip_suffix('}')?.trim_end()), vec![], " }".into()),
    };
    let new = format!("\"{on}\"");
    let place = PLACES.iter().any(|p| p.0 == on);
    list.retain(|f| *f != new && !(place && PLACES.iter().any(|p| *f == format!("\"{}\"", p.0))));
    if on != "carpeta" {
        list.push(new);
    }
    let new =
        if list.is_empty() { format!("{}{tail}", head.trim_end().trim_end_matches(',')) } else { format!("{head}features = [{}]{tail}", list.join(", ")) };
    Some(manifest.replace(line, &new))
}

/// `main.rs` with the commands of a piece, `kind`, which `run` runs from `x`. `None` when it no longer looks like ours.
fn command(main: &str, name: &str, kind: &str, about: &str, run: &str) -> Option<String> {
    if main.contains(kind) {
        return Some(main.into());
    }
    let mut out = main.to_string();
    for (at, new) in [
        ("    /// Escribe todas las rutas\n    Routes,", &*format!("    /// {about}\n    #[command(subcommand)]\n    {name}({kind}),\n")),
        ("    let a = Ajustes::leer()?;", &*format!("    if let Comando::{name}(x) = c {{\n        return {run}.await;\n    }}\n")),
        ("Comando::Routes | Comando::Openapi => {}", ""),
    ] {
        let i = out.find(at)?;
        out.insert_str(i, new);
    }
    Some(out.replace("Comando::Routes | Comando::Openapi => {}", &format!("Comando::{name}(_) | Comando::Routes | Comando::Openapi => {{}}")))
}

/// What a piece reads of the project before it touches anything: its name and its Cargo.toml.
fn manifest(here: &Path) -> Result<(String, String), String> {
    let text = fs::read_to_string(here.join("Cargo.toml")).unwrap_or_default();
    let name = text.lines().find_map(|l| l.strip_prefix("name = ")).map(|n| n.trim().trim_matches('"').replace('-', "_"));
    match name {
        Some(n) if text.contains("stroma") && here.join("src/lib.rs").exists() => Ok((n, text)),
        _ => Err("Aquí no hay un proyecto de Stroma. Entra a su carpeta.".into()),
    }
}

/// Turns on a feature of `stroma`.
fn turn_on(here: &Path, on: &str, guide: &str) -> Result<(), String> {
    let (_, text) = manifest(here)?;
    let new = features(&text, on).ok_or(format!("La línea de stroma en Cargo.toml cambió de forma, así que no toqué nada. Lee `stroma guide {guide}`."))?;
    write(&here.join("Cargo.toml"), &new)
}

/// The page that Stroma shows by itself, as a file.
const LOST: &str = include_str!("404.html");

/// Gives the project its own page for an address that does not exist.
fn lost(here: &Path) -> Said {
    manifest(here)?;
    let file = here.join("src/404.html");
    if file.exists() {
        return Err("Ya existe src/404.html. Cámbialo ahí.".into());
    }
    write(&file, LOST)?;
    let lib = fs::read_to_string(here.join("src/lib.rs")).unwrap_or_default();
    let (start, line) = ("App::new(paginas::NOMBRE)\n", "        .not_found(include_str!(\"404.html\"))\n");
    if lib.contains(".not_found(") {
        return Ok("Listo: src/404.html. Tu src/lib.rs ya usa `not_found`, así que no lo toqué.".into());
    }
    if lib.matches(start).count() != 1 {
        return Ok(
            "Listo: src/404.html. Tu src/lib.rs cambió de forma, así que no lo toqué. Agrega a tu `App`:\n\n    .not_found(include_str!(\"404.html\"))".into()
        );
    }
    write(&here.join("src/lib.rs"), &lib.replace(start, &format!("{start}{line}")))?;
    Ok("Listo: src/404.html, con la página de Stroma para que la cambies. Ya la usa src/lib.rs.\n\nPara verla, enciende el programa y abre una dirección que no exista.".into())
}

/// What installs the project in a server. Everything is the project's own: nothing of this is in Stroma once written.
const DOCKER: [(&str, &str); 16] = [
    ("Dockerfile", include_str!("../docker/Dockerfile")),
    (".dockerignore", include_str!("../docker/dockerignore.txt")),
    ("instalacion/LEEME.md", include_str!("../docker/LEEME.md")),
    ("instalacion/Caddyfile", include_str!("../docker/Caddyfile")),
    ("instalacion/compose.yml", include_str!("../docker/compose.yml")),
    ("instalacion/compose.local.yml", include_str!("../docker/compose.local.yml")),
    ("instalacion/compose.internet.yml", include_str!("../docker/compose.internet.yml")),
    ("instalacion/compose.traefik.yml", include_str!("../docker/compose.traefik.yml")),
    ("instalacion/cifrar.sh", include_str!("../docker/cifrar.sh")),
    ("instalacion/construir.sh", include_str!("../docker/construir.sh")),
    ("instalacion/enviar.sh", include_str!("../docker/enviar.sh")),
    ("instalacion/poner.sh", include_str!("../docker/poner.sh")),
    ("instalacion/preparar.sh", include_str!("../docker/preparar.sh")),
    ("instalacion/respaldar.sh", include_str!("../docker/respaldar.sh")),
    ("instalacion/restaurar.sh", include_str!("../docker/restaurar.sh")),
    ("instalacion/roles.sh", include_str!("../docker/roles.sh")),
];

/// Leaves the parts between `#name#` and `#fin#` only when the project has that piece.
fn parts(text: &str, has: &[&str]) -> String {
    let (mut out, mut inside) = (String::new(), true);
    for line in text.lines() {
        match line.strip_prefix('#').and_then(|l| l.strip_suffix('#')) {
            Some("fin") => inside = true,
            Some(name) if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase()) => inside = has.contains(&name),
            _ if inside => {
                out.push_str(line);
                out.push('\n');
            }
            _ => {}
        }
    }
    out
}

/// `src/respaldos.rs`, in the bucket of the files of the project if it has one, or in a folder.
fn keeper(files: &str) -> String {
    let place = ["r2", "s3"].into_iter().find(|p| files.contains(&format!("{MARK}{p}`")));
    let (uses, open) = match place.and_then(|p| PLACES.iter().find(|x| x.0 == p)) {
        // A bucket of its own: the one of the files may be seen from outside...
        Some((name, open, _)) => {
            let up = name.to_uppercase();
            (format!("{{Files, {up}}}"), open.replace(&format!("\"{up}_BUCKET\""), "\"RESPALDOS_BUCKET\""))
        }
        None => ("Files".into(), "Files::folder(env_or(\"RESPALDOS_CARPETA\", \".\".to_string())?)".into()),
    };
    let env_or = if place.is_none() { ", env_or" } else { "" };
    format!(
        "//! Los respaldos cifrados de la base: con qué llave y en qué lugar.\n\nuse stroma::backup::Backups;\nuse stroma::command::{{env{env_or}}};\nuse stroma::files::{uses};\n\n/// Los abre. Cada uno queda en `respaldos/`, dentro de ese lugar.\npub fn respaldos() -> Result<Backups, Box<dyn std::error::Error + Send + Sync>> {{\n    let lugar = {open};\n    Ok(Backups::new(lugar, env(\"LLAVE_RESPALDOS\")?))\n}}\n"
    )
}

/// Gives the project the commands of its encrypted backups.
fn backups(here: &Path) -> Said {
    let read = |f: &str| fs::read_to_string(here.join(f)).unwrap_or_default();
    let (project, _) = manifest(here)?;
    if here.join("src/respaldos.rs").exists() {
        return Err("Ya existe src/respaldos.rs, así que no toqué nada. Cámbialo ahí.".into());
    }
    turn_on(here, "backup", "respaldos")?;
    let text = keeper(&read("src/archivos.rs"));
    write(&here.join("src/respaldos.rs"), &text)?;
    let lib = read("src/lib.rs");
    let i = lib.find("pub mod ").unwrap_or(lib.len());
    write(&here.join("src/lib.rs"), &format!("{}pub mod respaldos;\n{}", &lib[..i], &lib[i..]))?;
    let place = if text.contains("RESPALDOS_BUCKET") {
        "# Otro bucket, que nadie vea desde fuera. La misma llave tiene que poder leer, escribir y listar en él.\n# RESPALDOS_BUCKET=\n"
    } else {
        "# En qué carpeta queda la de `respaldos/`. Si no dices, en esta.\n# RESPALDOS_CARPETA=\n"
    };
    let env = format!(
        "{}# Con la que se cifran los respaldos. La da `stroma backups key`. Guárdala también fuera del servidor.\n# LLAVE_RESPALDOS=\n{place}",
        read(".env.example")
    );
    write(&here.join(".env.example"), &env)?;
    let ignored = read(".gitignore");
    if !ignored.lines().any(|l| l == "/respaldos/") {
        write(&here.join(".gitignore"), &format!("{}\n/respaldos/\n", ignored.trim_end()))?;
    }
    let run = format!("x.run({project}::respaldos::respaldos)");
    let next = match command(&read("src/main.rs"), "Backups", "command::Backups", "Los respaldos cifrados de la base", &run) {
        Some(m) => {
            write(&here.join("src/main.rs"), &m)?;
            "Haz una llave y ponla en .env, en LLAVE_RESPALDOS:\n\n  stroma backups key"
        }
        None => "Tu src/main.rs cambió de forma, así que no lo toqué. Lee `stroma guide respaldos` para agregarle sus comandos.",
    };
    Ok(format!(
        "Listo: src/respaldos.rs dice dónde quedan.\n\n{next}\n\nCómo hacer uno, restaurarlo y programarlo: stroma guide respaldos\n\nAviso: para compilar, el cifrado usa una biblioteca abandonada, basic-toml. No se le conoce ninguna falla y no queda en tu programa. La guía dice más."
    ))
}

/// Writes how to build, install, update, back up and go back.
fn docker(here: &Path) -> Said {
    let (name, cargo) = manifest(here)?;
    if let Some((file, _)) = DOCKER.iter().find(|(f, _)| here.join(f).exists()) {
        return Err(format!("Ya existe {file}. No toqué nada: cámbialo ahí, o muévelo y vuelve a correr esto."));
    }
    let read = |f: &str| fs::read_to_string(here.join(f)).unwrap_or_default();
    let mut has = vec![];
    if here.join("islas/package.json").exists() {
        has.push("islas");
    }
    if cargo.lines().any(|l| l.starts_with("stroma = ") && l.contains("\"video\"")) {
        has.push("video");
    }
    if read("src/archivos.rs").contains(&format!("{MARK}carpeta`")) {
        has.push("archivos");
    }
    for (file, text) in DOCKER {
        write(&here.join(file), &parts(text, &has).replace("__NOMBRE__", &name))?;
        #[cfg(unix)]
        if file.ends_with(".sh") {
            fs::set_permissions(here.join(file), std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| format!("{file}: {e}"))?;
        }
    }
    let ignored = read(".gitignore");
    let new: Vec<&str> = ["/vendor/", "/instalacion/*.env", "/instalacion/respaldos/"].into_iter().filter(|n| !ignored.lines().any(|l| l == *n)).collect();
    write(&here.join(".gitignore"), &format!("{}\n{}\n", ignored.trim_end(), new.join("\n")))?;
    let proxies = if ["src/ajustes.rs", "src/main.rs"].iter().any(|f| read(f).contains("PROXIES")) {
        ""
    } else {
        "\n\nTu programa no lee PROXIES, así que vería a todos con la misma dirección. Agrega a tus ajustes `env_or(\"PROXIES\", 0)?` y dáselo a `App::proxies`."
    };
    Ok(format!(
        "Listo: Dockerfile e instalacion/, con PostgreSQL, https y copias.\n\nPruébalo aquí:\n\n  instalacion/construir.sh\n  cd instalacion && ./preparar.sh && docker compose up -d\n\nCómo llevarlo a un servidor: instalacion/LEEME.md. Si luego activas islas, video o una carpeta de archivos, lee `stroma guide instalar`.{proxies}"
    ))
}

/// Writes the workflow that tests, builds for Linux and publishes.
fn ci(here: &Path) -> Said {
    let (_, cargo) = manifest(here)?;
    // As Cargo writes it, which is how `stroma build` names the file...
    let name = cargo.lines().find_map(|l| l.strip_prefix("name = ")).unwrap_or_default().trim().trim_matches('"').to_string();
    let file = ".github/workflows/linux.yml";
    if here.join(file).exists() {
        return Err(format!("Ya existe {file}. Cámbialo ahí."));
    }
    write(&here.join(file), &include_str!("../ci/linux.yml").replace("__NOMBRE__", &name))?;
    Ok(format!(
        "Listo: {file}. Con cada cambio corre las pruebas y deja el programa para Linux, sin Docker.\n\nPara que también publique, sus primeras líneas dicen qué poner en GitHub.\n\nCómo funciona: stroma guide linux"
    ))
}

fn images(here: &Path) -> Said {
    turn_on(here, "images", "imagenes")?;
    Ok("Listo: ya puedes usar stroma::images cuando llegue una foto.\n\nCómo guardar los tamaños y mostrarlos: stroma guide imagenes".into())
}

fn video(here: &Path) -> Said {
    turn_on(here, "video", "video")?;
    let main = fs::read_to_string(here.join("src/main.rs")).unwrap_or_default();
    let next = match command(&main, "Video", "stroma::video::Command", "El FFmpeg de esta máquina", "x.run()") {
        Some(m) => {
            write(&here.join("src/main.rs"), &m)?;
            "Para saber si esta máquina tiene FFmpeg: stroma video check\nSi falta: stroma video install, que pregunta antes"
        }
        None => "Tu src/main.rs cambió de forma, así que no lo toqué. Lee `stroma guide video` para agregarle sus comandos.",
    };
    Ok(format!("Listo: ya puedes convertir video con stroma::video.\n\n{next}\nCómo convertir: stroma guide video"))
}

/// What each library starts with: its package.json, the exact versions that we tried, and one island.
const LIBRARIES: [(&str, [(&str, &str); 4]); 2] = [
    (
        "preact",
        [
            ("package.json", include_str!("../islas/preact/package.json")),
            ("package-lock.json", include_str!("../islas/preact/package-lock.json")),
            ("Contador.tsx", include_str!("../islas/preact/Contador.tsx")),
            ("tsconfig.json", include_str!("../islas/preact/tsconfig.json")),
        ],
    ),
    (
        "solid",
        [
            ("package.json", include_str!("../islas/solid/package.json")),
            ("package-lock.json", include_str!("../islas/solid/package-lock.json")),
            ("Contador.tsx", include_str!("../islas/solid/Contador.tsx")),
            ("tsconfig.json", include_str!("../islas/solid/tsconfig.json")),
        ],
    ),
];
/// The list that only draws what changed. It comes with Preact, because Solid does it by itself.
const LIST: &str = include_str!("../islas/preact/lista.tsx");
/// Listens to a WebSocket route. It works with any library.
const LIVE: &str = include_str!("../islas/vivo.ts");
const BUILD: &str = include_str!("../islas/vite.config.js");
/// The project opens its islands once, and any page can use them.
const ISLANDS: &str = r#"//! Las islas: las partes de una página que llevan JavaScript. Sus archivos están en `islas/`.

use std::sync::LazyLock;

use stroma::command::env_or;
use stroma::islands::Islands;

/// Lo que construyó `npm run build` en `islas/`. En el servidor, di en `ISLAS` dónde dejaste esa carpeta.
pub static ISLAS: LazyLock<Islands> = LazyLock::new(|| Islands::open(env_or("ISLAS", "islas/dist".to_string()).unwrap_or_default()));
"#;

/// The package.json `was` with what `more` asks for. `None` if it already has it.
fn join(was: &str, more: &str) -> Result<Option<String>, String> {
    let read = |t: &str| serde_json::from_str::<serde_json::Value>(t).map_err(|e| format!("No entiendo islas/package.json, así que no toqué nada: {e}"));
    let (mut all, more) = (read(was)?, read(more)?);
    let mut new = false;
    for part in ["dependencies", "devDependencies"] {
        for (name, version) in more[part].as_object().into_iter().flatten() {
            if all[part].get(name).is_none() {
                all[part][name] = version.clone();
                new = true;
            }
        }
    }
    Ok(if new { Some(format!("{all:#}\n")) } else { None })
}

/// Puts the folder of islands in the project, serves it, and lets the browser run its files.
fn islands(here: &Path, library: &str) -> Said {
    manifest(here)?;
    let to = here.join("islas");
    let (_, files) = LIBRARIES.iter().find(|l| l.0 == library).ok_or("No conozco esa biblioteca.")?;
    let has = fs::read_to_string(to.join("package.json")).ok();
    let second = match &has {
        Some(was) => match join(was, files[0].1)? {
            Some(both) => Some(both),
            None => return Ok(format!("Este proyecto ya tiene {library}. No cambié nada.")),
        },
        None => None,
    };
    // TypeScript takes every file as one of the usual library, unless the file says it...
    let pragma = |text: String| format!("/** @jsxImportSource {} */\n{text}", if library == "solid" { "@solidjs/web" } else { "preact" });
    turn_on(here, "islands", "islas")?;
    let (name, install) = if let Some(both) = &second {
        // The other library stays as the usual one, so nothing that is written changes...
        let name = format!("Contador{}{}", library[..1].to_uppercase(), &library[1..]);
        write(&to.join("package.json"), both)?;
        write(&to.join(format!("{name}.{library}.tsx")), &pragma(files[2].1.replace("function Contador(", &format!("function {name}("))))?;
        (name, "npm install")
    } else {
        write(&to.join("vite.config.js"), BUILD)?;
        for (name, text) in files {
            write(&to.join(name), text)?;
        }
        ("Contador".to_string(), "npm ci")
    };
    let read = |f: &str| fs::read_to_string(here.join(f)).unwrap_or_default();
    if library == "preact" {
        let list = if second.is_some() { "lista.preact.tsx" } else { "lista.tsx" };
        if !to.join(list).exists() {
            write(&to.join(list), &if second.is_some() { pragma(LIST.into()) } else { LIST.into() })?;
        }
        // Agents read these files before they write anything...
        for f in ["AGENTS.md", "CLAUDE.md"] {
            let text = read(f);
            if !text.is_empty() && !text.contains("islas/lista") {
                write(
                    &here.join(f),
                    &format!(
                        "{}\n\nAntes de escribir una isla, lee `stroma guide islas`: dice qué necesita una isla y qué no. En Preact, toda lista que cambie en pantalla usa `lista`, de `islas/{list}`: solo dibuja las filas que cambiaron. No uses `.map()` para eso. Si cambias un `#[data]` que usa una isla, corre `stroma types` y luego `npm run build` en `islas/`.\n",
                        text.trim_end()
                    ),
                )?;
            }
        }
    }
    if !to.join("vivo.ts").exists() {
        write(&to.join("vivo.ts"), LIVE)?;
    }
    let ignored = read(".gitignore");
    if !ignored.lines().any(|l| l == "/islas/dist/") {
        write(&here.join(".gitignore"), &format!("{}\n/islas/node_modules/\n/islas/dist/\n", ignored.trim_end()))?;
    }
    if !here.join("src/islas.rs").exists() {
        write(&here.join("src/islas.rs"), ISLANDS)?;
    }

    let mut left = vec![];
    let lib = read("src/lib.rs");
    let mount = "        .mount(\"/islas\", islas::ISLAS.clone())\n";
    match (lib.find("pub mod "), lib.contains("islas::ISLAS"), lib.matches("\n        .docs()\n").count()) {
        (_, true, _) => {}
        (Some(i), _, 1) => {
            let lib = format!("{}pub mod islas;\n{}", &lib[..i], &lib[i..]).replace("\n        .docs()\n", &format!("\n{mount}        .docs()\n"));
            write(&here.join("src/lib.rs"), &lib)?;
        }
        _ => left.push("En src/lib.rs agrega `pub mod islas;` y monta `.mount(\"/islas\", islas::ISLAS.clone())`."),
    }
    // A clean project lets the browser run nothing...
    let pages = read("src/paginas.rs");
    let closed = "default-src 'none'; style-src 'self'; img-src 'self'; form-action";
    if pages.contains(closed) {
        write(
            &here.join("src/paginas.rs"),
            &pages.replace(closed, "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self'; form-action"),
        )?;
    } else if !pages.contains("script-src 'self'") {
        left.push("En la cabecera content-security-policy de tus páginas agrega `script-src 'self'; connect-src 'self'`.");
    }
    let left = if left.is_empty() { String::new() } else { format!("\nNo reconocí todo tu código, así que falta esto:\n  {}\n", left.join("\n  ")) };
    let end = if second.is_some() { format!("{library}.tsx. Las que lleven .{library}.tsx usan {library}; las demás siguen igual.") } else { "tsx.".into() };
    Ok(format!(
        r#"Listo: islas/ tiene una de ejemplo, {name}.{end}
{left}
  cd islas && {install} && npm run build      # Node 22.12 o posterior. npm run dev construye con cada cambio

Ponla en una página de src/paginas.rs:

  use crate::islas::ISLAS;
  use stroma::islands::When;
  use stroma::serde_json::json;
  (ISLAS.show("{name}", &json!({{ "desde": 3 }}), When::Load, html! {{ p {{ "Van 3" }} }}))

Cuándo usar una, y cómo comparten datos: stroma guide islas"#
    ))
}

/// Connects the project with the place for its files, and disconnects the one that it had.
fn files(here: &Path, place: &str) -> Said {
    let read = |f: &str| fs::read_to_string(here.join(f)).unwrap_or_default();
    let (project, _) = manifest(here)?;
    let lib = read("src/lib.rs");
    let was = read("src/archivos.rs");
    if !was.is_empty() && !was.contains(MARK) {
        return Err("Ya existe src/archivos.rs y no lo escribí yo, así que no lo toqué. Lee `stroma guide archivos`.".into());
    }
    let (_, open, vars) = PLACES.iter().find(|p| p.0 == place).ok_or("No conozco ese lugar.")?;

    turn_on(here, place, "archivos")?;
    write(&here.join("src/archivos.rs"), &module(place, open))?;
    if !lib.contains("pub mod archivos;") {
        let i = lib.find("pub mod ").unwrap_or(lib.len());
        write(&here.join("src/lib.rs"), &format!("{}pub mod archivos;\n{}", &lib[..i], &lib[i..]))?;
    }
    let mut env = read(".env.example");
    if !env.contains("ARCHIVOS_CARPETA=") {
        env += "# Los archivos van a esta carpeta. Para usar un bucket, quita la línea.\nARCHIVOS_CARPETA=./archivos\n";
    }
    for (name, about) in *vars {
        if !env.contains(&format!("{name}=")) {
            env += &if about.is_empty() { format!("# {name}=\n") } else { format!("# {about}\n# {name}=\n") };
        }
    }
    write(&here.join(".env.example"), &env)?;
    let ignored = read(".gitignore");
    if !ignored.lines().any(|l| l == "/archivos/") {
        write(&here.join(".gitignore"), &format!("{}\n/archivos/\n", ignored.trim_end()))?;
    }
    let test = match command(&read("src/main.rs"), "Files", "command::Files", "El lugar de los archivos", &format!("x.run(&{project}::archivos::archivos()?)"))
    {
        Some(m) => {
            write(&here.join("src/main.rs"), &m)?;
            "Para saber si funciona: stroma files check"
        }
        None => "Tu src/main.rs cambió de forma, así que no lo toqué. Lee `stroma guide archivos` para agregarle `files check`.",
    };
    let names: Vec<&str> = vars.iter().map(|v| v.0).collect();
    let keys = if names.is_empty() { "ARCHIVOS_CARPETA".into() } else { format!("{} (o ARCHIVOS_CARPETA, en tu máquina)", names.join(", ")) };
    Ok(format!("Listo: src/archivos.rs abre el lugar con `archivos()?`.\n\nPon en .env: {keys}\n{test}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Copy, project};

    #[test]
    fn solo_queda_el_lugar_elegido() {
        let here = std::env::temp_dir().join(format!("stroma-add-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        assert!(files(&here, "r2").is_err() && images(&here).is_err() && video(&here).is_err());
        for (name, copy, before) in [("limpio", Copy::Clean, ""), ("conmcp", Copy::Demo, "\"mcp\", ")] {
            project(&here, name, None, crate::generate::Recipe { copy, base: crate::generate::Base::Postgres, first: crate::generate::First::Token }).unwrap();
            let t = here.join(name);
            let leer = |f: &str| fs::read_to_string(t.join(f)).unwrap();
            let antes = leer("Cargo.toml");
            for place in ["r2", "r2", "s3"] {
                assert!(files(&t, place).unwrap().contains("files check"));
                assert!(leer("Cargo.toml").contains(&format!("features = [{before}\"{place}\"] }}")), "{}", leer("Cargo.toml"));
                assert!(leer("src/archivos.rs").contains(&format!("Files::{place}(")));
            }
            files(&t, "carpeta").unwrap();
            assert_eq!(leer("Cargo.toml"), antes);
            assert_eq!((leer("src/lib.rs").matches("pub mod archivos;").count(), leer("src/main.rs").matches("Files(command::Files)").count()), (1, 1));
            assert!(leer(".env.example").matches("S3_BUCKET").count() == 1 && leer(".gitignore").contains("\n/archivos/\n"));
            // The other pieces stay when the place changes, and asking twice changes nothing...
            for _ in 0..2 {
                images(&t).unwrap();
                assert!(video(&t).unwrap().contains("video check"));
            }
            files(&t, "r2").unwrap();
            assert!(leer("Cargo.toml").contains(&format!("features = [{before}\"images\", \"video\", \"r2\"] }}")), "{}", leer("Cargo.toml"));
            assert_eq!(leer("src/main.rs").matches("Video(stroma::video::Command)").count(), 1);
            files(&t, "carpeta").unwrap();
            let antes = leer("Cargo.toml");
            // What the person changed is theirs...
            write(&t.join("src/archivos.rs"), "// mío\n").unwrap();
            assert!(files(&t, "r2").is_err() && leer("Cargo.toml") == antes);
        }
        // The backups go next to the files: in a bucket of their own if there is one...
        for (name, place, where_to) in [("conrespaldos", "", "RESPALDOS_CARPETA"), ("enbucket", "r2", "RESPALDOS_BUCKET")] {
            project(
                &here,
                name,
                None,
                crate::generate::Recipe { copy: Copy::Clean, base: crate::generate::Base::Postgres, first: crate::generate::First::Token },
            )
            .unwrap();
            let t = here.join(name);
            let leer = |f: &str| fs::read_to_string(t.join(f)).unwrap();
            if !place.is_empty() {
                files(&t, place).unwrap();
            }
            assert!(backups(&t).unwrap().contains("backups key"));
            assert!(leer("src/respaldos.rs").contains(where_to) && leer(".env.example").contains(where_to) && leer("Cargo.toml").contains("\"backup\""));
            assert!(leer("src/main.rs").contains(&format!("x.run({name}::respaldos::respaldos).await")) && leer("src/lib.rs").contains("pub mod respaldos;"));
            assert!(backups(&t).is_err());
        }
        // Islands enter both copies whole, and the second library lives next to the first...
        for (name, copy, library, other) in [("conpreact", Copy::Clean, "preact", "solid"), ("consolid", Copy::Demo, "solid", "preact")] {
            project(&here, name, None, crate::generate::Recipe { copy, base: crate::generate::Base::Postgres, first: crate::generate::First::Token }).unwrap();
            let t = here.join(name);
            let leer = |f: &str| fs::read_to_string(t.join(f)).unwrap();
            let said = islands(&t, library).unwrap();
            assert!(!said.contains("No reconocí"), "{said}");
            assert!(
                leer("Cargo.toml").contains("\"islands\"") && leer("islas/package.json").contains(library) && leer("islas/tsconfig.json").contains(library)
            );
            assert_eq!((leer("src/lib.rs").matches("pub mod islas;").count(), leer("src/lib.rs").matches("islas::ISLAS.clone()").count()), (1, 1));
            assert!(leer("src/paginas.rs").contains("script-src 'self'; connect-src 'self'") && leer(".gitignore").contains("\n/islas/dist/\n"));
            let antes = leer("islas/package.json");
            assert!(islands(&t, library).unwrap().contains("No cambié nada") && leer("islas/package.json") == antes);
            // Both live together, and what was written keeps its library...
            islands(&t, other).unwrap();
            let juntas = leer("islas/package.json");
            assert!(
                juntas.contains(&format!("\"islas\": \"{library}\"")) && juntas.contains("\"preact\": \"11") && juntas.contains("\"solid-js\": \"2"),
                "{juntas}"
            );
            assert_eq!(leer("src/lib.rs").matches("islas::ISLAS.clone()").count(), 1);
            let list = if library == "preact" { "islas/lista.tsx" } else { "islas/lista.preact.tsx" };
            assert!(
                leer("islas/vivo.ts").contains("export function vivo")
                    && leer(list).contains("export function lista")
                    && leer("AGENTS.md").matches(list).count() == 1
                    && leer("CLAUDE.md").contains(list)
            );
        }
        fs::remove_dir_all(&here).unwrap();
        assert!(named("R2\n").is_some_and(|p| p.name == "r2") && named("1").is_some_and(|p| p.name == "carpeta") && named("").is_none());
    }

    #[test]
    fn docker_lleva_solo_lo_que_usa_el_proyecto() {
        let here = std::env::temp_dir().join(format!("stroma-docker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        for (name, copy, full) in [("mi_tienda", Copy::Clean, false), ("otra", Copy::Demo, true)] {
            project(&here, name, None, crate::generate::Recipe { copy, base: crate::generate::Base::Postgres, first: crate::generate::First::Token }).unwrap();
            let t = here.join(name);
            if full {
                islands(&t, "preact").unwrap();
                video(&t).unwrap();
                files(&t, "carpeta").unwrap();
            }
            let said = docker(&t).unwrap();
            assert!(!said.contains("no lee PROXIES"), "{said}");
            let leer = |f: &str| fs::read_to_string(t.join(f)).unwrap();
            for (f, _) in DOCKER {
                let text = leer(f);
                assert!(!text.contains("__NOMBRE__") && !text.contains("#fin#") && !text.contains("#islas#"), "{f}");
                #[cfg(unix)]
                if f.ends_with(".sh") {
                    assert!(std::process::Command::new("bash").arg("-n").arg(t.join(f)).status().unwrap().success(), "{f}");
                }
            }
            assert_eq!(
                (leer("Dockerfile").contains("npm ci"), leer("Dockerfile").contains("ffmpeg"), leer("instalacion/compose.yml").contains("/archivos")),
                (full, full, full)
            );
            assert!(leer("instalacion/roles.sh").contains(&format!("CREATE ROLE {name}_web LOGIN")));
            // The keys never reach git nor the image, and what is written stays...
            assert!(leer(".gitignore").contains("\n/instalacion/*.env\n") && leer(".dockerignore").contains(".env*"));
            assert!(docker(&t).unwrap_err().contains("Ya existe"));
            ci(&t).unwrap();
            let flow = leer(".github/workflows/linux.yml");
            assert!(flow.contains(&format!("target/{name}-linux-x64.tar.gz")) && !flow.contains("__NOMBRE__"));
            assert!(ci(&t).unwrap_err().contains("Ya existe"));
        }
        fs::remove_dir_all(&here).unwrap();
    }

    #[test]
    fn la_404_es_un_archivo_del_proyecto() {
        let here = std::env::temp_dir().join(format!("stroma-404-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        for (name, copy) in [("limpio", Copy::Clean), ("condemo", Copy::Demo)] {
            project(&here, name, None, crate::generate::Recipe { copy, base: crate::generate::Base::Sqlite, first: crate::generate::First::Token }).unwrap();
            let t = here.join(name);
            assert!(lost(&t).unwrap().contains("Ya la usa"));
            assert!(fs::read_to_string(t.join("src/lib.rs")).unwrap().contains("App::new(paginas::NOMBRE)\n        .not_found(include_str!(\"404.html\"))\n"));
            // What the person changed stays...
            fs::write(t.join("src/404.html"), "mía").unwrap();
            assert!(lost(&t).is_err() && fs::read_to_string(t.join("src/404.html")).unwrap() == "mía");
        }
        fs::remove_dir_all(&here).unwrap();
    }

    /// The file starts as what a project shows without it.
    #[cfg(feature = "panel")]
    #[tokio::test]
    async fn el_archivo_es_la_pagina_de_stroma() {
        let r = stroma::page::error(&stroma::Problem::new(404, "Revisa que la dirección esté bien escrita."));
        let page = stroma::axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let bare = |s: &str| s.split_once("<html").unwrap().1.split_whitespace().collect::<String>();
        assert_eq!(bare(LOST), bare(std::str::from_utf8(&page).unwrap()));
    }
}
