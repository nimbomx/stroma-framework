//! Files: the same rules in a folder, in memory and in a bucket.
//!
//! The bucket needs `STROMA_PRUEBAS_S3=http://127.0.0.1:9000`: a server with the bucket `stroma-pruebas`, and the key and the secret
//! `stromapruebas`. `STROMA_PRUEBAS_S3_REGION` says its region, `us-east-1` if it is missing. Without them, only the folder and memory run.

use std::path::PathBuf;

use stroma::axum::body::to_bytes;
use stroma::axum::http::HeaderMap;
use stroma::command::Secret;
use stroma::files::{Files, FilesError, S3};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Carpeta(PathBuf);
impl Carpeta {
    fn nueva(nombre: &str) -> Self {
        let c = std::env::temp_dir().join(format!("stroma-archivos-{nombre}-{}", std::process::id()));
        std::fs::create_dir_all(&c).unwrap();
        Self(c)
    }
}
impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn s3(endpoint: &str, bucket: &str, secret: &str) -> Files {
    let region = std::env::var("STROMA_PRUEBAS_S3_REGION").unwrap_or("us-east-1".into());
    Files::s3(S3 { region, bucket: bucket.into(), key: "stromapruebas".into(), secret: Secret::new(secret), endpoint: Some(endpoint.into()) }).unwrap()
}

async fn las_mismas_reglas(f: &Files, c: &Carpeta) {
    f.check().await.unwrap();
    let grande: Vec<u8> = (0..9_000_000u32).map(|i| (i % 251) as u8).collect();
    let (aqui, vuelta) = (c.0.join("aqui.mp4"), c.0.join("vuelta.mp4"));
    std::fs::write(&aqui, &grande).unwrap();

    f.put("a/uno.txt", "hola").await.unwrap();
    f.put("a/uno.txt", "").await.unwrap();
    assert_eq!((f.get("a/uno.txt").await.unwrap().unwrap().len(), f.size("a/uno.txt").await), (0, Ok(Some(0))));
    f.put_file("a/dos.mp4", &aqui).await.unwrap();
    assert_eq!(f.size("a/dos.mp4").await, Ok(Some(9_000_000)));
    assert!(f.get_file("a/dos.mp4", &vuelta).await.unwrap() && std::fs::read(&vuelta).unwrap() == grande);
    assert!(f.get("a/dos.mp4").await.unwrap().unwrap() == grande);

    f.put("a/b/tres.txt", "x").await.unwrap();
    f.put("ab.txt", "x").await.unwrap();
    assert_eq!(f.list("a").await.unwrap(), ["a/b/tres.txt", "a/dos.mp4", "a/uno.txt"]);
    assert!(f.list("").await.unwrap().contains(&"ab.txt".to_string()) && f.list("nada").await.unwrap().is_empty());
    assert!(matches!(f.list("../a").await, Err(FilesError::Key(_))));
    f.delete("a/b/tres.txt").await.unwrap();
    f.delete("ab.txt").await.unwrap();

    for clave in ["a/uno.txt", "a/dos.mp4", "a/dos.mp4"] {
        f.delete(clave).await.unwrap();
        assert_eq!((f.get(clave).await, f.size(clave).await, f.get_file(clave, &vuelta).await), (Ok(None), Ok(None), Ok(false)));
    }
    assert!(matches!(f.put("../fuera", "x").await, Err(FilesError::Key(_))) && f.get("a").await == Ok(None));
}

#[tokio::test]
async fn en_carpeta_en_memoria_y_en_un_bucket() {
    let c = Carpeta::nueva("reglas");
    las_mismas_reglas(&Files::memory(), &c).await;
    las_mismas_reglas(&Files::folder(c.0.join("dentro")), &c).await;
    if let Ok(url) = std::env::var("STROMA_PRUEBAS_S3") {
        let f = s3(&url, "stroma-pruebas", "stromapruebas").forever();
        las_mismas_reglas(&f, &c).await;
        // The bucket answers a thousand keys at a time.
        for i in 0..1005 {
            f.put(&format!("muchos/{i}.txt"), "x").await.unwrap();
        }
        assert_eq!(f.list("muchos").await.unwrap().len(), 1005);
        for k in f.list("muchos").await.unwrap() {
            f.delete(&k).await.unwrap();
        }
    }
}

#[tokio::test]
async fn un_video_se_pide_por_partes() {
    let c = Carpeta::nueva("partes");
    for f in [Files::memory(), Files::folder(&c.0).forever()] {
        f.put("v.mp4", "0123456789").await.unwrap();
        let pedir = async |rango: &str| {
            let mut h = HeaderMap::new();
            if !rango.is_empty() {
                h.insert("range", rango.parse().unwrap());
            }
            let r = f.serve("v.mp4", &h).await;
            let (estado, parte) = (r.status().as_u16(), r.headers().get("content-range").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default());
            assert!(estado == 416 || r.headers()["accept-ranges"] == "bytes" && r.headers()["content-type"] == "video/mp4");
            (estado, parte, String::from_utf8(to_bytes(r.into_body(), 100).await.unwrap().to_vec()).unwrap())
        };
        for (rango, estado, parte, cuerpo) in [
            ("", 200, "", "0123456789"),
            ("bytes=0-1", 206, "bytes 0-1/10", "01"),
            ("bytes=7-", 206, "bytes 7-9/10", "789"),
            ("bytes=8-99", 206, "bytes 8-9/10", "89"),
            ("bytes=-3", 206, "bytes 7-9/10", "789"),
            ("bytes=-99", 206, "bytes 0-9/10", "0123456789"),
            ("bytes=10-", 416, "bytes */10", ""),
            ("bytes=-0", 416, "bytes */10", ""),
            ("bytes=5-2", 200, "", "0123456789"),
            ("bytes=0-1,3-4", 200, "", "0123456789"),
        ] {
            assert_eq!(pedir(rango).await, (estado, parte.into(), cuerpo.into()), "{rango}");
        }
        assert_eq!(f.serve("no.mp4", &HeaderMap::new()).await.status(), 404);
        assert_eq!(f.serve("../v.mp4", &HeaderMap::new()).await.status(), 404);
        assert_eq!(f.link("v.mp4", 60), Ok(None));
    }
}

/// `curl`, as a browser with no keys. Returns the status and the body.
fn curl(args: &[&str]) -> (String, String) {
    let o = std::process::Command::new("curl").args(["-s", "-w", "\n%{http_code}"]).args(args).output().unwrap();
    let s = String::from_utf8(o.stdout).unwrap();
    let (cuerpo, estado) = s.rsplit_once('\n').unwrap();
    (estado.into(), cuerpo.into())
}

#[tokio::test]
async fn las_direcciones_firmadas_y_las_fallas_del_bucket() {
    let Ok(url) = std::env::var("STROMA_PRUEBAS_S3") else { return };
    let f = s3(&url, "stroma-pruebas", "stromapruebas");
    let sube = f.upload_link("l/uno.txt", 60).unwrap().unwrap();
    assert_eq!(curl(&["-X", "PUT", "-d", "x", "-H", "Content-Type: text/html", &sube]).0, "403");
    assert_eq!(curl(&["-X", "PUT", "-d", "directo", "-H", "Content-Type: text/plain; charset=utf-8", &sube]).0, "200");
    let r = f.serve("l/uno.txt", &HeaderMap::new()).await;
    assert_eq!(r.status(), 302);
    let baja = r.headers()["location"].to_str().unwrap();
    assert_eq!(curl(&[baja]), ("200".into(), "directo".into()));
    assert_eq!(curl(&["-H", "Range: bytes=0-1", baja]), ("206".into(), "di".into()));
    assert_eq!(curl(&[&baja.replace("uno", "dos")]).0, "403");
    let corta = f.link("l/uno.txt", 1).unwrap().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    assert_eq!(curl(&[&corta]).0, "403");
    f.delete("l/uno.txt").await.unwrap();

    let mal = s3(&url, "stroma-pruebas", "otro").check().await.unwrap_err().to_string();
    assert!(mal.contains("el secreto no corresponde") && !mal.contains("otro"), "{mal}");
    let f = s3(&url, "no-existe", "stromapruebas");
    assert!(f.check().await.unwrap_err().to_string().contains("no existe ese bucket") && f.get("a").await.is_err() && f.size("a").await.is_err());
}

/// A server that is busy as many times as it is told, and then accepts.
#[tokio::test]
async fn insiste_si_el_bucket_esta_ocupado() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        for estado in ["503 Slow Down", "500 Ay", "200 OK", "503 x", "503 x", "503 x"] {
            let (mut s, _) = l.accept().await.unwrap();
            let mut b = [0; 4096];
            let _ = s.read(&mut b).await.unwrap();
            s.write_all(format!("HTTP/1.1 {estado}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        }
    });
    let f = s3(&url, "b", "s");
    f.put("a.txt", "x").await.unwrap();
    assert!(matches!(f.put("a.txt", "x").await, Err(FilesError::Down(_))));
}
