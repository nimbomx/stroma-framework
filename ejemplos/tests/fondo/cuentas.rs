//! Notas que cada quien ve solo si son suyas, y cuentas que entran con otro servicio.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use stroma::auth::{self, Accounts, Fault, Identity, Rules};
use stroma::db::{Migrations, migrate};
use stroma::prelude::*;
use stroma::testing::{Web, databases};

#[data(row)]
pub struct Nota {
    pub id: i64,
    pub duenio: i64,
    pub texto: String,
}

#[data]
pub struct NuevaNota {
    pub texto: String,
}

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "Esa nota no existe.")]
    NoExiste,
    #[fail(from)]
    Permiso(Problem),
    #[fail(from)]
    Base(stroma::db::Error),
}

pub fn tablas() -> Vec<Migrations> {
    let notas = Migrations::new("notas")
        .step("notas", "CREATE TABLE notas (id {id}, duenio {int} NOT NULL, texto TEXT NOT NULL)")
        .step("identidades", "CREATE TABLE identidades (proveedor TEXT NOT NULL, clave TEXT NOT NULL, cuenta {int} NOT NULL, PRIMARY KEY (proveedor, clave))");
    vec![auth::migrations(), notas]
}

pub fn reglas(origen: &str) -> Rules {
    Rules::new(origen)
        .role("admin", &["notas:ver", "notas:escribir", "notas:todas"])
        .role("miembro", &["notas:ver", "notas:escribir"])
        .role("invitado", &["notas:ver"])
}

pub struct Notas {
    db: Db,
}

/// Notas
#[api(guard = Identity)]
impl Notas {
    /// Una nota tuya.
    #[get("/{id}")]
    async fn ver(&self, yo: Identity, id: i64) -> Result<Nota, Fallo> {
        self.mia(&yo, id).await
    }

    /// Escribe una nota.
    #[post("/", status = 201)]
    async fn escribir(&self, yo: Identity, nueva: NuevaNota) -> Result<Nota, Fallo> {
        yo.authorize("notas:escribir")?;
        Ok(sql!("INSERT INTO notas (duenio, texto) VALUES ({yo.user.id}, {nueva.texto}) RETURNING id, duenio, texto").one(&self.db).await?)
    }
}

impl Notas {
    /// La nota, si es de quien pregunta o si puede verlas todas.
    async fn mia(&self, yo: &Identity, id: i64) -> Result<Nota, Fallo> {
        let todas = yo.can("notas:todas");
        let fila = sql!("SELECT id, duenio, texto FROM notas WHERE id = {id} AND (duenio = {yo.user.id} OR {todas})").opt(&self.db).await?;
        fila.ok_or(Fallo::NoExiste)
    }
}

pub fn app(db: &Db, cuentas: &Accounts) -> App {
    App::new("Notas").mount("/cuenta", auth::Api::new(cuentas)).mount("/notas", Notas { db: db.clone() }.guard(cuentas.door().needs("notas:ver")))
}

/// Abre la sesión de alguien que otro servicio ya reconoció. `clave` es su id en ese servicio.
pub async fn entrar_con(cuentas: &Accounts, proveedor: &str, clave: &str, correo: &str, nombre: &str) -> Result<String, Fault> {
    let db = cuentas.db();
    if let Some(id) = sql!("SELECT cuenta FROM identidades WHERE proveedor = {proveedor} AND clave = {clave}").scalar_opt::<i64>(db).await? {
        return cuentas.open_session(id).await;
    }
    let id = db
        .tx(|tx| async move {
            let u = cuentas.within(&tx).create(correo, nombre, "miembro", &auth::secret(), false).await?;
            sql!("INSERT INTO identidades (proveedor, clave, cuenta) VALUES ({proveedor}, {clave}, {u.id})").exec(&tx).await?;
            Ok::<_, Fault>(u.id)
        })
        .await?;
    cuentas.open_session(id).await
}

/// Una cuenta nueva con ese papel, y la cookie de su sesión.
async fn sesion(cuentas: &Accounts, rol: &str) -> String {
    let u = cuentas
        .create(&format!("{rol}{}@notas.test", auth::secret().len() + cuentas.users().await.unwrap().len()), rol, rol, "una frase larga", false)
        .await
        .unwrap();
    let llave = cuentas.open_session(u.id).await.unwrap();
    cuentas.cookie(&llave).split(';').next().unwrap().to_string()
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn cada_quien_ve_lo_suyo() {
    use stroma::serde_json::json;
    for db in databases("fondo_cuentas").await {
        migrate(&db, &tablas()).await.unwrap();
        let cuentas = Accounts::new(&db, reglas("http://notas.test"));
        let web = Web::new(app(&db, &cuentas));
        let (ana, beto) = (sesion(&cuentas, "miembro").await, sesion(&cuentas, "miembro").await);
        let (jefa, visita) = (sesion(&cuentas, "admin").await, sesion(&cuentas, "invitado").await);

        let escribir = async |quien: &str| {
            web.post("/notas").header("cookie", quien).header("origin", "http://notas.test").json(json!({"texto": "Hola"})).send().await.status
        };
        let ver = async |quien: &str| web.get("/notas/1").header("cookie", quien).send().await.status;
        assert_eq!((escribir(&ana).await, escribir(&visita).await), (201, 403));
        assert_eq!(web.get("/notas/1").send().await.status, 401);
        assert_eq!((ver(&ana).await, ver(&beto).await, ver(&jefa).await), (200, 404, 200));

        let una = entrar_con(&cuentas, "github", "77", "caro@notas.test", "Caro").await.unwrap();
        let otra = entrar_con(&cuentas, "github", "77", "cambio@notas.test", "Caro").await.unwrap();
        let quien = async |k: &str| cuentas.session(k).await.unwrap().unwrap().user.id;
        assert_eq!(quien(&una).await, quien(&otra).await);
        // Un correo que ya tiene cuenta no se une solo, y no deja nada a medias...
        assert!(matches!(entrar_con(&cuentas, "github", "88", "caro@notas.test", "Otra").await, Err(Fault::EmailTaken)));
        assert_eq!(sql!("SELECT count(*) FROM identidades").scalar::<i64>(&db).await.unwrap(), 1);
    }
}

/// Trae una cuenta con la contraseña que ya tenía.
pub async fn traer(cuentas: &Accounts, correo: &str, nombre: &str, guardada: &str) -> Result<i64, Fault> {
    let u = cuentas.import(correo, nombre, "miembro", guardada).await?;
    Ok(u.id)
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn quien_viene_de_otro_sistema_entra_con_su_contrasena() {
    for db in databases("fondo_traer").await {
        migrate(&db, &tablas()).await.unwrap();
        let cuentas = Accounts::new(&db, reglas("http://notas.test"));
        // El ejemplo público de la documentación de PHP: `rasmuslerdorf`...
        traer(&cuentas, "ana@notas.test", "Ana", "$2y$07$BCryptRequires22Chrcte/VlQH0piJtjXl.0t1XkA8pw9dMXTpOq").await.unwrap();
        assert!(cuentas.sign_in("ana@notas.test", "rasmuslerdorf").await.is_ok());
        assert!(matches!(traer(&cuentas, "beto@notas.test", "Beto", "5f4dcc3b5aa765d61d8327deb882cf99").await, Err(Fault::BadHash)));
    }
}

/// Las direcciones de los negocios: su subdominio, y su dominio propio si tienen.
pub fn reglas_de_negocios(dominios: Arc<RwLock<HashSet<String>>>) -> Rules {
    Rules::new("https://citas.example").also("https://*.citas.example").also_if(move |origen| dominios.read().unwrap().contains(origen))
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn cada_negocio_entra_por_su_direccion() {
    let db = Db::memory().await;
    let dominios = Arc::new(RwLock::new(HashSet::new()));
    let web = Web::new(App::new("Citas").mount("/cuenta", auth::Api::new(&Accounts::new(&db, reglas_de_negocios(dominios.clone())))));
    let sale = async |negocio: &str| {
        let r = web.post("/cuenta/salir").header("origin", format!("https://{negocio}")).header("host", negocio).header("cookie", "__Host-sesion=x");
        r.send().await.status
    };
    assert_ne!(sale("uno.citas.example").await, 403);
    assert_eq!(sale("barberia.example").await, 403);
    dominios.write().unwrap().insert("https://barberia.example".into());
    assert_ne!(sale("barberia.example").await, 403);
}
