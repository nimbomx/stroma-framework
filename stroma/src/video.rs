//! Video that any browser plays, made with the FFmpeg of the server. Stroma does not carry it: it looks for it, and installs it only when a person says yes.
//!
//! One minute of video takes the processor for many seconds. Do it in a job of the queue, never in a request.

use std::ffi::{OsStr, OsString};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use clap::Subcommand;
use serde::Deserialize;

use crate::command::Outcome;
use crate::queue::Failed;

/// Why there is no video.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VideoError {
    /// This machine has no FFmpeg, or the path in `FFMPEG` is wrong.
    #[error("Este servidor no tiene FFmpeg. Instálalo con el comando `video install` de tu proyecto")]
    Missing,
    /// It is there, without the formats of the web.
    #[error("El FFmpeg de este servidor no sabe escribir {0}")]
    Incomplete(&'static str),
    /// It is not a video in MP4, MOV, WebM or MKV.
    #[error("no es un video MP4, MOV, WebM o MKV")]
    Format,
    /// FFmpeg could not read it.
    #[error("el video está dañado: {0}")]
    Damaged(String),
    /// It took longer than allowed.
    #[error("el video tardó demasiado")]
    TooLong,
    /// The disk, or a process that did not start.
    #[error("{0}")]
    Io(String),
}

impl From<std::io::Error> for VideoError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// In a job: what can work later is tried again, and a file that is wrong is not.
impl From<VideoError> for Failed {
    fn from(e: VideoError) -> Self {
        match e {
            VideoError::Format | VideoError::Damaged(_) | VideoError::TooLong => Self::Discard(e.to_string()),
            _ => Self::Retry(e.to_string()),
        }
    }
}

/// One size of a video, in MP4 with H.264 and AAC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendition {
    /// In pixels.
    pub width: u32,
    /// In pixels.
    pub height: u32,
    /// Where it was written.
    pub path: PathBuf,
}

/// What `convert` left in the folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    /// How long it lasts.
    pub seconds: f64,
    /// A JPEG of one moment, for before the person presses play.
    pub poster: PathBuf,
    /// From the smallest to the largest.
    pub renditions: Vec<Rendition>,
}

/// The FFmpeg of this machine, and how it is used. Cloning it is cheap.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    program: OsString,
    probe: OsString,
    sides: Vec<u32>,
    threads: u32,
    limit: Duration,
}

#[derive(Deserialize)]
struct Probed {
    streams: Vec<Stream>,
    format: Format,
}
#[derive(Deserialize)]
struct Stream {
    width: u32,
    height: u32,
    #[serde(default)]
    side_data_list: Vec<Side>,
}
#[derive(Deserialize)]
struct Side {
    #[serde(default)]
    rotation: f64,
}
#[derive(Deserialize)]
struct Format {
    #[serde(default)]
    duration: String,
}

impl Ffmpeg {
    /// The one in `FFMPEG`, or the one that the system finds by name. It fails when it is missing or cannot write for the web.
    pub async fn find() -> Result<Self, VideoError> {
        let program = std::env::var_os("FFMPEG").filter(|p| !p.is_empty()).unwrap_or_else(|| "ffmpeg".into());
        // They are installed together...
        let probe = Path::new(&program).with_file_name("ffprobe").into_os_string();
        let me = Self { program, probe, sides: vec![480, 720], threads: 2, limit: Duration::from_secs(30 * 60) };
        let can = me.ask(&me.program, ["-hide_banner", "-encoders"].map(Into::into).into()).await.map_err(|_| VideoError::Missing)?;
        for e in ["libx264", "aac"] {
            if !can.split_whitespace().any(|w| w == e) {
                return Err(VideoError::Incomplete(e));
            }
        }
        me.ask(&me.probe, vec!["-version".into()]).await.map_err(|_| VideoError::Missing)?;
        Ok(me)
    }
    /// The short side of each size: 480 and 720 pixels if you say nothing. A video is never made larger.
    pub fn sides(mut self, sides: &[u32]) -> Self {
        self.sides = sides.iter().copied().filter(|s| *s >= 2).collect();
        self.sides.sort_unstable();
        self.sides.dedup();
        self
    }
    /// How many threads it takes. Two, so that the site keeps the others.
    pub fn threads(mut self, n: u32) -> Self {
        self.threads = n.max(1);
        self
    }
    /// How long each size may take: half an hour.
    pub fn limit(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    async fn ask(&self, program: &OsStr, args: Vec<OsString>) -> Result<String, VideoError> {
        let run = tokio::process::Command::new(program).args(args).stdin(Stdio::null()).kill_on_drop(true).output();
        let out = tokio::time::timeout(self.limit, run).await.map_err(|_| VideoError::TooLong)??;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        Err(VideoError::Damaged(said.lines().last().unwrap_or("FFmpeg no dijo por qué").chars().take(200).collect()))
    }

    /// Writes in the folder `to` an MP4 for each size and a `poster.jpg`. The place, the date and the device of the original do not go in them.
    pub async fn convert(&self, original: &Path, to: &Path) -> Result<Converted, VideoError> {
        let from = input(original).await?;
        let mut args: Vec<OsString> = ["-v", "error", "-of", "json", "-select_streams", "v:0"].map(Into::into).into();
        args.extend(["-show_entries", "stream=width,height:stream_side_data=rotation:format=duration"].map(Into::into));
        args.extend(from.clone());
        let said = self.ask(&self.probe, args).await?;
        let p: Probed = serde_json::from_str(&said).map_err(|_| VideoError::Damaged("sin imagen".into()))?;
        let s = p.streams.first().filter(|s| s.width > 1 && s.height > 1).ok_or_else(|| VideoError::Damaged("sin imagen".into()))?;
        // A phone records on its side and writes how to turn it...
        let turned = s.side_data_list.iter().any(|d| (d.rotation.abs() % 180.0 - 90.0).abs() < 1.0);
        let (w, h) = if turned { (s.height, s.width) } else { (s.width, s.height) };
        let seconds: f64 = p.format.duration.parse().unwrap_or(0.0);

        tokio::fs::create_dir_all(to).await?;
        let short = w.min(h);
        let mut sides: Vec<u32> = self.sides.iter().copied().filter(|x| *x < short).collect();
        if self.sides.last().is_some_and(|l| short <= *l) || sides.is_empty() {
            sides.push(short);
        }
        let mut renditions = vec![];
        for side in sides {
            // H.264 only takes even sides...
            let fit = |x: u32| (u64::from(x) * u64::from(side) / u64::from(short)) as u32 / 2 * 2;
            let (width, height) = (fit(w), fit(h));
            let path = to.join(format!("{side}.mp4"));
            let mut args: Vec<OsString> = ["-nostdin", "-v", "error", "-y"].map(Into::into).into();
            args.extend(from.clone());
            let scale = format!("scale={width}:{height}:flags=lanczos,setsar=1");
            let threads = self.threads.to_string();
            args.extend(["-map", "0:v:0", "-map", "0:a:0?", "-map_metadata", "-1", "-map_chapters", "-1", "-vf", &scale].map(Into::into));
            args.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "26", "-pix_fmt", "yuv420p", "-threads", &threads].map(Into::into));
            // The index goes first, so that it starts to play before it arrives whole...
            args.extend(["-c:a", "aac", "-b:a", "128k", "-ac", "2", "-movflags", "+faststart", "-f", "mp4"].map(Into::into));
            args.push(file(&path));
            self.ask(&self.program, args).await?;
            renditions.push(Rendition { width, height, path });
        }

        let poster = to.join("poster.jpg");
        let best = renditions.last().map(|r| r.path.clone()).unwrap_or_default();
        let mut args: Vec<OsString> = ["-nostdin", "-v", "error", "-y", "-ss", &format!("{:.2}", (seconds / 2.0).min(1.0)), "-i"].map(Into::into).into();
        args.push(file(&best));
        args.extend(["-frames:v", "1", "-q:v", "5", "-f", "image2", "-update", "1"].map(Into::into));
        args.push(file(&poster));
        self.ask(&self.program, args).await?;
        Ok(Converted { seconds, poster, renditions })
    }
}

/// With its scheme, a name that starts with `-` is not taken as an option.
fn file(p: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(p);
    s
}

/// The format goes by the first bytes and is said to FFmpeg, which otherwise obeys files that name other files or addresses.
async fn input(original: &Path) -> Result<Vec<OsString>, VideoError> {
    use tokio::io::AsyncReadExt;
    let mut head = vec![];
    tokio::fs::File::open(original).await?.take(12).read_to_end(&mut head).await?;
    let kind = match head[..] {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "mov",
        [0x1a, 0x45, 0xdf, 0xa3, ..] => "matroska",
        _ => return Err(VideoError::Format),
    };
    let mut args: Vec<OsString> = ["-protocol_whitelist", "file", "-f", kind, "-i"].map(Into::into).into();
    args.push(file(original));
    Ok(args)
}

/// The commands of the video. Put them in your project as `Video(stroma::video::Command)`.
#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Dice si este servidor tiene lo que hace falta
    Check,
    /// Instala FFmpeg con el gestor de paquetes del sistema. Pregunta antes
    Install {
        /// Instala sin preguntar
        #[arg(long)]
        yes: bool,
    },
}

/// The package managers that have it, in the order in which they are looked for.
const MANAGERS: [(&str, &[&str]); 5] = [
    ("apt-get", &["install", "-y", "--no-install-recommends", "ffmpeg"]),
    ("dnf", &["install", "-y", "ffmpeg"]),
    ("apk", &["add", "ffmpeg"]),
    ("pacman", &["-S", "--noconfirm", "ffmpeg"]),
    ("brew", &["install", "ffmpeg"]),
];

fn there_is(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

impl Command {
    /// Runs one of them.
    pub async fn run(self) -> Outcome {
        let found = Ffmpeg::find().await;
        match self {
            Self::Check => {
                let f = found?;
                println!("Listo: {} hace video para la web.", Path::new(&f.program).display());
            }
            Self::Install { .. } if found.is_ok() => println!("Ya está instalado. No hay nada que hacer."),
            Self::Install { yes } => {
                let (manager, args) =
                    MANAGERS.into_iter().find(|(m, _)| there_is(m)).ok_or("No conozco el gestor de paquetes de este sistema. Instala FFmpeg a mano.")?;
                // Homebrew refuses to run as the administrator, and the others need it...
                let sudo = manager != "brew" && there_is("sudo");
                let mut line = if sudo { vec!["sudo"] } else { vec![] };
                line.push(manager);
                line.extend(args);
                eprintln!("Falta FFmpeg. Se instala con:\n\n  {}\n\nEn un servidor limpio ocupa unos cientos de MB.", line.join(" "));
                if !yes && !agreed()? {
                    return Err("No instalé nada.".into());
                }
                let done = tokio::process::Command::new(line[0]).args(&line[1..]).status().await?;
                if !done.success() {
                    return Err("El gestor de paquetes no pudo instalarlo.".into());
                }
                Ffmpeg::find().await?;
                println!("Listo.");
            }
        }
        Ok(())
    }
}

fn agreed() -> std::io::Result<bool> {
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    eprint!("¿Lo instalo? [s/N]: ");
    let mut said = String::new();
    std::io::stdin().read_line(&mut said)?;
    Ok(matches!(said.trim().to_lowercase().as_str(), "s" | "si" | "sí"))
}
