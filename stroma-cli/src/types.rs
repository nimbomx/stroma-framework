//! `stroma types`: writes the data of the API of a project as TypeScript, so an island that uses a field that is no longer there does not build.

use std::fmt::Write;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::generate::{Said, write};

const FILE: &str = "islas/datos.d.ts";

/// Asks the project for its OpenAPI, which comes from its own code, and writes its types. With `check` it only says if they changed.
pub fn run(here: &Path, bin: Option<&str>, check: bool) -> Said {
    if !here.join("islas/package.json").exists() {
        return Err("Aquí no hay islas. Empieza con `stroma add preact`.".into());
    }
    let out = Command::new("cargo")
        .args(["run", "--quiet"])
        .args(bin.into_iter().flat_map(|b| ["--bin", b]))
        .args(["--", "openapi"])
        .current_dir(here)
        .output()
        .map_err(|e| format!("No pude correr cargo: {e}"))?;
    if !out.status.success() {
        return Err(format!("`cargo run -- openapi` falló:\n{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let doc: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("`cargo run -- openapi` no escribió JSON: {e}"))?;
    let new = types(&doc);
    let to = here.join(FILE);
    let same = std::fs::read_to_string(&to).is_ok_and(|was| was == new);
    match (same, check) {
        (true, _) => Ok(format!("{FILE} está al día.")),
        (false, true) => Err(format!("{FILE} ya no es igual a tu API. Corre `stroma types`.")),
        (false, false) => write(&to, &new).map(|()| format!("Listo: {FILE}. Al construir, las islas que no coincidan dirán dónde.")),
    }
}

/// One type for each schema of the document.
pub fn types(doc: &Value) -> String {
    let mut out = String::from("// Los datos de tu API. Los escribe `stroma types`: no lo cambies a mano, cambia el `#[data]` en Rust.\n");
    for (name, schema) in doc["components"]["schemas"].as_object().into_iter().flatten() {
        comment(&mut out, schema, "");
        let _ = writeln!(out, "export type {} = {}", ident(name), of(schema, ""));
    }
    // Without this, a file with no types is not a module...
    out.push_str("export {}\n");
    out
}

fn comment(out: &mut String, schema: &Value, pad: &str) {
    if let Some(d) = schema["description"].as_str() {
        let _ = writeln!(out, "{pad}/** {} */", d.split_whitespace().collect::<Vec<_>>().join(" ").replace("*/", "* /"));
    }
}

/// A name that TypeScript takes.
fn ident(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

fn of(s: &Value, pad: &str) -> String {
    let any = |list: &Value, with: &str| {
        let mut all: Vec<String> = list.as_array().into_iter().flatten().map(|x| of(x, pad)).collect();
        all.dedup();
        format!("({})", all.join(with))
    };
    if let Some(r) = s["$ref"].as_str() {
        return ident(r.rsplit('/').next().unwrap_or("unknown"));
    }
    if let Some(c) = s.get("const") {
        return c.to_string();
    }
    if let Some(e) = s["enum"].as_array() {
        return format!("({})", e.iter().map(Value::to_string).collect::<Vec<_>>().join(" | "));
    }
    // An enum with data has the fields that all share next to its options...
    for (key, with) in [("anyOf", " | "), ("oneOf", " | "), ("allOf", " & ")] {
        if s.get(key).is_some() {
            let one = any(&s[key], with);
            return if s.get("properties").is_some() { format!("({one} & {})", object(s, pad)) } else { one };
        }
    }
    match &s["type"] {
        Value::Array(kinds) => {
            let each: Vec<String> = kinds
                .iter()
                .map(|k| {
                    let mut one = s.clone();
                    one["type"] = k.clone();
                    of(&one, pad)
                })
                .collect();
            format!("({})", each.join(" | "))
        }
        Value::String(k) => match k.as_str() {
            "string" => "string".into(),
            "integer" | "number" => "number".into(),
            "boolean" => "boolean".into(),
            "null" => "null".into(),
            "array" => match s["prefixItems"].as_array() {
                Some(each) => format!("[{}]", each.iter().map(|x| of(x, pad)).collect::<Vec<_>>().join(", ")),
                None => format!("{}[]", of(&s["items"], pad)),
            },
            _ => object(s, pad),
        },
        _ => "unknown".into(),
    }
}

fn object(s: &Value, pad: &str) -> String {
    let rest = match &s["additionalProperties"] {
        Value::Object(_) => Some(of(&s["additionalProperties"], pad)),
        _ => None,
    };
    let Some(fields) = s["properties"].as_object().filter(|f| !f.is_empty()) else {
        return format!("Record<string, {}>", rest.unwrap_or_else(|| "unknown".into()));
    };
    let needed = |n: &str| s["required"].as_array().is_some_and(|r| r.iter().any(|x| x == n));
    let deep = format!("{pad}  ");
    let mut out = String::from("{\n");
    for (name, schema) in fields {
        comment(&mut out, schema, &deep);
        let key = if ident(name) == *name && !name.starts_with(|c: char| c.is_ascii_digit()) { name.clone() } else { format!("{name:?}") };
        let _ = writeln!(out, "{deep}{key}{}: {}", if needed(name) { "" } else { "?" }, of(schema, &deep));
    }
    out + pad + "}"
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn cada_dato_de_rust_tiene_su_tipo() {
        let doc = json!({ "components": { "schemas": {
            "Producto": {
                "description": "Lo que se vende.",
                "type": "object",
                "required": ["id", "estado"],
                "properties": {
                    "id": { "type": "integer", "format": "int64" },
                    "estado": { "$ref": "#/components/schemas/Estado" },
                    "nota": { "description": "Para la cocina.", "type": ["string", "null"] },
                    "dueno": { "anyOf": [{ "$ref": "#/components/schemas/Estado" }, { "type": "null" }] },
                    "tamanos": { "type": "array", "items": { "type": ["number", "null"] } },
                    "extras": { "type": "object", "additionalProperties": { "type": "boolean" } },
                    "a-b": true,
                },
            },
            "Estado": { "type": "string", "enum": ["nuevo", "pagado"] },
            "Pago": { "oneOf": [
                { "type": "object", "required": ["tipo"], "properties": { "tipo": { "const": "efectivo" } } },
                { "type": "object", "required": ["tipo", "meses"], "properties": { "tipo": { "const": "tarjeta" }, "meses": { "type": "integer" } } },
            ] },
        } } });
        let t = types(&doc);
        for parte in [
            "/** Lo que se vende. */\nexport type Producto = {\n  id: number\n  estado: Estado\n  /** Para la cocina. */\n  nota?: (string | null)\n",
            "  dueno?: (Estado | null)\n  tamanos?: (number | null)[]\n  extras?: Record<string, boolean>\n  \"a-b\"?: unknown\n}",
            "export type Estado = (\"nuevo\" | \"pagado\")",
            "export type Pago = ({\n  tipo: \"efectivo\"\n} | {\n  tipo: \"tarjeta\"\n  meses: number\n})",
        ] {
            assert!(t.contains(parte), "falta:\n{parte}\nen:\n{t}");
        }
    }
}
