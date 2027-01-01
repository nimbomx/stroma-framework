//! `stroma speed URL`: opens the page in Chrome as a phone with a slow network, with Lighthouse from Google, and says what makes it slow.
//!
//! Nothing of this goes in a project. Lighthouse comes from npm to the cache of the person, after they say yes.

use std::io::{IsTerminal, Write};
use std::process::{Command, Stdio};

use serde_json::Value;

/// Pinned, so that two measures can be compared and nothing new runs without someone looking at it.
const LIGHTHOUSE: &str = "lighthouse@13.9.1";

/// What the person asked.
pub struct Ask {
    pub url: String,
    pub min: Option<u8>,
    pub json: bool,
    pub desktop: bool,
    pub yes: bool,
}

/// The names of Lighthouse, ours, and what is good, from web.dev. Milliseconds, except the last one.
const MEASURES: [(&str, &str, f64); 4] = [
    ("first-contentful-paint", "Aparece lo primero", 1800.0),
    ("largest-contentful-paint", "Aparece lo principal", 2500.0),
    ("total-blocking-time", "Tiempo sin responder", 200.0),
    ("cumulative-layout-shift", "Cuánto salta la página", 0.1),
];

fn npx(args: &[&str]) -> Command {
    let mut c = Command::new("npx");
    // Its packages need no installation scripts, so none runs...
    c.args(args).env("npm_config_ignore_scripts", "true").env("npm_config_update_notifier", "false").stdin(Stdio::null());
    c
}

fn agreed() -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    eprint!("Falta Lighthouse, de Google. Se baja de npm a tu carpeta personal y ocupa unos 95 MB. ¿Lo bajo? [s/N]: ");
    let mut said = String::new();
    std::io::stdin().read_line(&mut said).is_ok() && matches!(said.trim().to_lowercase().as_str(), "s" | "si" | "sí")
}

/// Chrome does not start as the administrator without this, which is how containers run.
fn as_root() -> bool {
    #[cfg(target_os = "linux")]
    return std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").ok().map_or_else(|| std::fs::metadata("/"), Ok).expect("/ exists")) == 0;
    #[cfg(not(target_os = "linux"))]
    false
}

/// Measures the page and returns the report. It fails when a mark is under `min`.
pub fn run(a: &Ask) -> Result<String, String> {
    if !(a.url.starts_with("http://") || a.url.starts_with("https://")) {
        return Err("Escribe la dirección completa, como http://localhost:8080/".into());
    }
    let node = Command::new("node").arg("--version").output().map_err(|_| "Hace falta Node 22.19 o posterior.")?;
    if !recent(&String::from_utf8_lossy(&node.stdout)) {
        return Err("Hace falta Node 22.19 o posterior.".into());
    }
    // Without `--`, npx answers with its own version...
    let here = npx(&["--no", "--", LIGHTHOUSE, "--version"]).output().is_ok_and(|o| o.status.success());
    if !here && !a.yes && !agreed() {
        return Err("No medí nada: falta Lighthouse. Con --yes se baja sin preguntar.".into());
    }
    let mut c = npx(&["--yes", "--", LIGHTHOUSE, &a.url, "--quiet", "--output=json", "--output-path=stdout", "--locale=es-419", "--no-enable-error-reporting"]);
    c.arg("--only-categories=performance,accessibility,best-practices,seo");
    c.arg(format!("--chrome-flags=--headless=new{}", if as_root() { " --no-sandbox" } else { "" }));
    if a.desktop {
        c.arg("--preset=desktop");
    }
    eprintln!("Midiendo {}…", a.url);
    let out = c.stderr(Stdio::piped()).output().map_err(|e| e.to_string())?;
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|_| {
        let said = String::from_utf8_lossy(&out.stderr);
        format!("Lighthouse no pudo medir. ¿Está Chrome instalado? Si no lo encuentra, di dónde en CHROME_PATH.\n{}", said.lines().next().unwrap_or(""))
    })?;
    if let Some(e) = report["runtimeError"]["message"].as_str() {
        return Err(format!("La página no se pudo medir: {e}"));
    }
    let said = if a.json { report.to_string() } else { summary(&report) };
    match (a.min, lowest(&report)) {
        (Some(min), low) if low < u64::from(min) => {
            // The report goes out all the same, since it says what to repair...
            let _ = writeln!(std::io::stdout(), "{said}");
            Err(format!("La nota más baja es {low}, y pediste al menos {min}."))
        }
        _ => Ok(said),
    }
}

fn recent(version: &str) -> bool {
    let mut n = version.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0)) >= (22, 19)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn mark(c: &Value) -> u64 {
    (c["score"].as_f64().unwrap_or(0.0) * 100.0).round() as u64
}

fn lowest(r: &Value) -> u64 {
    r["categories"].as_object().and_then(|c| c.values().map(mark).min()).unwrap_or(0)
}

fn summary(r: &Value) -> String {
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    for (id, name) in [("performance", "Velocidad"), ("accessibility", "Accesibilidad"), ("best-practices", "Buenas prácticas"), ("seo", "Buscadores")] {
        line(format!("{:>3}  {name}", mark(&r["categories"][id])));
    }
    line(String::new());
    let audits = &r["audits"];
    for (id, name, good) in MEASURES {
        let a = &audits[id];
        let fine = a["numericValue"].as_f64().is_some_and(|v| v <= good);
        line(format!("{}  {name}: {}", if fine { "bien" } else { "mal " }, a["displayValue"].as_str().unwrap_or("?").replace('\u{a0}', " ")));
    }
    line(format!("      Peso: {:.0} KB", audits["total-byte-weight"]["numericValue"].as_f64().unwrap_or(0.0) / 1024.0));
    // Each failure once, although it counts for several marks...
    let shown: Vec<&str> = MEASURES.iter().map(|m| m.0).chain(["speed-index", "interactive"]).collect();
    let bad: Vec<String> = audits
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(id, a)| !shown.contains(&id.as_str()) && a["score"].as_f64().is_some_and(|s| s < 0.9))
        .filter_map(|(_, a)| {
            let more = a["displayValue"].as_str().map(|d| format!(": {}", d.replace('\u{a0}', " "))).unwrap_or_default();
            Some(format!("  - {}{more}", a["title"].as_str()?))
        })
        .collect();
    if !bad.is_empty() {
        line(format!("\nQué mejorar:\n{}", bad.join("\n")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn el_informe_dice_las_notas_y_que_mejorar() {
        let r = json!({
            "categories": {"performance": {"score": 0.754}, "accessibility": {"score": 1}, "best-practices": {"score": 0.96}, "seo": {"score": 0.92}},
            "audits": {
                "first-contentful-paint": {"numericValue": 800.0, "displayValue": "0.8\u{a0}s", "score": 1},
                "largest-contentful-paint": {"numericValue": 8600.0, "displayValue": "8.6\u{a0}s", "score": 0.01},
                "total-byte-weight": {"numericValue": 1_567_744.0, "score": 1},
                "image-delivery-insight": {"title": "Mejora la entrega de imágenes", "displayValue": "1,487 KiB", "score": 0},
                "nada": {"title": "No aplica", "score": null},
            }
        });
        let s = summary(&r);
        assert!(s.contains(" 75  Velocidad") && s.contains("100  Accesibilidad"), "{s}");
        assert!(s.contains("bien  Aparece lo primero: 0.8 s") && s.contains("mal   Aparece lo principal: 8.6 s") && s.contains("Peso: 1531 KB"), "{s}");
        assert!(s.ends_with("Qué mejorar:\n  - Mejora la entrega de imágenes: 1,487 KiB\n"), "{s}");
        assert_eq!(lowest(&r), 75);
    }

    #[test]
    fn node_tiene_que_ser_reciente() {
        assert!(recent("v22.19.0\n") && recent("v24.1.0") && !recent("v22.18.9") && !recent("v18.20.0") && !recent(""));
    }

    #[test]
    fn una_opcion_no_pasa_por_direccion() {
        let a = Ask { url: "--output-path=/tmp/x".into(), min: None, json: false, desktop: false, yes: true };
        assert!(run(&a).unwrap_err().contains("dirección completa"));
    }
}
