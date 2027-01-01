//! OpenAI is a local server here, with the forms of its documentation. The key that signs is made in each run.

use super::*;
use crate::ai::{Call, Message, Model, Role};
use crate::tools::Tool;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::Arc;

const ANSWER: &str = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hola\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"model\":\"m\",\"status\":\"completed\",\"output\":[{\"type\":\"message\",\"content\":[{\"type\":\"output_text\",\"text\":\"Hola\"}]}]}}\n\n";

type Said = Arc<Mutex<VecDeque<(&'static str, u16, String)>>>;

/// A home folder and an OpenAI that says what each test wants, in that order.
struct Home {
    place: Place,
    says: Said,
    /// The path, the authorization and the body of each request.
    seen: Arc<Mutex<Vec<(String, String, String)>>>,
}

impl Home {
    async fn new() -> Self {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let (says, seen) = (Said::default(), Arc::new(Mutex::new(vec![])));
        let (a, b) = (says.clone(), seen.clone());
        let app = axum::Router::new().fallback(move |r: axum::extract::Request| {
            let (a, b) = (a.clone(), b.clone());
            async move {
                let (p, body) = r.into_parts();
                let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
                let auth = p.headers.get("authorization").map_or("", |h| h.to_str().unwrap()).to_string();
                b.lock().unwrap().push((p.uri.path().into(), auth, String::from_utf8(body.to_vec()).unwrap()));
                let (path, status, text) = a.lock().unwrap().pop_front().expect("nobody expected this request");
                assert_eq!(path, p.uri.path());
                (axum::http::StatusCode::from_u16(status).unwrap(), text)
            }
        });
        tokio::spawn(async move { axum::serve(l, app).await });
        let folder = std::env::temp_dir().join(format!("stroma-chatgpt-{}", crate::auth::secret()));
        let place = Place { folder, issuer: url.clone(), resource: format!("{url}/v1"), now: || 0, local: || Ok(()) };
        Self { place, says, seen }
    }
    fn say(&self, path: &'static str, status: u16, text: impl Into<String>) {
        self.says.lock().unwrap().push_back((path, status, text.into()));
    }
    async fn keep(&self, expires: i64, until: i64) {
        drop(self.place.alone("tienda").await.unwrap());
        self.place.save("tienda", &account(expires, until)).unwrap();
    }
    fn model(&self) -> Model {
        Model::new(Plan { at: Some(self.place.clone()), ..Plan::new("tienda", "m") })
    }
    async fn ask(&self) -> String {
        self.model().say("Hola").await.unwrap_or_else(|f| f.detail)
    }
    fn body(&self, i: usize) -> String {
        self.seen.lock().unwrap()[i].2.clone()
    }
    fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.place.folder);
    }
}

fn account(expires: i64, until: i64) -> Account {
    Account { client_id: "oaiapp_1".into(), subject: "persona".into(), access: "acceso-1".into(), refresh: "renueva-1".into(), expires, until }
}

struct Signer(KeyPair);

impl Signer {
    fn new() -> Self {
        Self(KeyPair::generate(KeySize::Rsa2048).unwrap())
    }
    fn keys(&self) -> Value {
        let (k, b) = (self.0.public_key(), |b: &[u8]| URL_SAFE_NO_PAD.encode(b));
        let (n, e) = (b(k.modulus().big_endian_without_leading_zero()), b(k.exponent().big_endian_without_leading_zero()));
        json!({"keys": [{"kty": "RSA", "kid": "k1", "alg": "RS256", "use": "sig", "n": n, "e": e}]})
    }
    fn sign(&self, head: &Value, claims: &Value) -> String {
        let t = format!("{}.{}", URL_SAFE_NO_PAD.encode(head.to_string()), URL_SAFE_NO_PAD.encode(claims.to_string()));
        let mut s = vec![0; self.0.public_modulus_len()];
        self.0.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), t.as_bytes(), &mut s).unwrap();
        format!("{t}.{}", URL_SAFE_NO_PAD.encode(s))
    }
    fn person(&self, issuer: &str, nonce: &str) -> String {
        self.sign(&json!({"alg": "RS256", "kid": "k1"}), &json!({"iss": issuer, "aud": "oaiapp_1", "sub": "persona", "exp": 2000, "nonce": nonce}))
    }
}

#[tokio::test]
async fn a_request_uses_the_plan_as_openai_asks() {
    let h = Home::new().await;
    h.keep(3000, 1000).await;
    h.say("/v1/responses", 200, ANSWER);
    let Value::Object(input_schema) = json!({"type": "object", "properties": {}}) else { panic!() };
    let before = Message { calls: vec![Call { id: "c1".into(), name: "precio".into(), args: json!({}) }], role: Role::Assistant, ..Message::user("") };
    let mut r = Request::new(vec!["Hola".into(), before]);
    r.system = "Vendes pan.".into();
    r.tools = vec![Tool { name: "precio".into(), description: "El precio.".into(), input_schema, read_only: true, destructive: false, scope: String::new() }];
    assert_eq!(h.model().ask(&r).await.unwrap().message.text, "Hola");
    assert_eq!(h.seen.lock().unwrap()[0].1, "Bearer acceso-1");
    let b: Value = serde_json::from_str(&h.body(0)).unwrap();
    assert_eq!(b["input"][1], json!({"type": "function_call", "call_id": "c1", "name": "precio", "arguments": "{}", "namespace": "app"}));
    assert_eq!((&b["tools"][0]["type"], &b["tools"][0]["name"], &b["tools"][0]["tools"][0]["name"]), (&json!("namespace"), &json!("app"), &json!("precio")));
    assert_eq!((&b["stream"], &b["store"], b.get("max_output_tokens")), (&json!(true), &json!(false), None));
}

#[tokio::test]
async fn a_published_program_never_uses_the_plan() {
    for name in ELSEWHERE {
        assert!(not_elsewhere(|n| (n == name).then(|| "1".into())).unwrap_err().0.contains(&format!("`{name}`")));
    }
    assert_eq!(not_elsewhere(|n| (n == "CI").then(String::new)), Ok(()));
    let mut h = Home::new().await;
    h.place.local = not_open_to_others;
    h.keep(3000, 1000).await;
    h.say("/v1/responses", 200, ANSWER);
    assert_eq!(h.ask().await, "Hola");
    // With a door for others it does not work, even if nobody has come in...
    for a in ["0.0.0.0:0", "[::]:0"] {
        let Ok(door) = TcpListener::bind(a).await else { continue };
        assert!(h.ask().await.starts_with("Este programa atiende a otras máquinas"), "{a}");
        drop(door);
    }
    h.say("/v1/responses", 200, ANSWER);
    assert_eq!(h.ask().await, "Hola");
    assert_eq!(h.count(), 2);
}

#[test]
fn the_ports_of_a_mac() {
    let t = "p71\nf8\nn127.0.0.1:8080\nf9\nn[::1]:8080\nf10\nn*:8080\nf11\nn192.168.1.5:80\n";
    let good: Vec<bool> = from_lsof(t).iter().map(|a| a.is_some_and(|a| a.is_loopback())).collect();
    assert_eq!(good, [true, true, false, false]);
}

#[tokio::test]
async fn the_permission_ends_by_itself() {
    let h = Home::new().await;
    assert!(h.ask().await.starts_with("`tienda` no está conectado"));
    // Ended, and one that somebody wrote by hand to last forever...
    for until in [0, HOURS * 3600 + 1] {
        h.keep(3000, until).await;
        assert!(h.ask().await.starts_with("El permiso para usar tu ChatGPT"));
    }
    h.keep(3000, 1000).await;
    let f = h.place.file("tienda");
    assert_eq!(fs::metadata(&f).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(&h.place.folder).unwrap().mode() & 0o777, 0o700);
    fs::set_permissions(&f, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(h.ask().await.starts_with("Otras personas"));
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn a_connection_is_renewed_and_forgotten_when_openai_ends_it() {
    let h = Home::new().await;
    let token = "/api/accounts/oauth/token";
    h.keep(60, 1000).await;
    h.say(token, 200, r#"{"access_token":"acceso-2","refresh_token":"renueva-2","expires_in":3600}"#);
    h.say("/v1/responses", 200, ANSWER);
    h.say("/v1/responses", 200, ANSWER);
    // Two at once renew only once, because each renewal cancels the one before...
    assert_eq!(tokio::join!(h.ask(), h.ask()), ("Hola".into(), "Hola".into()));
    assert_eq!(h.count(), 3);
    assert!(h.body(0).starts_with("grant_type=refresh_token&client_id=oaiapp_1&refresh_token=renueva-1&resource=http"));
    let a = h.place.load("tienda").unwrap();
    // Renewing does not give more time than the person gave.
    assert_eq!((a.access.as_str(), a.refresh.as_str(), a.until), ("acceso-2", "renueva-2", 1000));
    h.keep(60, 1000).await;
    h.say(token, 503, "");
    assert!(h.ask().await.contains("Prueba en unos minutos"));
    assert_eq!(h.place.load("tienda").unwrap().refresh, "renueva-1");
    h.say(token, 400, r#"{"error":"invalid_grant"}"#);
    assert!(h.ask().await.contains("invalid_grant"));
    assert!(h.place.load("tienda").unwrap() == account(0, 0).closed());
}

#[test]
fn only_an_identity_signed_by_openai_for_this_attempt_is_good() {
    let (s, other) = (Signer::new(), Signer::new());
    let (keys, good) = (s.keys(), s.person(ISSUER, "n1"));
    let read = |t: &str, k: &Value, client: &str, nonce: &str, now| identity(t, k, ISSUER, client, nonce, now);
    assert_eq!(read(&good, &keys, "oaiapp_1", "n1", 10), Ok("persona".into()));
    let claims = json!({"iss": ISSUER, "aud": ["oaiapp_1", "otro"], "sub": "persona", "exp": 2000, "nonce": "n1"});
    // Without a signature, and signed with the public key as if it were a password...
    let none = format!("{}.{}.", URL_SAFE_NO_PAD.encode(r#"{"alg":"none","kid":"k1"}"#), good.split('.').nth(1).unwrap());
    let hs = s.sign(&json!({"alg": "HS256", "kid": "k1"}), &json!({"iss": ISSUER, "aud": "oaiapp_1", "sub": "persona", "exp": 2000, "nonce": "n1"}));
    for (what, r) in [
        ("other program", read(&good, &keys, "oaiapp_2", "n1", 10)),
        ("other attempt", read(&good, &keys, "oaiapp_1", "n2", 10)),
        ("ended", read(&good, &keys, "oaiapp_1", "n1", 2000)),
        ("no keys", read(&good, &json!({}), "oaiapp_1", "n1", 10)),
        ("other key", read(&other.person(ISSUER, "n1"), &keys, "oaiapp_1", "n1", 10)),
        ("other issuer", read(&s.person("https://otro.example", "n1"), &keys, "oaiapp_1", "n1", 10)),
        ("two programs", read(&s.sign(&json!({"alg": "RS256", "kid": "k1"}), &claims), &keys, "oaiapp_1", "n1", 10)),
        ("no signature", read(&none, &keys, "oaiapp_1", "n1", 10)),
        ("password", read(&hs, &keys, "oaiapp_1", "n1", 10)),
        ("garbage", read("a.b", &keys, "oaiapp_1", "n1", 10)),
    ] {
        assert!(r.is_err(), "{what}");
    }
}

#[test]
fn the_answer_of_the_browser_must_belong_to_the_attempt() {
    let ok = Back { code: "c".into(), client_id: "oaiapp_1".into(), error: String::new() };
    assert_eq!(read_back("code=c&state=s&client_id=oaiapp_1", "s"), Some(ok));
    assert_eq!(read_back("error=access_denied&state=s", "s").unwrap().error, "access_denied");
    for bad in ["code=c&state=x", "code=c", "state=s", "code=c&state=x&state=s", ""] {
        assert_eq!(read_back(bad, "s"), None, "{bad}");
    }
    assert_eq!(read_back("code=c&state=", ""), None);
}

/// The whole way: the page of OpenAI, the return of the browser, the identity, the models, another day, and the end.
#[tokio::test]
async fn connect_and_leave() {
    let (h, s) = (Home::new().await, Signer::new());
    let (token, known) = ("/api/accounts/oauth/token", "/.well-known/openid-configuration");
    let models = r#"{"models":[{"slug":"gpt-a","visibility":"list"},{"slug":"oculto","visibility":"hide"}]}"#;
    let places = json!({"jwks_uri": format!("{}/jwks", h.place.issuer), "revocation_endpoint": format!("{}/fin", h.place.issuer)}).to_string();
    let issuer = h.place.issuer.clone();
    let got = h
        .place
        .connect("tienda", |url| {
            let q: std::collections::HashMap<_, _> = crate::http::pairs(url.split_once('?').unwrap().1.as_bytes()).into_iter().collect();
            assert_eq!(
                (q["client_id"].as_str(), q["agent_name_hint"].as_str(), q["code_challenge_method"].as_str()),
                ("dynamic_agent_client", "tienda", "S256")
            );
            assert!(q["ext_agent_host_id"].starts_with("urn:uuid:") && !url.contains('+'));
            let id = s.person(&issuer, &q["nonce"]);
            h.say(token, 200, json!({"access_token": "a", "refresh_token": "r", "id_token": id, "expires_in": 3600, "scope": SCOPES}).to_string());
            h.say(known, 200, places.clone());
            h.say("/jwks", 200, s.keys().to_string());
            h.say("/v1/models", 200, models);
            let (back, state) = (q["redirect_uri"].clone(), q["state"].clone());
            tokio::spawn(async move {
                // A page that guesses does not end the attempt...
                assert_eq!(reqwest::get(format!("{back}?code=x&state=otro")).await.unwrap().status(), 400);
                assert_eq!(reqwest::get(format!("{back}?code=c&client_id=oaiapp_1&state={state}")).await.unwrap().status(), 200);
            });
        })
        .await
        .unwrap();
    assert_eq!(got, ["gpt-a"]);
    let a = h.place.load("tienda").unwrap();
    assert_eq!((a.client_id.as_str(), a.subject.as_str(), a.refresh.as_str(), a.until), ("oaiapp_1", "persona", "r", HOURS * 3600));
    // Again, without the browser...
    h.say(token, 200, r#"{"access_token":"a2","refresh_token":"r2","expires_in":3600}"#);
    h.say("/v1/models", 200, models);
    h.place.connect("tienda", |_| panic!("it opened the browser")).await.unwrap();
    h.say(known, 200, places);
    h.say("/fin", 200, "");
    assert_eq!(h.place.leave("tienda").await.unwrap(), "`tienda` ya no puede usar tu ChatGPT.");
    assert!(h.place.load("tienda").unwrap() == a.closed());
    assert!(h.body(h.count() - 1).contains("token=r2"));
}

#[tokio::test]
async fn only_what_was_asked_connects() {
    let (h, s) = (Home::new().await, Signer::new());
    let t = Attempt { url: String::new(), redirect: "http://127.0.0.1:1455/auth/callback".into(), state: "s".into(), nonce: "n1".into(), verifier: "v".into() };
    let back = |code: &str, client: &str, error: &str| Back { code: code.into(), client_id: client.into(), error: error.into() };
    assert!(h.place.finish(&t, back("", "", "access_denied"), &Account::default()).await.is_err());
    assert!(h.place.finish(&t, back("c", "", ""), &Account::default()).await.is_err());
    assert!(h.place.finish(&t, back("c", "otro", ""), &account(0, 0)).await.is_err());
    assert_eq!(h.count(), 0);
    let come = |scope: &str| {
        let id = s.person(&h.place.issuer, "n1");
        h.say(
            "/api/accounts/oauth/token",
            200,
            json!({"access_token": "a", "refresh_token": "r", "id_token": id, "expires_in": 9, "scope": scope}).to_string(),
        );
        h.say("/.well-known/openid-configuration", 200, json!({"jwks_uri": format!("{}/jwks", h.place.issuer)}).to_string());
        h.say("/jwks", 200, s.keys().to_string());
    };
    let why = |r: Result<Account, Stopped>| r.err().unwrap().0;
    // Another account does not take the place of the first one...
    come(SCOPES);
    let other = Account { subject: "otra".into(), ..account(0, 0) };
    assert!(why(h.place.finish(&t, back("c", "", ""), &other).await).starts_with("Entraste con otra cuenta"));
    come("openid");
    assert!(why(h.place.finish(&t, back("c", "oaiapp_1", ""), &Account::default()).await).contains("sin permiso para usar su plan"));
    // Keys from another site are not even read...
    let id = s.person(&h.place.issuer, "n1");
    h.say("/api/accounts/oauth/token", 200, json!({"access_token": "a", "refresh_token": "r", "id_token": id, "scope": SCOPES}).to_string());
    h.say("/.well-known/openid-configuration", 200, r#"{"jwks_uri":"https://otro.example/jwks"}"#);
    assert!(why(h.place.finish(&t, back("c", "oaiapp_1", ""), &Account::default()).await).contains("jwks_uri"));
    assert!(check_app("../x").is_err() && check_app("").is_err() && check_app("mi-tienda_2").is_ok());
}
