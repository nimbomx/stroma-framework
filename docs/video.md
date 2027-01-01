# Video

Un video sale en MP4, en varios tamaños y con portada, para cualquier navegador. Léela al recibir video. Actívala con `stroma add video`, que enciende la característica `video`. Usa el FFmpeg del servidor: Stroma no lo trae.

## Tener FFmpeg

`stroma add video` pone sus comandos en los de tu proyecto, como `video check`. A mano se escribe así:

```rust ejemplos/src/bin/fotos.rs
/// El FFmpeg de esta máquina
#[command(subcommand)]
Ffmpeg(video::Command),
```

| Comando | Hace |
| --- | --- |
| `check` | Dice si está y si sabe escribir H.264 y AAC |
| `install` | Enseña el comando del gestor de paquetes, pregunta y lo corre. Con `--yes` no pregunta |

Sin una persona en la terminal ni `--yes`, `install` no instala nada. En un servidor limpio, FFmpeg ocupa unos cientos de MB. Para usar otro, di dónde en `FFMPEG`; `ffprobe` tiene que estar a su lado.

## Convertir

```rust ejemplos/src/bin/fotos.rs
let v = Ffmpeg::find().await?.sides(&[480, 720]).convert(&original, &carpeta).await?;
```

Acepta MP4, MOV, WebM y MKV. En la carpeta quedan `480.mp4`, `720.mp4` y `poster.jpg`. El número es el lado corto, así que un video vertical también sale bien. Los datos ocultos del original no pasan.

Hazlo en un trabajo de la [cola](colas.md), nunca en una petición: tarda y ocupa dos hilos, o los que digas en `Ffmpeg::threads`. Con `?`, un archivo dañado no se intenta otra vez, y un servidor sin FFmpeg sí.

En la página usa `<video controls preload="none" poster="...">`, para que el video no baje hasta que la persona lo pida. El servidor de los archivos tiene que respetar `Range`, o Safari no lo reproduce.
