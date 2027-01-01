//! El video, con el FFmpeg de esta máquina. Sin él, estas pruebas pasan sin hacer nada.

use std::path::{Path, PathBuf};
use std::process::Command;

use stroma::video::{Ffmpeg, VideoError};

async fn ffmpeg() -> Option<Ffmpeg> {
    match Ffmpeg::find().await {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("sin probar: {e}");
            None
        }
    }
}
fn carpeta(n: &str) -> PathBuf {
    let c = std::env::temp_dir().join(format!("stroma-video-{n}-{}", std::process::id()));
    std::fs::create_dir_all(&c).unwrap();
    c
}
/// Dos segundos con sonido, y una ubicación escondida.
fn grabar(a: &Path, medida: &str) {
    let hecho = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc=size={medida}:rate=15:duration=2"), "-f", "lavfi", "-i", "sine=duration=2"])
        .args(["-metadata", "comment=SECRETO", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(a)
        .status()
        .unwrap();
    assert!(hecho.success());
}

#[tokio::test]
async fn un_video_sale_en_sus_tamanos_con_portada_y_sin_datos_ocultos() {
    let Some(f) = ffmpeg().await else { return };
    let c = carpeta("sale");
    let original = c.join("-original.mov");
    grabar(&original, "1280x720");
    let v = f.sides(&[240, 480, 1080]).convert(&original, &c.join("sale")).await.unwrap();
    assert!((1.9..2.3).contains(&v.seconds));
    assert_eq!(v.renditions.iter().map(|r| (r.width, r.height)).collect::<Vec<_>>(), [(426, 240), (852, 480), (1280, 720)]);
    for r in &v.renditions {
        let d = std::fs::read(&r.path).unwrap();
        let en = |que: &[u8]| d.windows(que.len()).position(|w| w == que);
        // El índice va antes que el video...
        assert!(en(b"moov").unwrap() < en(b"mdat").unwrap());
        assert_eq!(en(b"SECRETO"), None);
    }
    assert!(std::fs::read(&v.poster).unwrap().starts_with(b"\xff\xd8\xff"));
    std::fs::remove_dir_all(c).unwrap();
}

#[tokio::test]
async fn un_archivo_que_nombra_a_otros_no_se_abre() {
    let Some(f) = ffmpeg().await else { return };
    let c = carpeta("malo");
    let lista = c.join("lista.mp4");
    std::fs::write(&lista, "#EXTM3U\n#EXTINF:1,\nfile:///etc/passwd\n").unwrap();
    assert_eq!(f.convert(&lista, &c).await, Err(VideoError::Format));
    let roto = c.join("roto.mp4");
    std::fs::write(&roto, b"\0\0\0\x18ftypmp42nada").unwrap();
    assert!(matches!(f.convert(&roto, &c).await, Err(VideoError::Damaged(_))));
    std::fs::remove_dir_all(c).unwrap();
}
