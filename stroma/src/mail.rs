//! Mail by SMTP, right now or from the queue.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use lettre::message::{Mailbox, MultiPart};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::data;
use crate::queue::{Failed, Options, Queue, QueueError, Task};

/// A message for one person. `html` is optional, and `text` always goes, for who reads without it.
#[data]
#[derive(Default, PartialEq, Eq)]
pub struct Mail {
    /// The address of the person.
    pub to: String,
    /// What it is about.
    pub subject: String,
    /// The message.
    pub text: String,
    /// The same with a look.
    #[serde(default)]
    pub html: String,
    /// Where an answer goes, when it is not the sender.
    #[serde(default)]
    pub reply_to: String,
}

impl Task for Mail {
    const KIND: &'static str = "stroma.mail";
}

/// A mail was not delivered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Undelivered {
    /// It may work later.
    #[error("{0}")]
    Retry(String),
    /// It never will.
    #[error("{0}")]
    Refused(String),
}

impl From<Undelivered> for Failed {
    fn from(e: Undelivered) -> Self {
        match e {
            Undelivered::Retry(w) => Self::Retry(w),
            Undelivered::Refused(w) => Self::Discard(w),
        }
    }
}

/// Delivers mail. Cloning it is cheap, and every clone shares the connections.
#[derive(Clone)]
pub struct Mailer(Way);

#[derive(Clone)]
enum Way {
    Smtp(AsyncSmtpTransport<Tokio1Executor>, Mailbox),
    Terminal,
    Kept(Arc<Mutex<Vec<Mail>>>),
}

fn address(s: &str, what: &str) -> Result<Mailbox, Undelivered> {
    s.parse().map_err(|_| Undelivered::Refused(format!("{what} no es válida")))
}

impl Mailer {
    /// Sends through the server of `url`, such as `smtps://user:password@smtp.example.com`, as `from`, such as `Tienda <hola@tienda.example>`.
    /// `smtp://` asks the server for TLS before the password, except on `localhost`, where it uses none.
    pub fn smtp(url: &str, from: &str) -> Result<Self, Undelivered> {
        // The address carries a password, so the reason never repeats it...
        let bad = |_| Undelivered::Refused("la dirección del servidor de correo no es válida".into());
        let mut u = url::Url::parse(url).map_err(|_| bad(()))?;
        let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1"));
        if u.scheme() == "smtp" && !local {
            u.set_query(Some("tls=required"));
        }
        let t = AsyncSmtpTransport::<Tokio1Executor>::from_url(u.as_str()).map_err(|_| bad(()))?.timeout(Some(Duration::from_secs(20))).build();
        Ok(Self(Way::Smtp(t, address(from, "la dirección del remitente")?)))
    }

    /// Writes each mail in the log. For development only.
    pub fn terminal() -> Self {
        Self(Way::Terminal)
    }

    /// Keeps each mail instead of sending it. For tests.
    pub fn kept() -> Self {
        Self(Way::Kept(Arc::default()))
    }

    /// What `kept` has received.
    pub fn sent(&self) -> Vec<Mail> {
        match &self.0 {
            Way::Kept(all) => all.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            _ => vec![],
        }
    }

    /// Delivers a mail right now. In a request, prefer `later`.
    pub async fn send(&self, m: &Mail) -> Result<(), Undelivered> {
        // Built always, so that a wrong address fails in the tests too...
        let from = if let Way::Smtp(_, f) = &self.0 { f.clone() } else { address("nadie@localhost.local", "")? };
        let mut b = Message::builder().from(from).to(address(&m.to, "la dirección")?).subject(&m.subject);
        if !m.reply_to.is_empty() {
            b = b.reply_to(address(&m.reply_to, "la dirección de respuesta")?);
        }
        let built = if m.html.is_empty() { b.body(m.text.clone()) } else { b.multipart(MultiPart::alternative_plain_html(m.text.clone(), m.html.clone())) };
        let built = built.map_err(|e| Undelivered::Refused(e.to_string()))?;
        match &self.0 {
            Way::Terminal => tracing::info!("correo para {}\nAsunto: {}\n\n{}", m.to, m.subject, m.text),
            Way::Kept(all) => all.lock().unwrap_or_else(PoisonError::into_inner).push(m.clone()),
            Way::Smtp(t, _) => {
                // A wrong password is the only final answer that someone can still repair...
                t.send(built).await.map_err(|e| {
                    let login = e.status().is_some_and(|c| c.to_string().starts_with("53"));
                    let why = format!("el servidor de correo: {e}");
                    if e.is_permanent() && !login { Undelivered::Refused(why) } else { Undelivered::Retry(why) }
                })?;
            }
        }
        Ok(())
    }

    /// Leaves a mail in the queue. With the queue of a transaction, it goes out only if the transaction stays.
    pub async fn later(queue: &Queue, mail: &Mail) -> Result<(), QueueError> {
        queue.push(mail, Options::default()).await.map(drop)
    }

    /// What a worker does with each mail: `worker.on(mailer.deliver())`.
    pub fn deliver(&self) -> impl Fn(Mail) -> std::pin::Pin<Box<dyn Future<Output = Result<(), Failed>> + Send>> + Send + Sync + 'static {
        let me = self.clone();
        move |m| {
            let me = me.clone();
            Box::pin(async move { Ok(me.send(&m).await?) })
        }
    }
}
