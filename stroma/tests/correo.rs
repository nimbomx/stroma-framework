//! Mail: what is refused, what goes through the queue, and a real conversation with a server.

use std::sync::Arc;

use stroma::db::migrate;
use stroma::mail::{Mail, Mailer, Undelivered};
use stroma::prelude::*;
use stroma::queue::{self, Counts, Queue, Worker};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

fn carta(to: &str) -> Mail {
    Mail { to: to.into(), subject: "¡Hola, Ñandú!\r\nBcc: otro@malo.test".into(), text: "Año nuevo\n.\nfin".into(), ..Mail::default() }
}

#[tokio::test]
async fn sale_por_la_cola_y_lo_imposible_se_descarta() {
    let db = Db::memory().await;
    migrate(&db, &[queue::migrations()]).await.unwrap();
    let (q, correo) = (Queue::sql(&db), Mailer::kept());
    let w = Worker::new(q.clone()).on(correo.deliver());
    for a in ["ana@uno.example", "ana@uno.example>,<otro@malo.test", "sin arroba"] {
        Mailer::later(&q, &carta(a)).await.unwrap();
    }
    assert_eq!(w.drain().await.unwrap(), 3);
    assert_eq!(correo.sent().len(), 1);
    assert_eq!(q.counts().await.unwrap(), Counts { waiting: 0, running: 0, failed: 2 });
}

/// A server that says yes to everything, except to the address `nadie@`.
async fn servidor() -> (String, Arc<Mutex<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("smtp://127.0.0.1:{}", l.local_addr().unwrap().port());
    let visto = Arc::new(Mutex::new(String::new()));
    let v = visto.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let (r, mut w) = s.into_split();
            let mut lineas = BufReader::new(r).lines();
            w.write_all(b"220 hola\r\n").await.unwrap();
            let mut datos = false;
            while let Ok(Some(x)) = lineas.next_line().await {
                v.lock().await.push_str(&format!("{x}\n"));
                let di = match x.as_str() {
                    "." if datos => {
                        datos = false;
                        "250 ok"
                    }
                    _ if datos => continue,
                    "DATA" => {
                        datos = true;
                        "354 dale"
                    }
                    x if x.contains("nadie@") => "550 no existe",
                    x if x.contains("tarde@") => "451 luego",
                    _ => "250 ok",
                };
                w.write_all(format!("{di}\r\n").as_bytes()).await.unwrap();
            }
        }
    });
    (url, visto)
}

#[tokio::test]
async fn habla_con_un_servidor() {
    let (url, visto) = servidor().await;
    let correo = Mailer::smtp(&url, "Tienda <hola@tienda.example>").unwrap();
    correo.send(&carta("ana@uno.example")).await.unwrap();
    let v = visto.lock().await.clone();
    assert!(v.contains("RCPT TO:<ana@uno.example>") && v.contains("From: Tienda <hola@tienda.example>"), "{v}");
    // The subject cannot add a header...
    assert!(!v.contains("\nBcc:"), "{v}");
    assert!(matches!(correo.send(&carta("nadie@uno.example")).await, Err(Undelivered::Refused(_))));
    assert!(matches!(correo.send(&carta("tarde@uno.example")).await, Err(Undelivered::Retry(_))));
    assert!(matches!(Mailer::smtp("http://x", "a@b.example"), Err(Undelivered::Refused(_))));
}
