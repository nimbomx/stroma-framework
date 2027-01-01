//! Las guías dicen lo mismo que el código: sus bloques, sus rutas y sus nombres existen, y cada archivo tiene una guía.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn raiz() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().into()
}
fn leer(ruta: &str) -> String {
    fs::read_to_string(raiz().join(ruta)).unwrap_or_else(|e| panic!("{ruta}: {e}"))
}
/// Las guías, el README y el skill: ruta y texto.
fn textos() -> Vec<(String, String)> {
    let mut todos: Vec<String> = archivos("docs").into_iter().filter(|f| f.ends_with(".md")).collect();
    todos.extend(["README.md", "README.en.md", "skills/stroma/SKILL.md"].map(String::from));
    todos.into_iter().map(|f| (f.clone(), leer(&f))).collect()
}
/// Una carpeta que no está no tiene archivos: lo que se publica no lleva todas.
fn archivos(carpeta: &str) -> Vec<String> {
    let mut todos = vec![];
    if !raiz().join(carpeta).exists() {
        return todos;
    }
    for e in fs::read_dir(raiz().join(carpeta)).unwrap_or_else(|e| panic!("{carpeta}: {e}")) {
        let e = e.unwrap();
        let ruta = format!("{carpeta}/{}", e.file_name().to_str().unwrap());
        if e.path().is_dir() { todos.extend(archivos(&ruta)) } else { todos.push(ruta) }
    }
    todos
}
fn junto(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// Lo que va entre acentos graves, fuera de los bloques.
fn citas(texto: &str) -> Vec<&str> {
    let fuera = texto.split("```").step_by(2);
    fuera.flat_map(|t| t.split('`').skip(1).step_by(2)).collect()
}

#[test]
fn los_bloques_salen_del_codigo() {
    let mut mal = vec![];
    for (guia, texto) in textos() {
        assert_eq!(texto.matches("```").count() % 2, 0, "{guia}: un bloque quedó abierto");
        for bloque in texto.split("```").skip(1).step_by(2) {
            let (titulo, codigo) = bloque.split_once('\n').unwrap();
            // Los de las islas también. `sh`, `json` y los demás no salen de un archivo...
            let Some(resto) = ["rust", "tsx"].iter().find_map(|l| titulo.strip_prefix(l)) else { continue };
            let ruta = resto.trim();
            if ruta.is_empty() || !junto(&leer(ruta)).contains(&junto(codigo)) {
                mal.push(format!("{guia}, de `{ruta}`:\n{codigo}"));
            }
        }
    }
    assert!(mal.is_empty(), "bloques que no están en el código:\n{}", mal.join("\n"));
}

/// Quien copia el comando de instalar se lleva la versión de estas guías.
#[test]
fn instalar_pide_esta_version() {
    let esta = concat!("--tag v", env!("CARGO_PKG_VERSION"));
    let mal: Vec<String> = textos()
        .iter()
        .flat_map(|(guia, texto)| texto.split("cargo install ").skip(1).map(move |t| (guia, t.split(['`', '\n']).next().unwrap())))
        .filter(|(_, orden)| orden.contains("stroma-cli") && !format!("{orden} ").contains(&format!("{esta} ")))
        .map(|(guia, orden)| format!("{guia}: {orden}"))
        .collect();
    assert!(mal.is_empty(), "sin `{esta}`:\n{}", mal.join("\n"));
}

#[test]
fn las_rutas_y_los_nombres_existen() {
    let codigo: String = ["stroma/src", "stroma-macros/src"].iter().flat_map(|c| archivos(c)).filter(|f| f.ends_with(".rs")).map(|f| leer(&f)).collect();
    let palabras: BTreeSet<&str> = codigo.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
    let mut mal = vec![];
    for (guia, texto) in textos() {
        let carpeta = Path::new(&guia).parent().unwrap().to_path_buf();
        for c in citas(&texto) {
            let es_ruta = c.contains('/') && !c.contains([' ', '{', ':', '*']) && [".rs", ".md", ".css", ".toml"].iter().any(|e| c.ends_with(e));
            if es_ruta && !raiz().join(c).exists() && !c.starts_with("/api") && !c.starts_with("reglas/") {
                mal.push(format!("{guia}: no existe `{c}`"));
            }
            // `Queue::sql(&db)`, `db.now()` y `App::max_body`...
            let ultimo = c.split('(').next().unwrap().rsplit("::").next().unwrap();
            let nombre = c.contains("::") && ultimo.chars().all(|c| c.is_alphanumeric() || c == '_') && !c.contains("spawn_blocking") && !c.contains("::<");
            if nombre && !ultimo.is_empty() && !palabras.contains(ultimo) {
                mal.push(format!("{guia}: `{c}` no está en el código"));
            }
        }
        for enlace in texto.split("](").skip(1).map(|t| t.split(')').next().unwrap()) {
            if !enlace.starts_with("http") && !raiz().join(&carpeta).join(enlace).exists() {
                mal.push(format!("{guia}: el enlace {enlace} no lleva a nada"));
            }
        }
    }
    assert!(mal.is_empty(), "{}", mal.join("\n"));
}

#[test]
fn cada_guia_esta_en_la_lista_y_cada_archivo_tiene_guia() {
    let lista = leer("docs/guias.tsv");
    let filas: Vec<Vec<&str>> = lista.lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').collect()).collect();
    let nombres: BTreeSet<String> = filas.iter().map(|f| format!("docs/{}.md", f[0])).collect();
    let hay: BTreeSet<String> = archivos("docs").into_iter().filter(|f| f.ends_with(".md") && !f.starts_with("docs/en/")).collect();
    assert_eq!(nombres, hay);

    let cubre: Vec<&str> = filas.iter().flat_map(|f| f[2].split(',')).collect();
    for c in &cubre {
        assert!(raiz().join(c).exists(), "guias.tsv nombra `{c}`, que no existe");
    }
    let sin: Vec<String> = ["stroma/src", "stroma-macros/src", "stroma-cli/src", "ejemplos/src"]
        .iter()
        .flat_map(|c| archivos(c))
        .filter(|f| !cubre.iter().any(|c| f == c || f.starts_with(&format!("{c}/"))))
        .collect();
    assert!(sin.is_empty(), "sin guía: {sin:?}");

    let skill = leer("skills/stroma/SKILL.md");
    let cortas: String = nombres.iter().filter(|n| !n.starts_with("docs/a-fondo/")).map(|n| leer(n)).collect();
    for n in &nombres {
        // A las guías a fondo se llega desde una corta, así la tabla del skill no crece...
        match n.strip_prefix("docs/a-fondo/") {
            Some(honda) => {
                assert!(cortas.contains(&format!("](a-fondo/{honda})")), "ninguna guía de docs/ enlaza a {n}");
                let texto = leer(n);
                let titulos = texto.split("```").step_by(2).flat_map(|t| t.split("\n## ").skip(1));
                for t in titulos {
                    assert!(t.lines().nth(1).is_some_and(|l| l.starts_with("<!-- busca:")), "{n}: a «{}» le falta su línea `busca`", t.lines().next().unwrap());
                }
            }
            None => assert!(skill.contains(n.as_str()), "el skill no dice cuándo leer {n}"),
        }
    }
}

#[test]
fn el_ejemplo_de_islas_usa_lo_mismo_que_un_proyecto_nuevo() {
    for (ejemplo, nuevo) in [
        ("vite.config.js", "vite.config.js"),
        ("lista.tsx", "preact/lista.tsx"),
        ("vivo.ts", "vivo.ts"),
        ("tsconfig.json", "preact/tsconfig.json"),
        ("package.json", "preact/package.json"),
        ("package-lock.json", "preact/package-lock.json"),
    ] {
        assert_eq!(leer(&format!("ejemplos/islas/{ejemplo}")), leer(&format!("stroma-cli/islas/{nuevo}")), "{ejemplo}");
    }
}

/// Verde o morado, con color suficiente para notarse. El gris no cuenta.
fn verde_o_morado(rgb: u32) -> bool {
    let [r, g, b] = [16, 8, 0].map(|s| i64::from(rgb >> s & 255));
    let max = r.max(g).max(b);
    let c = max - r.min(g).min(b);
    if c <= 16 {
        false
    } else if max == g {
        (b - r) * 100 > -75 * c && (b - r) * 100 < 92 * c
    } else if max == b {
        (r - g) * 100 > -8 * c
    } else {
        (g - b) * 100 < -66 * c
    }
}

/// La regla D12 de `docs/interfaz.md`, en lo que se copia o se ve sin cambiar nada. `--ok` no cuenta: es un estado.
#[test]
fn lo_que_trae_stroma_no_es_verde_ni_morado() {
    assert!([0x1c6b45, 0x7fd3a6, 0xa3e635, 0x7c3aed, 0x6366f1, 0xd946ef].into_iter().all(verde_o_morado));
    assert!(![0xb91c1c, 0xf87171, 0x1d4ed8, 0xfacc15, 0x52525b, 0xffffff, 0x0e7490].into_iter().any(verde_o_morado));
    let mut mal = vec![];
    for f in ["stroma/src", "stroma-cli", "ejemplos/src"].iter().flat_map(|c| archivos(c)) {
        if ![".rs", ".css", ".js", ".html", ".svg"].iter().any(|e| f.ends_with(e)) {
            continue;
        }
        for (n, linea) in leer(&f).lines().enumerate().filter(|(_, l)| !l.contains("(\"ok\", 0x")) {
            for resto in linea.split('#').skip(1).chain(linea.split("0x").skip(1)) {
                let hex: String = resto.chars().take_while(char::is_ascii_hexdigit).collect();
                if hex.len() == 6 && verde_o_morado(u32::from_str_radix(&hex, 16).unwrap()) {
                    mal.push(format!("{f}, línea {}: {hex}", n + 1));
                }
            }
        }
    }
    assert!(mal.is_empty(), "verde o morado:\n{}", mal.join("\n"));
}
