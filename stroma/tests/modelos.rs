//! The connectors against a local server that answers what the documentation of each company says. No test calls them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use stroma::ai::{
    Answer, Anthropic, Call, Ear, Embedder, Fault, Gemini, Image, Message, Model, OpenAi, OpenRouter, Opinion, Outcome, Raw, Reason, Request, Stop, Usage,
};
use stroma::axum::{Router, body::Body, extract::Request as Peticion, response::Response};
use stroma::futures_util::{StreamExt, stream};
use stroma::tools::Tool;

#[derive(Clone, Default)]
struct Empresa {
    respuestas: Arc<Mutex<VecDeque<(u16, String)>>>,
    vistas: Arc<Mutex<Vec<(String, stroma::axum::http::HeaderMap, Value)>>>,
    url: String,
}

impl Empresa {
    async fn abrir() -> Self {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let e = Self { url: format!("http://{}", l.local_addr().unwrap()), ..Self::default() };
        let yo = e.clone();
        let app = Router::new().fallback(move |r: Peticion| {
            let yo = yo.clone();
            async move {
                let (p, b) = r.into_parts();
                let b = stroma::axum::body::to_bytes(b, 1 << 20).await.unwrap();
                yo.vistas.lock().unwrap().push((p.uri.path().into(), p.headers, serde_json::from_slice(&b).unwrap()));
                let (status, texto) = yo.respuestas.lock().unwrap().pop_front().unwrap_or((500, "{}".into()));
                // In pieces of a few bytes, as in a real network...
                let trozos: Vec<Vec<u8>> = texto.as_bytes().chunks(7).map(<[u8]>::to_vec).collect();
                Response::builder().status(status).body(Body::from_stream(stream::iter(trozos).map(Ok::<_, std::io::Error>))).unwrap()
            }
        });
        tokio::spawn(async move { stroma::axum::serve(l, app).await });
        e
    }
    fn dira(&self, status: u16, texto: impl Into<String>) {
        self.respuestas.lock().unwrap().push_back((status, texto.into()));
    }
    fn vista(&self, i: usize) -> Value {
        self.vistas.lock().unwrap()[i].2.clone()
    }
}

fn pregunta() -> Request {
    let Value::Object(input_schema) = json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false}) else { panic!() };
    let mut r = Request::new(vec!["Hola".into()]);
    r.system = "Vendes pan.".into();
    r.tools = vec![Tool { name: "precio".into(), description: "El precio.".into(), input_schema, read_only: true, destructive: false, scope: String::new() }];
    r
}

/// Asks, answers the tool, and asks again: the second request must return the reasoning untouched.
async fn vuelta(e: &Empresa, m: &Model, primera: &str) -> (Answer, Value, Value) {
    e.dira(200, primera);
    e.dira(200, primera);
    let a = m.ask(&pregunta()).await.unwrap();
    let c = &a.message.calls[0];
    let r = Outcome { id: c.id.clone(), name: c.name.clone(), text: "40".into(), is_error: false };
    m.ask(&Request::new(vec!["Hola".into(), a.message.clone(), Message::tools(vec![r])])).await.unwrap();
    (a, e.vista(0), e.vista(1))
}

fn uso(input: u64, output: u64, cached: u64) -> Usage {
    Usage { input, output, cached, cost: None }
}

#[tokio::test]
async fn anthropic() {
    let e = Empresa::abrir().await;
    let m = Model::new(Anthropic::new("k", "claude-opus-5-6").effort("low").url(&e.url));
    let (a, uno, dos) = vuelta(&e, &m, r#"{"model":"claude-opus-5-6","stop_reason":"tool_use","content":[{"type":"thinking","thinking":"","signature":"s"},{"type":"text","text":"Veo."},{"type":"tool_use","id":"t1","name":"precio","input":{"x":1}}],"usage":{"input_tokens":5,"cache_read_input_tokens":10,"output_tokens":2}}"#).await;
    assert_eq!((a.stop, a.message.text.as_str(), a.usage), (Stop::Tools, "Veo.", uso(15, 2, 10)));
    assert_eq!(a.message.calls, [Call { id: "t1".into(), name: "precio".into(), args: json!({"x": 1}) }]);
    assert_eq!(
        uno.to_string(),
        r#"{"model":"claude-opus-5-6","max_tokens":16000,"cache_control":{"type":"ephemeral"},"fallbacks":"default","system":"Vendes pan.","messages":[{"role":"user","content":[{"type":"text","text":"Hola"}]}],"tools":[{"name":"precio","description":"El precio.","input_schema":{"type":"object","properties":{},"required":[],"additionalProperties":false}}],"output_config":{"effort":"low"}}"#
    );
    assert_eq!(dos["messages"][1]["content"][0], json!({"type":"thinking","thinking":"","signature":"s"}));
    assert_eq!(dos["messages"][2], json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"40","is_error":false}]}));
    let v = e.vistas.lock().unwrap();
    assert_eq!((v[0].0.as_str(), &v[0].1["x-api-key"], &v[0].1["anthropic-version"]), ("/v1/messages", &"k".parse().unwrap(), &"2026-10-21".parse().unwrap()));
}

#[tokio::test]
async fn openai() {
    let e = Empresa::abrir().await;
    let m = Model::new(OpenAi::new("k", "m").url(&e.url));
    let (a, uno, dos) = vuelta(&e, &m, r#"{"model":"m","status":"completed","output":[{"type":"reasoning","id":"r1","encrypted_content":"e"},{"type":"function_call","call_id":"c1","name":"precio","arguments":"{}"}],"usage":{"input_tokens":5,"output_tokens":2,"input_tokens_details":{"cached_tokens":1}}}"#).await;
    assert_eq!((a.stop, a.usage), (Stop::Tools, uso(5, 2, 1)));
    assert_eq!(
        uno.to_string(),
        r#"{"model":"m","instructions":"Vendes pan.","input":[{"role":"user","content":"Hola"}],"max_output_tokens":16000,"store":false,"include":["reasoning.encrypted_content"],"tools":[{"type":"function","name":"precio","description":"El precio.","parameters":{"type":"object","properties":{},"required":[],"additionalProperties":false},"strict":false}]}"#
    );
    assert_eq!(
        dos["input"].to_string(),
        r#"[{"role":"user","content":"Hola"},{"type":"reasoning","id":"r1","encrypted_content":"e"},{"type":"function_call","call_id":"c1","name":"precio","arguments":"{}"},{"type":"function_call_output","call_id":"c1","output":"40"}]"#
    );
}

#[tokio::test]
async fn gemini() {
    let e = Empresa::abrir().await;
    let m = Model::new(Gemini::new("k", "m").url(&e.url));
    let (a, uno, dos) = vuelta(&e, &m, r#"{"model":"m","status":"requires_action","steps":[{"type":"thought","signature":"s"},{"type":"function_call","id":"f1","name":"precio","arguments":{}}],"usage":{"total_input_tokens":5,"total_output_tokens":2,"total_thought_tokens":3}}"#).await;
    assert_eq!((a.stop, a.usage), (Stop::Tools, uso(5, 5, 0)));
    assert_eq!(
        uno.to_string(),
        r#"{"model":"m","input":[{"type":"user_input","content":[{"type":"text","text":"Hola"}]}],"store":false,"system_instruction":"Vendes pan.","generation_config":{"max_output_tokens":16000},"tools":[{"type":"function","name":"precio","description":"El precio.","parameters":{"type":"object","properties":{},"required":[],"additionalProperties":false}}]}"#
    );
    assert_eq!(
        dos["input"].to_string(),
        r#"[{"type":"user_input","content":[{"type":"text","text":"Hola"}]},{"type":"thought","signature":"s"},{"type":"function_call","id":"f1","name":"precio","arguments":{}},{"type":"function_result","name":"precio","call_id":"f1","result":[{"type":"text","text":"40"}]}]"#
    );
}

#[tokio::test]
async fn openrouter() {
    let e = Empresa::abrir().await;
    let m = Model::new(OpenRouter::new("k", "a/m").url(&e.url));
    let (a, uno, dos) = vuelta(&e, &m, r#"{"model":"a/m","choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"reasoning_details":[{"type":"reasoning.encrypted","data":"e"}],"tool_calls":[{"id":"c1","type":"function","function":{"name":"precio","arguments":"{}"}}]}}],"usage":{"prompt_tokens":5,"completion_tokens":2,"cost":0.00001234}}"#).await;
    assert_eq!((a.stop, a.usage), (Stop::Tools, Usage { cost: Some(12_340), ..uso(5, 2, 0) }));
    assert_eq!(
        uno.to_string(),
        r#"{"model":"a/m","messages":[{"role":"system","content":"Vendes pan."},{"role":"user","content":"Hola"}],"max_completion_tokens":16000,"tools":[{"type":"function","function":{"name":"precio","description":"El precio.","parameters":{"type":"object","properties":{},"required":[],"additionalProperties":false}}}]}"#
    );
    assert_eq!(dos["messages"][1]["reasoning_details"], json!([{"type":"reasoning.encrypted","data":"e"}]));
    assert_eq!(dos["messages"][2], json!({"role":"tool","tool_call_id":"c1","content":"40"}));
}

fn eventos(datos: &[&str]) -> String {
    datos.iter().fold(": saludo\n\n".to_string(), |o, d| o + &format!("event: x\r\ndata: {d}\r\n\r\n"))
}

/// What was heard, and the answer.
async fn oir(e: &Empresa, m: &Model, datos: &[&str]) -> (Vec<String>, Result<Answer, Fault>) {
    e.dira(200, eventos(datos));
    let dicho = Mutex::new(vec![]);
    let r = m
        .stream(
            &pregunta(),
            &mut Ear::new(|t| {
                dicho.lock().unwrap().push(t);
                async { true }
            }),
        )
        .await;
    assert_eq!(e.vistas.lock().unwrap().last().unwrap().2["stream"], true);
    (dicho.into_inner().unwrap(), r)
}

const DE_ANTHROPIC: [&str; 16] = [
    r#"{"type":"message_start","message":{"model":"claude-opus-5-6","content":[],"stop_reason":null,"usage":{"input_tokens":5,"cache_read_input_tokens":10,"output_tokens":1}}}"#,
    r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
    r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#,
    r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"s"}}"#,
    r#"{"type":"content_block_stop","index":0}"#,
    r#"{"type":"ping"}"#,
    r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
    r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Ñan"}}"#,
    r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"dú."}}"#,
    r#"{"type":"content_block_stop","index":1}"#,
    r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t1","name":"precio","input":{}}}"#,
    r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"x\""}}"#,
    r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":":1}"}}"#,
    r#"{"type":"content_block_stop","index":2}"#,
    r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}"#,
    r#"{"type":"message_stop"}"#,
];

#[tokio::test]
async fn cada_empresa_escribe_de_a_poco() {
    let e = Empresa::abrir().await;
    let (dicho, a) = oir(&e, &Model::new(Anthropic::new("k", "claude-opus-5-6").url(&e.url)), &DE_ANTHROPIC).await;
    let a = a.unwrap();
    assert_eq!(dicho, ["Ñan", "dú."]);
    assert_eq!((a.stop, a.message.text.as_str(), a.usage), (Stop::Tools, "Ñandú.", uso(15, 9, 10)));
    let crudo = json!([{"type":"thinking","thinking":"","signature":"s"},{"type":"text","text":"Ñandú."},{"type":"tool_use","id":"t1","name":"precio","input":{"x":1}}]);
    assert_eq!(a.message.raw, Some(Raw { by: "anthropic".into(), json: crudo }));

    let e = Empresa::abrir().await;
    let (dicho, a) = oir(&e, &Model::new(OpenAi::new("k", "m").url(&e.url)), &[
        r#"{"type":"response.created","response":{"status":"in_progress","output":[]}}"#,
        r#"{"type":"response.output_text.delta","item_id":"i","output_index":0,"content_index":0,"delta":"Ho"}"#,
        r#"{"type":"response.output_text.delta","item_id":"i","output_index":0,"content_index":0,"delta":"la"}"#,
        r#"{"type":"response.completed","response":{"model":"m","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"Hola"}]}],"usage":{"input_tokens":5,"output_tokens":2}}}"#,
    ]).await;
    let a = a.unwrap();
    assert_eq!((dicho, a.message.text.as_str(), a.usage), (vec!["Ho".into(), "la".into()], "Hola", uso(5, 2, 0)));

    let e = Empresa::abrir().await;
    let (dicho, a) = oir(&e, &Model::new(Gemini::new("k", "m").url(&e.url)), &[
        r#"{"interaction":{"id":"v1","status":"in_progress"},"event_type":"interaction.created"}"#,
        r#"{"index":0,"step":{"type":"thought"},"event_type":"step.start"}"#,
        r#"{"index":0,"delta":{"signature":"s","type":"thought_signature"},"event_type":"step.delta"}"#,
        r#"{"index":1,"step":{"type":"model_output"},"event_type":"step.start"}"#,
        r#"{"index":1,"delta":{"text":"Ho","type":"text"},"event_type":"step.delta"}"#,
        r#"{"index":1,"delta":{"text":"la","type":"text"},"event_type":"step.delta"}"#,
        r#"{"index":2,"step":{"id":"f1","type":"function_call","name":"precio","arguments":{}},"event_type":"step.start"}"#,
        r#"{"index":2,"delta":{"arguments":"{\"x\":","type":"arguments_delta"},"event_type":"step.delta"}"#,
        r#"{"index":2,"delta":{"arguments":"1}","type":"arguments_delta"},"event_type":"step.delta"}"#,
        r#"{"interaction":{"model":"m","status":"requires_action","usage":{"total_input_tokens":5,"total_output_tokens":2}},"event_type":"interaction.completed"}"#,
        "[DONE]",
    ]).await;
    let a = a.unwrap();
    assert_eq!((dicho, a.stop), (vec!["Ho".into(), "la".into()], Stop::Tools));
    assert_eq!(
        a.message.raw.unwrap().json.to_string(),
        r#"[{"type":"thought","signature":"s"},{"type":"model_output","content":[{"type":"text","text":"Hola"}]},{"id":"f1","type":"function_call","name":"precio","arguments":{"x":1}}]"#
    );

    let e = Empresa::abrir().await;
    let (dicho, a) = oir(&e, &Model::new(OpenRouter::new("k", "a/m").url(&e.url)), &[
        r#"{"model":"a/m","choices":[{"index":0,"delta":{"role":"assistant","content":"","reasoning_details":[{"type":"reasoning.encrypted","data":"e"}]}}]}"#,
        r#"{"model":"a/m","choices":[{"index":0,"delta":{"content":"Ho"}}]}"#,
        r#"{"model":"a/m","choices":[{"index":0,"delta":{"content":"la"}}]}"#,
        r#"{"model":"a/m","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"c1","type":"function","function":{"name":"precio","arguments":""}}]}}]}"#,
        r#"{"model":"a/m","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
        r#"{"model":"a/m","choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
        r#"{"model":"a/m","choices":[],"usage":{"prompt_tokens":5,"completion_tokens":2}}"#,
        "[DONE]",
    ]).await;
    let a = a.unwrap();
    assert_eq!((dicho, a.stop, a.message.text.as_str(), a.usage), (vec!["Ho".into(), "la".into()], Stop::Tools, "Hola", uso(5, 2, 0)));
    assert_eq!(a.message.calls, [Call { id: "c1".into(), name: "precio".into(), args: json!({}) }]);
    assert_eq!(a.message.raw.unwrap().json["reasoning_details"], json!([{"type":"reasoning.encrypted","data":"e"}]));
}

#[tokio::test]
async fn una_respuesta_cortada_nunca_cuenta() {
    let e = Empresa::abrir().await;
    let m = Model::new(Anthropic::new("secreta", "claude-opus-5-6").url(&e.url));
    let mut medias = DE_ANTHROPIC[..8].to_vec();
    assert_eq!(oir(&e, &m, &medias).await.1.unwrap_err().reason, Reason::Down);
    medias.push(r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#);
    assert_eq!(oir(&e, &m, &medias).await.1.unwrap_err(), Fault::new(Reason::Busy, "Overloaded"));
    // Half an argument never reaches the tool...
    let mut rota = DE_ANTHROPIC.to_vec();
    rota.remove(12);
    assert_eq!(oir(&e, &m, &rota).await.1.unwrap_err().reason, Reason::Reply);
    // Whoever listens can stop it...
    e.dira(200, eventos(&DE_ANTHROPIC));
    let mut veces = 0;
    let r = m
        .stream(
            &pregunta(),
            &mut Ear::new(|_| {
                veces += 1;
                async { false }
            }),
        )
        .await;
    assert_eq!((r.unwrap_err().reason, veces), (Reason::Stopped, 1));
}

#[tokio::test]
async fn el_respaldo_entra_solo_si_nadie_oyo_nada() {
    let (uno, dos) = (Empresa::abrir().await, Empresa::abrir().await);
    let m = Model::new(Anthropic::new("secreta", "m").url(&uno.url)).or(Model::new(Gemini::new("g", "m").url(&dos.url)));
    let sano = r#"{"status":"completed","steps":[{"type":"model_output","content":[{"type":"text","text":"Hola"}]}]}"#;
    uno.dira(429, r#"{"error":{"message":"despacio"}}"#);
    dos.dira(200, sano);
    assert_eq!(m.say("Hola").await.unwrap(), "Hola");
    uno.dira(401, r#"{"error":{"message":"clave mala"}}"#);
    assert_eq!(m.say("Hola").await.unwrap_err(), Fault::new(Reason::Key, "401: clave mala"));
    dos.dira(200, sano);
    let (dicho, r) = oir(&uno, &m, &DE_ANTHROPIC[..8]).await;
    assert_eq!((dicho.len(), r.unwrap_err().reason), (1, Reason::Down));
    // Nobody is there...
    let solo = Model::new(OpenAi::new("secreta", "m").url("http://127.0.0.1:1"));
    let f = solo.say("Hola").await.unwrap_err();
    assert!(f.reason == Reason::Down && !f.detail.contains("secreta"), "{f}");
    assert_eq!(Model::new(OpenAi::new("k", "m").url("http://ejemplo.test")).say("Hola").await.unwrap_err().reason, Reason::Request);
}

#[tokio::test(start_paused = true)]
async fn volver_a_preguntar() {
    struct Lleno(std::sync::atomic::AtomicU32);
    impl stroma::ai::Provider for Lleno {
        async fn answer(&self, _: &Request, _: &mut Ear<'_>) -> Result<Answer, Fault> {
            if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 { Err(Fault::new(Reason::Busy, "lleno")) } else { Ok(Answer::say("Ya.")) }
        }
    }
    assert_eq!(Model::new(Lleno(0.into())).retry(2).say("Hola").await.unwrap(), "Ya.");
    assert!(Model::new(Lleno(0.into())).retry(1).say("Hola").await.is_err());
}

#[tokio::test]
async fn cada_empresa_recibe_las_imagenes_a_su_manera() {
    let foto = Image::of(&[0xff, 0xd8, 0xff, 0xe0]).unwrap();
    assert_eq!((foto.mime.as_str(), foto.data.as_str()), ("image/jpeg", "/9j/4A=="));
    assert_eq!(Image::of(b"\x89PNG\r\n\x1a\n").unwrap().mime, "image/png");
    assert_eq!(Image::of(b"RIFF0000WEBPVP8 ").unwrap().mime, "image/webp");
    assert!(Image::of(b"<svg>").is_err());
    let e = Empresa::abrir().await;
    for m in [
        Model::new(Anthropic::new("k", "m").url(&e.url)),
        Model::new(OpenAi::new("k", "m").url(&e.url)),
        Model::new(Gemini::new("k", "m").url(&e.url)),
        Model::new(OpenRouter::new("k", "m").url(&e.url)),
    ] {
        assert!(m.say(Message::user("¿Qué es?").image(foto.clone())).await.is_err());
    }
    let texto = |t: &str| json!({"type": t, "text": "¿Qué es?"});
    let url = "data:image/jpeg;base64,/9j/4A==";
    assert_eq!(
        e.vista(0)["messages"][0]["content"],
        json!([{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"/9j/4A=="}}, texto("text")])
    );
    assert_eq!(e.vista(1)["input"][0]["content"], json!([{"type":"input_image","image_url":url}, texto("input_text")]));
    assert_eq!(e.vista(2)["input"][0]["content"], json!([{"type":"image","mime_type":"image/jpeg","data":"/9j/4A=="}, texto("text")]));
    assert_eq!(e.vista(3)["messages"][0]["content"], json!([texto("text"), {"type":"image_url","image_url":{"url":url}}]));
}

#[tokio::test]
async fn un_dato_con_su_forma() {
    let m = Model::script([Answer::say("no"), Answer::say(r#"{"reason":"ok","pass":true}"#)]);
    assert!(m.extract::<Opinion>("", "¿Bien?").await.unwrap().pass);
    let m = Model::script([Answer::say("no"), Answer::say("no")]);
    assert_eq!(m.extract::<Opinion>("", "¿Bien?").await.unwrap_err().reason, Reason::Reply);
    let e = Empresa::abrir().await;
    assert!(Model::new(OpenAi::new("k", "m").url(&e.url)).extract::<Opinion>("Juzga.", "¿Bien?").await.is_err());
    // The reason goes first, so that the model thinks before it decides...
    let s = e.vista(0)["text"]["format"]["schema"].to_string();
    assert!(s.find("reason").unwrap() < s.find("pass").unwrap() && s.contains(r#""additionalProperties":false"#), "{s}");
}

#[tokio::test]
async fn los_vectores_llegan_en_su_orden() {
    let e = Empresa::abrir().await;
    let m = Embedder::openai("k", "text-embedding-3-small").size(2).url(&format!("{}/v1", e.url));
    e.dira(200, r#"{"data":[{"index":1,"embedding":[0,2]},{"index":0,"embedding":[3,4]}]}"#);
    let v = m.documents(&["uno", "dos"]).await.unwrap();
    assert_eq!((v[0].numbers(), v[1].numbers()), (&[0.6, 0.8][..], &[0.0, 1.0][..]));
    assert_eq!(e.vista(0), json!({"model": "text-embedding-3-small", "input": ["uno", "dos"], "encoding_format": "float", "dimensions": 2}));
    assert_eq!(e.vistas.lock().unwrap()[0].0, "/v1/embeddings");
    // One is missing, or is not a vector...
    for mala in [r#"{"data":[{"index":0,"embedding":[1,0]}]}"#, r#"{"data":[{"index":0,"embedding":[1,0]},{"index":1,"embedding":[0,0]}]}"#] {
        e.dira(200, mala);
        assert_eq!(m.documents(&["uno", "dos"]).await.unwrap_err().reason, Reason::Reply);
    }
    assert_eq!(m.query("  ").await.unwrap_err().reason, Reason::Request);
    // Many texts go in several requests.
    let muchos = vec!["pan"; 150];
    for n in [100, 50] {
        e.dira(200, json!({"data": (0..n).map(|i| json!({"index": i, "embedding": [1, i]})).collect::<Vec<_>>()}).to_string());
    }
    assert_eq!(m.documents(&muchos).await.unwrap().len(), 150);
}

#[tokio::test]
async fn gemini_sabe_si_es_pregunta_o_documento() {
    let e = Empresa::abrir().await;
    let respuesta = r#"{"embeddings":[{"values":[1,0]}]}"#;
    let nuevo = Embedder::gemini("k", "gemini-embedding-2").size(768).url(&format!("{}/v1beta", e.url));
    let viejo = Embedder::gemini("k", "gemini-embedding-001").url(&format!("{}/v1beta", e.url));
    for _ in 0..4 {
        e.dira(200, respuesta);
    }
    nuevo.query("pan").await.unwrap();
    nuevo.documents(&["pan"]).await.unwrap();
    viejo.query("pan").await.unwrap();
    viejo.documents(&["pan"]).await.unwrap();
    let texto = |i| e.vista(i)["requests"][0]["content"]["parts"][0]["text"].as_str().unwrap().to_string();
    assert_eq!([texto(0), texto(1), texto(2)], ["task: search result | query: pan", "title: none | text: pan", "pan"]);
    assert_eq!(e.vista(0)["requests"][0]["embedContentConfig"], json!({"outputDimensionality": 768}));
    assert_eq!(e.vista(3)["requests"][0]["embedContentConfig"], json!({"taskType": "RETRIEVAL_DOCUMENT"}));
    assert_eq!(e.vistas.lock().unwrap()[0].0, "/v1beta/models/gemini-embedding-2:batchEmbedContents");
}

#[test]
fn lo_que_cobraron_solo_se_suma_si_todos_lo_dicen() {
    let con = |c: Option<u64>| Usage { cost: c, ..uso(10, 1, 0) };
    assert_eq!((con(Some(5)) + con(Some(7))).cost, Some(12));
    assert_eq!((con(Some(5)) + con(None)).cost, None);
    assert_eq!((Usage::default() + con(Some(5))).cost, Some(5));
    assert_eq!(con(Some(1_500_000)).dollars(), Some(0.0015));
    // What was saved before this field is still read...
    let vieja: Usage = serde_json::from_str(r#"{"input":1,"output":2,"cached":0}"#).unwrap();
    assert_eq!(vieja.cost, None);
}
