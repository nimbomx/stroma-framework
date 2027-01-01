//! Backups: encrypts what the program of your database writes, keeps it in a folder or a bucket, and leaves only the ones that help.
//!
//! Each one is a file in the format of [age](https://age-encryption.org), so its own program opens it too, without Stroma.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::iter;
use std::path::PathBuf;
use std::str::FromStr;

use age::pq::{Identity, Recipient};
use age::secrecy::ExposeSecret;
use jiff::civil::DateTime;
use jiff::{Timestamp, ToSpan};
use sha2::{Digest, Sha256};

use crate::command::Secret;
use crate::files::{Files, FilesError};

/// What has to come last, so that a copy that was cut is never kept as good.
pub const WHOLE: &[u8] = b"stroma:completo";
const DAYS: usize = 7;
const WEEKS: usize = 4;
const MONTHS: usize = 3;
/// The latest ones stay whole for this many hours, because a bad day makes several.
const RECENT: i64 = 48;

/// A backup could not be made or opened.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BackupError {
    /// What came did not end with [`WHOLE`].
    #[error("La copia no llegó completa, así que no la guardé. Revisa qué dijo el programa que la hace; al terminar bien debe escribir `stroma:completo`")]
    Cut,
    /// The key only encrypts.
    #[error("Esta llave cifra y no abre. Usa la que empieza con AGE-SECRET-KEY-PQ-1")]
    Shut,
    /// The key is another one.
    #[error("Ese respaldo no se abre con esta llave")]
    OtherKey,
    /// There is none with that name.
    #[error("No hay un respaldo `{0}`. Escríbelo como sale en la lista")]
    Missing(String),
    /// The label has something more than letters, numbers and hyphens.
    #[error("El nombre lleva solo letras sin acento, números y guiones")]
    Label,
    /// It opened badly: it was changed or cut.
    #[error("El respaldo está dañado: {0}")]
    Damaged(String),
    /// The disk.
    #[error("El disco no pudo con el respaldo: {0}")]
    Disk(#[from] io::Error),
    /// The place where they are kept.
    #[error(transparent)]
    Files(#[from] FilesError),
}

/// What encrypts the backups, and opens them if it is the secret part. It comes from a setting: `env::<Key>("LLAVE_RESPALDOS")?`.
///
/// With only the public part, which starts with `age1pq1`, whoever enters the server cannot read the backups. Neither can the server, so the secret one
/// has to be at hand to restore.
#[derive(Clone)]
pub struct Key {
    to: Recipient,
    from: Option<Identity>,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key({})", self.to)
    }
}

impl FromStr for Key {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Ok(to) = s.parse() {
            return Ok(Self { to, from: None });
        }
        let from: Identity = s.parse().map_err(|_| "debe ser una llave de age, como la que da el comando `backups key`")?;
        Ok(Self { to: from.to_public(), from: Some(from) })
    }
}

impl Key {
    /// A new one: the secret part, which opens, and the public one, which only encrypts.
    pub fn create() -> (Secret, String) {
        let new = Identity::generate();
        (Secret::new(new.to_string().expose_secret()), new.to_public().to_string())
    }
}

/// What `save` left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// Such as `20270101-030000`.
    pub name: String,
    /// How much it takes, encrypted.
    pub bytes: u64,
    /// It was opened again and is equal to what came. `false` with a public key, which cannot.
    pub opened: bool,
}

/// The backups of a program.
///
/// ```
/// # async fn e(files: stroma::files::Files) -> Result<(), stroma::backup::BackupError> {
/// use stroma::backup::{Backups, Key};
/// let (secret, _) = Key::create();
/// let b = Backups::new(files, secret.expose().parse().unwrap());
/// let s = b.save("", &b"lo que dijo pg_dump stroma:completo"[..]).await?;
/// let mut out = vec![];
/// b.open(&s.name, &mut out).await?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Backups {
    files: Files,
    key: Key,
}

/// A name in the folder of temporary files, deleted when dropped. What goes there is always encrypted.
struct Half(PathBuf);
impl Half {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("stroma-{}.age", &crate::auth::secret()[..24])))
    }
    fn create(&self) -> io::Result<File> {
        let mut o = File::options();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o.open(&self.0)
    }
}
impl Drop for Half {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn path(name: &str) -> String {
    format!("respaldos/{name}.age")
}

/// When it was made, by its name. `None` if it is not one of ours.
fn made(name: &str) -> Option<DateTime> {
    let (day, rest) = (name.get(..15)?, &name[15..]);
    let label = rest.is_empty() || rest.strip_prefix('-').is_some_and(good_label);
    DateTime::strptime("%Y%m%d-%H%M%S", day).ok().filter(|_| label)
}

fn good_label(l: &str) -> bool {
    (1..=60).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The ones to delete: what is left is everything of the last two days, and the last one of each of the 7 days, 4 weeks and 3 months that have any.
fn extra(names: &[String], now: DateTime) -> Vec<&String> {
    let (mut days, mut weeks, mut months) = (HashSet::new(), HashSet::new(), HashSet::new());
    let recent = now.checked_sub(RECENT.hours()).unwrap_or(now);
    let mut out = vec![];
    // The names sort by date...
    for n in names.iter().rev() {
        let Some(at) = made(n) else { continue };
        let (day, week) = (at.date(), at.date().iso_week_date());
        let stays = [
            days.len() < DAYS && days.insert(day),
            weeks.len() < WEEKS && weeks.insert((week.year(), week.week())),
            months.len() < MONTHS && months.insert((day.year(), day.month())),
            at >= recent,
        ];
        if !stays.contains(&true) {
            out.push(n);
        }
    }
    out
}

fn lock(to: &Recipient, mut from: impl Read, file: File) -> Result<[u8; 32], BackupError> {
    let wrong = |e: age::EncryptError| BackupError::Disk(io::Error::other(e.to_string()));
    let mut out = age::Encryptor::with_recipients(iter::once(to as &dyn age::Recipient)).map_err(wrong)?.wrap_output(BufWriter::new(file))?;
    let (mut sum, mut buf, mut kept) = (Sha256::new(), vec![0; 64 * 1024], Vec::new());
    loop {
        let n = match from.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            r => r?,
        };
        if n == 0 {
            break;
        }
        // The end waits until it is known to be the end...
        kept.extend_from_slice(&buf[..n]);
        let ready = kept.len().saturating_sub(WHOLE.len());
        sum.update(&kept[..ready]);
        out.write_all(&kept[..ready])?;
        kept.drain(..ready);
    }
    if kept != WHOLE {
        return Err(BackupError::Cut);
    }
    let file = out.finish()?.into_inner().map_err(io::IntoInnerError::into_error)?;
    file.sync_all()?;
    Ok(sum.finalize().into())
}

fn unlock(from: &Identity, file: File, mut out: impl Write) -> Result<(), BackupError> {
    let open = age::Decryptor::new(BufReader::new(file)).map_err(|e| BackupError::Damaged(e.to_string()))?;
    let mut open = open.decrypt(iter::once(from as &dyn age::Identity)).map_err(|e| match e {
        age::DecryptError::NoMatchingKeys => BackupError::OtherKey,
        e => BackupError::Damaged(e.to_string()),
    })?;
    let mut buf = vec![0; 64 * 1024];
    loop {
        match open.read(&mut buf).map_err(|e| BackupError::Damaged(e.to_string()))? {
            0 => return Ok(out.flush()?),
            n => out.write_all(&buf[..n])?,
        }
    }
}

struct Sum(Sha256);
impl Write for Sum {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.update(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Backups {
    /// Keeps them in `respaldos/` of that place. Better a bucket, and not the one of the files that people see: what stays in the server is lost with it.
    pub fn new(files: Files, key: Key) -> Self {
        Self { files, key }
    }

    /// Encrypts what comes, opens it again to be sure, keeps it and deletes the old ones that no longer help. What comes never touches the disk open.
    ///
    /// It has to end with [`WHOLE`], which is not kept.
    pub async fn save(&self, label: &str, from: impl Read + Send) -> Result<Saved, BackupError> {
        if !label.is_empty() && !good_label(label) {
            return Err(BackupError::Label);
        }
        let half = Half::new();
        let opened = tokio::task::block_in_place(|| -> Result<_, BackupError> {
            let sum = lock(&self.key.to, from, half.create()?)?;
            let Some(key) = &self.key.from else { return Ok(false) };
            let mut again = Sum(Sha256::new());
            unlock(key, File::open(&half.0)?, &mut again)?;
            if <[u8; 32]>::from(again.0.finalize()) != sum {
                return Err(BackupError::Damaged("al abrirlo no salió igual".into()));
            }
            Ok(true)
        })?;
        let now = Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::UTC).datetime();
        let name = format!("{}{}{label}", now.strftime("%Y%m%d-%H%M%S"), if label.is_empty() { "" } else { "-" });
        self.files.put_file(&path(&name), &half.0).await?;
        let bytes = self.files.size(&path(&name)).await?.ok_or_else(|| BackupError::Missing(name.clone()))?;
        // It is safe by now. What follows only makes room...
        let all = self.list().await?;
        for old in extra(&all, now) {
            self.files.delete(&path(old)).await?;
        }
        Ok(Saved { name, bytes, opened })
    }

    /// Their names, the oldest first. They start with the day and the time in UTC.
    pub async fn list(&self) -> Result<Vec<String>, BackupError> {
        let all = self.files.list("respaldos").await?;
        Ok(all.iter().filter_map(|k| k.strip_prefix("respaldos/")?.strip_suffix(".age")).filter(|n| made(n).is_some()).map(String::from).collect())
    }

    /// Writes one, open. If it fails halfway, what it wrote is not good: that is why one restores in another database first.
    pub async fn open(&self, name: &str, out: impl Write + Send) -> Result<(), BackupError> {
        let key = self.key.from.as_ref().ok_or(BackupError::Shut)?;
        let half = Half::new();
        drop(half.create()?);
        if made(name).is_none() || !self.files.get_file(&path(name), &half.0).await? {
            return Err(BackupError::Missing(name.into()));
        }
        tokio::task::block_in_place(|| unlock(key, File::open(&half.0)?, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::Date;

    #[tokio::test(flavor = "multi_thread")]
    async fn guarda_abre_y_no_acepta_uno_a_medias() {
        let (secret, public) = Key::create();
        let files = Files::memory();
        let b = Backups::new(files.clone(), secret.expose().parse().unwrap());
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let all = [&data[..], WHOLE].concat();
        let s = b.save("antes-de-a1", &all[..]).await.unwrap();
        assert!(s.opened && s.name.ends_with("-antes-de-a1") && b.list().await.unwrap() == [s.name.clone()]);
        let kept = files.get(&path(&s.name)).await.unwrap().unwrap();
        assert!(kept.starts_with(b"age-encryption.org/v1") && !kept.windows(50).any(|w| w == &data[..50]));
        let mut out = vec![];
        b.open(&s.name, &mut out).await.unwrap();
        assert!(out == data);

        // An empty copy, and one that was cut, are not kept...
        for bad in [&b""[..], &data, &all[..all.len() - 1], &[&all[..], b"\n"].concat()] {
            assert!(matches!(b.save("", bad).await, Err(BackupError::Cut)));
        }
        assert!(matches!(b.save("../x", &all[..]).await, Err(BackupError::Label)));
        for bad in ["", "../x", "20270101-030000", "20270101-030000/../x", "ñandú-de-quince"] {
            assert!(matches!(b.open(bad, vec![]).await, Err(BackupError::Missing(_))), "{bad}");
        }
        assert_eq!(b.list().await.unwrap().len(), 1);

        // Somebody else's key, half of the file, and a key that only encrypts.
        let other = Backups::new(files.clone(), Key::create().0.expose().parse().unwrap());
        assert!(matches!(other.open(&s.name, vec![]).await, Err(BackupError::OtherKey)));
        files.put(&path(&s.name), kept.slice(..kept.len() - 100)).await.unwrap();
        assert!(matches!(b.open(&s.name, vec![]).await, Err(BackupError::Damaged(_))));
        let shut = Backups::new(files, public.parse().unwrap());
        let s = shut.save("solo-cifra", &all[..]).await.unwrap();
        assert!(!s.opened && matches!(shut.open(&s.name, vec![]).await, Err(BackupError::Shut)));
        b.open(&s.name, vec![]).await.unwrap();
        assert!("clave".parse::<Key>().is_err() && !format!("{:?}", b.key).contains("SECRET"));
    }

    #[test]
    fn quedan_dos_dias_completos_y_luego_uno_por_dia_semana_y_mes() {
        let mut day: Date = "2026-06-01".parse().unwrap();
        let mut all: Vec<String> = vec![];
        // Night after night, as it happens: what was deleted is not there the next one.
        while day <= "2026-12-31".parse().unwrap() {
            for hour in ["020000-antes-de-x", "030000"] {
                all.push(format!("{}-{hour}", day.strftime("%Y%m%d")));
                let gone: Vec<String> = extra(&all, day.at(3, 0, 0, 0)).into_iter().cloned().collect();
                all.retain(|n| !gone.contains(n));
            }
            day = day.tomorrow().unwrap();
        }
        let days: Vec<&str> = all.iter().filter(|n| n.ends_with("-030000")).map(|n| &n[..8]).collect();
        assert_eq!(days, ["20261031", "20261130", "20261213", "20261220", "20261225", "20261226", "20261227", "20261228", "20261229", "20261230", "20261231"]);
        assert_eq!(all.iter().filter(|n| n.ends_with("-x")).count(), 2);
        assert!(extra(&["notas".into(), "20261331-030000".into()], "2027-01-01T00:00:00".parse().unwrap()).is_empty());
    }
}
