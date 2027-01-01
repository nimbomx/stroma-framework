//! Secrets that the application must read again, such as the key of a service of each customer, encrypted before they reach the database.
//!
//! A password never goes here: nobody has to read it again, and `auth` keeps it in a way that cannot be undone.

use std::str::FromStr;
use std::sync::Arc;

use aws_lc_rs::aead::{AES_256_GCM_SIV, Aad, Nonce, RandomizedNonceKey};
use sha2::{Digest, Sha256};

use crate::Problem;
use crate::command::Secret;

const FORMAT: &str = "s1";
const NONCE: usize = 12;

/// Why a value did not open. It never carries the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    /// The key that sealed it is not among those of the setting.
    #[error("falta la llave que cifró este valor")]
    NoKey,
    /// It changed, it belongs to another place, or it was never sealed.
    #[error("el valor cifrado no es de este lugar, o cambió")]
    Damaged,
}

impl From<VaultError> for Problem {
    fn from(e: VaultError) -> Self {
        Problem::internal(e)
    }
}

/// Encrypts and opens secrets. Cloning it is cheap.
///
/// It comes from a setting: `env::<Vault>("LLAVE_DATOS")?`, with 64 hexadecimal digits. With several keys, separated by commas,
/// the first one seals and all of them open.
#[derive(Clone)]
pub struct Vault(Arc<[(String, RandomizedNonceKey)]>);

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Vault(•••)")
    }
}

impl FromStr for Vault {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        const SHAPE: &str = "cada llave son 64 dígitos hexadecimales, como los que da `openssl rand -hex 32`";
        let one = |k: &str| {
            let key = crate::hex::decode(k.trim()).filter(|k| k.len() == 32).ok_or(SHAPE)?;
            // All zeros, or the same byte again and again, is an example that somebody forgot to change...
            if key.iter().all(|b| *b == key[0]) {
                return Err("esa llave es de ejemplo: haz una con `openssl rand -hex 32`");
            }
            // Its name travels with each value, and says nothing about the key...
            let name = crate::hex::encode(&Sha256::digest([b"stroma.vault".as_slice(), &key].concat())[..4]);
            Ok((name, RandomizedNonceKey::new(&AES_256_GCM_SIV, &key).map_err(|_| SHAPE)?))
        };
        Ok(Self(s.split(',').map(one).collect::<Result<_, _>>()?))
    }
}

impl Vault {
    /// Encrypts `value` for one place, such as `format!("negocios/{id}/whatsapp")`. The answer is a text for a column.
    ///
    /// It only opens with the same place, so copying it to the row of somebody else is useless.
    pub fn seal(&self, place: &str, value: &str) -> String {
        let (name, key) = &self.0[0];
        let mut data = value.as_bytes().to_vec();
        // It only fails with a value of many gigabytes...
        let nonce = key.seal_in_place_append_tag(Aad::from(place.as_bytes()), &mut data).expect("un secreto cabe en la memoria");
        format!("{FORMAT}.{name}.{}{}", crate::hex::encode(nonce.as_ref()), crate::hex::encode(data))
    }

    /// Opens what `seal` gave for that same place.
    pub fn open(&self, place: &str, sealed: &str) -> Result<Secret, VaultError> {
        let (name, body) = Self::parts(sealed).ok_or(VaultError::Damaged)?;
        let (_, key) = self.0.iter().find(|(n, _)| n == name).ok_or(VaultError::NoKey)?;
        let mut data = crate::hex::decode(body).ok_or(VaultError::Damaged)?;
        let (nonce, data) = data.split_at_mut_checked(NONCE).ok_or(VaultError::Damaged)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| VaultError::Damaged)?;
        let value = key.open_in_place(nonce, Aad::from(place.as_bytes()), data).map_err(|_| VaultError::Damaged)?;
        std::str::from_utf8(value).map(Secret::new).map_err(|_| VaultError::Damaged)
    }

    /// Whether the first key sealed it. If not, open it, seal it again and save it, and then the old key can go.
    pub fn is_current(&self, sealed: &str) -> bool {
        Self::parts(sealed).is_some_and(|(name, _)| name == self.0[0].0)
    }

    fn parts(sealed: &str) -> Option<(&str, &str)> {
        sealed.strip_prefix(FORMAT)?.strip_prefix('.')?.split_once('.')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> String {
        crate::hex::encode(rand::random::<[u8; 32]>())
    }

    #[test]
    fn solo_abre_en_su_lugar_y_sin_cambios() {
        let v: Vault = key().parse().unwrap();
        let s = v.seal("negocios/1/whatsapp", "clave ñ");
        assert_eq!(v.open("negocios/1/whatsapp", &s).unwrap().expose(), "clave ñ");
        assert!(!s.contains("clave") && s != v.seal("negocios/1/whatsapp", "clave ñ"));
        assert_eq!(v.open("negocios/2/whatsapp", &s), Err(VaultError::Damaged));
        // Any digit of the body that changes is noticed, and a short or foreign text never panics...
        let from = s.rfind('.').unwrap() + 1;
        for i in from..s.len() {
            let other = if &s[i..=i] == "0" { "1" } else { "0" };
            assert_eq!(v.open("negocios/1/whatsapp", &format!("{}{other}{}", &s[..i], &s[i + 1..])), Err(VaultError::Damaged));
        }
        for no in ["", "clave", "s1", "s1.", &s[..from], &s[..from + 10], &s[..from + 24], &s[..s.len() - 1]] {
            assert_eq!(v.open("negocios/1/whatsapp", no), Err(VaultError::Damaged), "{no}");
        }
        assert_eq!(v.open("vacio", &v.seal("vacio", "")).unwrap().expose(), "");
        assert_eq!(key().parse::<Vault>().unwrap().open("negocios/1/whatsapp", &s), Err(VaultError::NoKey));
        assert_eq!(format!("{v:?}"), "Vault(•••)");
    }

    #[test]
    fn la_llave_se_cambia_sin_perder_lo_guardado() {
        let (old, new) = (key(), key());
        let s = old.parse::<Vault>().unwrap().seal("a", "uno");
        let both: Vault = format!("{new}, {old}").parse().unwrap();
        assert!(both.open("a", &s).unwrap().expose() == "uno" && !both.is_current(&s));
        let again = both.seal("a", "uno");
        assert!(both.is_current(&again) && new.parse::<Vault>().unwrap().open("a", &again).is_ok());
    }

    #[test]
    fn una_llave_mal_escrita_no_arranca() {
        for no in ["", "abc", &"0".repeat(64), &"ab".repeat(32), &"g".repeat(64), &key()[1..], &format!("{},", key())] {
            assert!(no.parse::<Vault>().is_err(), "{no}");
        }
    }
}
