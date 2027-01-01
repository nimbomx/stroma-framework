//! Turning texts into numbers that are close when the texts mean something similar.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::wire::{self, list, number};
use super::{Fault, Reason};

/// The companies take at most this many texts and about this many bytes in one request...
const TEXTS: usize = 100;
const BYTES: usize = 200_000;

/// The meaning of a text, of length 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Vector(Vec<f32>);

impl Vector {
    /// Makes the length 1, because not every company does it. `None` if there is nothing to measure.
    pub fn new(mut v: Vec<f32>) -> Option<Self> {
        let long = v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
        if !long.is_finite() || long == 0.0 {
            return None;
        }
        v.iter_mut().for_each(|x| *x = (f64::from(*x) / long) as f32);
        Some(Self(v))
    }
    /// How similar they are: 1 is the same, and near 0 is nothing in common. Only for vectors of the same model and size; for others it is 0.
    pub fn closeness(&self, other: &Self) -> f32 {
        if self.0.len() == other.0.len() { self.0.iter().zip(&other.0).map(|(a, b)| a * b).sum() } else { 0.0 }
    }
    /// The numbers.
    pub fn numbers(&self) -> &[f32] {
        &self.0
    }
    /// For a `{bytes}` column.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|x| x.to_le_bytes()).collect()
    }
    /// What `to_bytes` wrote.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let (whole, rest) = b.as_chunks::<4>();
        if rest.is_empty() { Self::new(whole.iter().map(|c| f32::from_le_bytes(*c)).collect()) } else { None }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Company {
    /// OpenAI, OpenRouter and the servers that copy them.
    Open,
    Gemini,
    Fake,
}

/// A model that measures texts. Your services receive one, and `main` chooses which.
///
/// ```no_run
/// # async fn e() -> Result<(), stroma::ai::Fault> {
/// use stroma::ai::Embedder;
/// let m = Embedder::openai(std::env::var("OPENAI_API_KEY").unwrap_or_default(), "text-embedding-3-small").size(512);
/// let panes = m.documents(&["Pan de muerto", "Llanta de camión"]).await?;
/// let busca = m.query("algo dulce").await?;
/// assert!(busca.closeness(&panes[0]) > busca.closeness(&panes[1]));
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Embedder {
    company: Company,
    key: String,
    model: String,
    size: Option<u32>,
    url: String,
}

impl std::fmt::Debug for Embedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Embedder({})", self.name())
    }
}

impl Embedder {
    fn of(company: Company, key: impl Into<String>, model: &str, url: &str) -> Self {
        Self { company, key: key.into(), model: model.into(), size: None, url: url.into() }
    }
    /// The models of OpenAI. Read the key from the environment.
    pub fn openai(key: impl Into<String>, model: &str) -> Self {
        Self::of(Company::Open, key, model, "https://api.openai.com/v1")
    }
    /// The models of OpenRouter. With another `url`, any server that copies `/embeddings` of OpenAI, also one on your machine.
    pub fn openrouter(key: impl Into<String>, model: &str) -> Self {
        Self::of(Company::Open, key, model, "https://openrouter.ai/api/v1")
    }
    /// The models of Gemini.
    pub fn gemini(key: impl Into<String>, model: &str) -> Self {
        Self::of(Company::Gemini, key, model, "https://generativelanguage.googleapis.com/v1beta")
    }
    /// Without network or key, for tests: two texts are close if they share words.
    pub fn fake() -> Self {
        Self::of(Company::Fake, "", "fake", "")
    }
    /// How many numbers has each vector. Fewer take less room and find a little worse. Without it, the model uses its own.
    pub fn size(mut self, n: u32) -> Self {
        self.size = Some(n);
        self
    }
    /// Another address, with its version, such as `http://localhost:11434/v1`.
    pub fn url(mut self, u: &str) -> Self {
        self.url = u.trim_end_matches('/').into();
        self
    }
    /// The model and the size. Vectors of different names cannot be compared.
    pub fn name(&self) -> String {
        self.size.map_or_else(|| self.model.clone(), |n| format!("{}/{n}", self.model))
    }

    /// Measures what will be searched, in the same order. An empty text is a failure.
    pub async fn documents<T: AsRef<str>>(&self, texts: &[T]) -> Result<Vec<Vector>, Fault> {
        let mut out = Vec::with_capacity(texts.len());
        let mut from = 0;
        while from < texts.len() {
            let (mut to, mut bytes) = (from, 0);
            while to < texts.len() && to - from < TEXTS && (to == from || bytes + texts[to].as_ref().len() <= BYTES) {
                bytes += texts[to].as_ref().len();
                to += 1;
            }
            let part: Vec<&str> = texts[from..to].iter().map(AsRef::as_ref).collect();
            out.extend(self.ask(&part, false).await?);
            from = to;
        }
        Ok(out)
    }

    /// Measures what somebody asks. Some models measure a question in another way than a document.
    pub async fn query(&self, text: &str) -> Result<Vector, Fault> {
        self.ask(&[text], true).await?.pop().ok_or_else(|| Fault::new(Reason::Reply, "No llegó ningún vector"))
    }

    async fn ask(&self, texts: &[&str], query: bool) -> Result<Vec<Vector>, Fault> {
        if texts.iter().any(|t| t.trim().is_empty()) {
            return Err(Fault::new(Reason::Request, "Un texto vacío no se puede medir"));
        }
        let rows: Vec<Vec<f32>> = match self.company {
            Company::Fake => texts.iter().map(|t| words(t, self.size.unwrap_or(256))).collect(),
            Company::Open => {
                let mut b = json!({ "model": self.model, "input": texts, "encoding_format": "float" });
                if let Some(n) = self.size {
                    b["dimensions"] = n.into();
                }
                let r = wire::post(&format!("{}/embeddings", self.url), &[("authorization", &format!("Bearer {}", self.key))], &b).await?;
                let v = r.json().await?;
                let mut rows: Vec<&Value> = list(&v, "/data").iter().collect();
                rows.sort_by_key(|r| number(r, "/index"));
                rows.into_iter().map(|r| floats(r, "/embedding")).collect()
            }
            Company::Gemini => {
                let b = json!({ "requests": texts.iter().map(|t| self.gemini_one(t, query)).collect::<Vec<_>>() });
                let r = wire::post(&format!("{}/models/{}:batchEmbedContents", self.url, self.model), &[("x-goog-api-key", &self.key)], &b).await?;
                let v = r.json().await?;
                list(&v, "/embeddings").iter().map(|r| floats(r, "/values")).collect()
            }
        };
        let out: Vec<Vector> = rows.into_iter().filter_map(Vector::new).collect();
        if out.len() == texts.len() { Ok(out) } else { Err(Fault::new(Reason::Reply, "No llegó un vector por cada texto")) }
    }

    /// The first model takes the task in a field, and the later ones inside the text.
    fn gemini_one(&self, t: &str, query: bool) -> Value {
        let old = self.model == "gemini-embedding-001";
        let said = match (old, query) {
            (true, _) => t.to_string(),
            (_, true) => format!("task: search result | query: {t}"),
            (_, false) => format!("title: none | text: {t}"),
        };
        let mut o = json!({ "model": format!("models/{}", self.model), "content": { "parts": [{ "text": said }] } });
        if old {
            o["embedContentConfig"]["taskType"] = if query { "RETRIEVAL_QUERY" } else { "RETRIEVAL_DOCUMENT" }.into();
        }
        if let Some(n) = self.size {
            o["embedContentConfig"]["outputDimensionality"] = n.into();
        }
        o
    }
}

fn floats(v: &Value, at: &str) -> Vec<f32> {
    list(v, at).iter().filter_map(Value::as_f64).map(|x| x as f32).collect()
}

/// Each word adds one in a place that depends on its letters.
fn words(t: &str, size: u32) -> Vec<f32> {
    let mut v = vec![0.0; size.max(1) as usize];
    for w in t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        let h = Sha256::digest(w.as_bytes());
        let at = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize % v.len();
        v[at] += 1.0;
    }
    v
}
