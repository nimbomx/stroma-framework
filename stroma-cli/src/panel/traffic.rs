//! What the panel knows of the requests, read from the log of the program.

use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// One answered request.
pub struct Hit {
    at: u64,
    method: String,
    path: String,
    status: u64,
    us: u64,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A line of the log, when it is about a request. The questions of the panel itself do not count.
pub fn hit(at: u64, line: &str) -> Option<Hit> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let text = |k: &str| v[k].as_str().map(str::to_string);
    let h = Hit { at, method: text("method")?, path: text("path")?, status: v["status"].as_u64()?, us: v["us"].as_u64()? };
    (h.path != "/up").then_some(h)
}

/// The text of a line that is not a request, for when something fails.
pub fn words(line: &str) -> String {
    let v: Value = serde_json::from_str(line.trim()).unwrap_or_default();
    v["message"].as_str().or(v["error"].as_str()).unwrap_or(line).to_string()
}

/// The last half hour in numbers. `now` is the clock of the machine that wrote the log.
pub fn summary<'a>(hits: impl Iterator<Item = &'a Hit>, now: u64) -> Value {
    let (mut minutes, mut times, mut failed, mut refused) = ([0u32; 30], vec![], VecDeque::new(), 0);
    for h in hits {
        let ago = (now.saturating_sub(h.at) / 60) as usize;
        if ago >= 30 {
            continue;
        }
        minutes[29 - ago] += 1;
        times.push(h.us);
        refused += u32::from((400..500).contains(&h.status));
        if h.status >= 500 {
            failed.push_front(json!({ "at": h.at, "method": h.method, "path": h.path, "status": h.status }));
        }
    }
    times.sort_unstable();
    let part = |p: usize| (!times.is_empty()).then(|| times[(times.len() * p / 100).min(times.len() - 1)]);
    let errors = failed.len();
    failed.truncate(5);
    json!({ "minutes": minutes, "count": times.len(), "typical": part(50), "slow": part(95), "errors": errors, "refused": refused, "failed": failed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_registro_se_vuelve_numeros() {
        let line = |path: &str, status: u16, us: u32| {
            format!(r#"{{"level":"INFO","message":"petición","method":"GET","path":"{path}","status":{status},"us":{us},"id":""}}"#)
        };
        assert!(hit(0, &line("/up", 200, 5)).is_none() && hit(0, "Compilando").is_none());
        let all: Vec<Hit> =
            [(1000, 200, 100), (1000, 500, 300), (940, 404, 200), (1, 200, 9)].iter().filter_map(|(at, s, us)| hit(*at, &line("/notas", *s, *us))).collect();
        let s = summary(all.iter(), 1000);
        assert_eq!((s["count"].as_u64(), s["errors"].as_u64(), s["refused"].as_u64(), s["typical"].as_u64()), (Some(4), Some(1), Some(1), Some(200)));
        assert_eq!((s["minutes"][29].as_u64(), s["minutes"][28].as_u64()), (Some(2), Some(1)));
        assert_eq!(words(r#"{"message":"La base no respondió"}"#), "La base no respondió");
        assert_eq!(words("texto"), "texto");
    }
}
