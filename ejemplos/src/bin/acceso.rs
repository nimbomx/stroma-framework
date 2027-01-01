//! Una página privada detrás de las pantallas de Stroma: entrar, registrarse y recuperar la contraseña, por correo.
//! `cargo run -p ejemplos --bin acceso` y abre http://localhost:8080. Sin `CORREO_URL`, los correos salen en la terminal.

use std::process::ExitCode;

use stroma::Program;
use stroma::auth::{self, Accounts, Identity, Rules, Screens, User};
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, Secret, env, env_or};
use stroma::db::{Migrations, migrate};
use stroma::mail::{Mail, Mailer};
use stroma::prelude::*;
use stroma::queue::{self, Queue, Worker};
use stroma::ui::{Palette, Theme};

/// Cualquiera puede registrarse, y un miembro puede leer.
pub fn reglas(origen: &str) -> Rules {
    Rules::new(origen).role("miembro", &["leer"]).sign_up("miembro")
}

/// Los colores del proyecto. Lo que no digas queda como lo usa Blood.
pub fn tema() -> Theme {
    Theme { light: Palette { accent: 0x1d4ed8, ..Palette::LIGHT }, dark: Palette { accent: 0x3b82f6, ..Palette::DARK }, ..Theme::default() }
}

pub fn tablas() -> Vec<Migrations> {
    vec![auth::migrations(), queue::migrations()]
}

fn carta(a: &User, enlace: &str) -> Mail {
    Mail {
        to: a.email.clone(),
        subject: "Cambia tu contraseña".into(),
        text: format!("Hola, {}:\n\nAbre este enlace en la próxima hora:\n{enlace}", a.name),
        ..Default::default()
    }
}

/// Las cuentas, que escriben a quien olvida su contraseña. La cola manda la carta, así que la persona no espera al servidor de correo.
pub fn cuentas(db: &Db, cola: &Queue, origen: &str) -> Accounts {
    let sin = Accounts::new(db, reglas(origen));
    let (cola, pantallas) = (cola.clone(), Screens::new(&sin, "Mi proyecto"));
    sin.on_reset(move |persona, llave| {
        let (cola, enlace) = (cola.clone(), pantallas.reset_link(&llave));
        async move {
            if let Err(e) = Mailer::later(&cola, &carta(&persona, &enlace)).await {
                stroma::tracing::error!("no se pudo encolar un correo: {e}");
            }
        }
    })
}

struct Privada;

/// Una página privada
#[api(guard = Identity)]
impl Privada {
    #[get("/")]
    async fn inicio(&self, yo: Identity) -> String {
        format!("Hola, {}", yo.user.name)
    }
}

pub fn app(cuentas: &Accounts) -> App {
    let pantallas = Screens::new(cuentas, "Mi proyecto").theme(&tema());
    App::new("Mi proyecto").mount("/", Privada.guard(pantallas.door())).mount("/acceso", pantallas)
}

async fn correr() -> Outcome {
    let db = Db::open("sqlite:acceso.sqlite").await?;
    migrate(&db, &tablas()).await?;
    let cola = Queue::sql(&db);
    let cartero = match env::<Secret>("CORREO_URL") {
        Ok(url) => Mailer::smtp(url.expose(), &env::<String>("CORREO_REMITENTE")?)?,
        Err(_) => Mailer::terminal(),
    };
    let trabajador = Worker::new(cola.clone()).on(cartero.deliver());
    let app = app(&cuentas(&db, &cola, &env_or("ORIGEN", "http://localhost:8080".to_string())?));
    Program::new().serve(app, "127.0.0.1:8080").task(|alto| trabajador.run(alto)).run().await?;
    Ok(())
}

/// Una página privada, en http://localhost:8080
#[derive(Parser)]
struct Nada {}

fn main() -> ExitCode {
    command::run(|_: Nada| correr())
}

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn una_persona_se_registra_olvida_su_clave_y_vuelve() {
    use stroma::testing::{Answer, Web, databases};
    const SITIO: &str = "http://acceso.test";
    fn a(r: &Answer) -> &str {
        r.header("location")
    }
    fn galleta(r: &Answer) -> String {
        r.header("set-cookie").split(';').next().unwrap().into()
    }
    for db in databases("acceso").await {
        migrate(&db, &tablas()).await.unwrap();
        let cola = Queue::sql(&db);
        let cuentas = cuentas(&db, &cola, SITIO);
        let web = Web::new(app(&cuentas));
        let enviar = |ruta: &str, forma: &[(&str, &str)], g: &str| web.post(ruta).header("origin", SITIO).header("cookie", g).form(forma).send();
        assert_eq!(a(&web.get("/?de=1").send().await), "/acceso/entrar?volver=%2F%3Fde%3D1");
        assert!(web.get("/acceso/estilos.css").send().await.text().contains("#1d4ed8"));

        let alta =
            enviar("/acceso/registro", &[("nombre", "Ana"), ("correo", "ana@acceso.test"), ("clave", "una frase larga"), ("volver", "//malo.test")], "").await;
        assert_eq!((alta.status, a(&alta)), (303, "/"));
        let ana = galleta(&alta);
        assert_eq!(web.get("/").header("cookie", &ana).send().await.text(), "Hola, Ana");
        assert_eq!(a(&enviar("/acceso/salir", &[], &ana).await), "/acceso/entrar");
        assert_eq!(web.get("/").header("cookie", &ana).send().await.status, 303);

        enviar("/acceso/olvide", &[("correo", "ana@acceso.test")], "").await;
        let cartero = Mailer::kept();
        Worker::new(cola).on(cartero.deliver()).drain().await.unwrap();
        let carta = cartero.sent()[0].text.clone();
        let llave = carta.split_once("llave=").unwrap().1;
        let nueva = [("llave", llave), ("nueva", "otra frase larga")];
        assert_eq!(a(&enviar("/acceso/restablecer", &nueva, "").await), "/acceso/entrar?clave=nueva");
        assert_eq!(enviar("/acceso/restablecer", &nueva, "").await.status, 401);
        let entra = |clave| enviar("/acceso/entrar", &[("correo", "ana@acceso.test"), ("clave", clave)], "");
        assert_eq!((entra("una frase larga").await.status, entra("otra frase larga").await.status), (401, 303));

        // Una contraseña temporal se cambia antes de abrir la página...
        cuentas.create("beto@acceso.test", "Beto", "miembro", "temporal-de-beto", true).await.unwrap();
        let beto = galleta(&enviar("/acceso/entrar", &[("correo", "beto@acceso.test"), ("clave", "temporal-de-beto")], "").await);
        assert!(a(&web.get("/").header("cookie", &beto).send().await).starts_with("/acceso/clave"));
        assert_eq!(enviar("/acceso/clave", &[("actual", "temporal-de-beto"), ("nueva", "una frase larga")], &beto).await.status, 303);
        assert_eq!(web.get("/").header("cookie", &beto).send().await.status, 303);
        let beto = galleta(&enviar("/acceso/entrar", &[("correo", "beto@acceso.test"), ("clave", "una frase larga")], "").await);
        assert_eq!(web.get("/").header("cookie", &beto).send().await.text(), "Hola, Beto");
    }
}
