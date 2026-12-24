//! Sealing a tenant secret (ADR 034 decision 2): AES-256-GCM (`ring`), a random 96-bit nonce per write, and the
//! tenant, the name and the version as associated data, so a sealed value opens only where it was written. The keys
//! come from the deployment (`AP_SECRETS_KEYS`): `id:base64,id:base64`, the last one seals, every one opens.
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

use crate::KernelError;
use kernel_api::TenantId;
use kernel_api::secrets::SecretValue;

/// The deployment's secret keys, oldest first: the last seals, every one opens.
pub struct Keyring {
    keys: Vec<(String, LessSafeKey)>,
    rng: SystemRandom,
}

impl std::fmt::Debug for Keyring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<&str> = self.keys.iter().map(|(id, _)| id.as_str()).collect();
        write!(f, "Keyring({ids:?})")
    }
}

fn config(msg: &str) -> KernelError {
    KernelError::Config(format!("AP_SECRETS_KEYS: {msg}"))
}

/// What a sealed value is bound to: a copy under another tenant, name or version does not open.
fn aad(tenant: TenantId, name: &str, version: i64) -> Vec<u8> {
    format!("{}\n{name}\n{version}", tenant.0).into_bytes()
}

impl Keyring {
    /// Parses `id:base64,id:base64` (each key 32 bytes, ids unique, at most 32 of `[a-z0-9_-]`). Errors name the
    /// problem, never a key.
    pub fn parse(src: &str) -> Result<Self, KernelError> {
        let mut keys: Vec<(String, LessSafeKey)> = Vec::new();
        for part in src.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (id, b64) = part
                .split_once(':')
                .ok_or_else(|| config("each key is id:base64"))?;
            let ok_id = !id.is_empty()
                && id.len() <= 32
                && id.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                });
            if !ok_id {
                return Err(config("a key id is 1 to 32 of a-z, 0-9, _ and -"));
            }
            if keys.iter().any(|(k, _)| k == id) {
                return Err(config(&format!("key id {id} is listed twice")));
            }
            let raw = STANDARD
                .decode(b64)
                .map_err(|_| config(&format!("key {id} is not base64")))?;
            let unbound = UnboundKey::new(&AES_256_GCM, &raw)
                .map_err(|_| config(&format!("key {id} is not 32 bytes")))?;
            keys.push((id.to_string(), LessSafeKey::new(unbound)));
        }
        if keys.is_empty() {
            return Err(config("no key"));
        }
        Ok(Self {
            keys,
            rng: SystemRandom::new(),
        })
    }

    /// The id of the key that seals new writes.
    pub fn sealing_id(&self) -> &str {
        &self.keys.last().expect("a keyring has a key").0
    }

    /// The sealed value (base64 of nonce and ciphertext) and the id of the key that sealed it.
    pub fn seal(
        &self,
        tenant: TenantId,
        name: &str,
        version: i64,
        value: &SecretValue,
    ) -> Result<(String, String), KernelError> {
        let (id, key) = self.keys.last().expect("a keyring has a key");
        let mut nonce = [0u8; NONCE_LEN];
        self.rng
            .fill(&mut nonce)
            .map_err(|_| KernelError::Db("no random nonce".into()))?;
        // The plain value's copy is wiped when it drops (rev1 NIT on secrets-store; ADR 034 decision 2).
        let mut buf = Zeroizing::new(value.expose().as_bytes().to_vec());
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(aad(tenant, name, version)),
            &mut *buf,
        )
        .map_err(|_| KernelError::Db("seal failed".into()))?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&buf);
        Ok((STANDARD.encode(out), id.clone()))
    }

    /// Opens a sealed value for exactly this tenant, name and version, with the key it names. Any mismatch (another
    /// tenant, name or version, an unknown key, a changed byte) is an error: fail closed.
    pub fn open(
        &self,
        tenant: TenantId,
        name: &str,
        version: i64,
        key_id: &str,
        sealed: &str,
    ) -> Result<SecretValue, KernelError> {
        let refused = || {
            KernelError::Db(format!(
                "secret {name}: sealed value refused (key {key_id})"
            ))
        };
        let (_, key) = self
            .keys
            .iter()
            .find(|(id, _)| id == key_id)
            .ok_or_else(refused)?;
        let raw = STANDARD.decode(sealed).map_err(|_| refused())?;
        if raw.len() < NONCE_LEN {
            return Err(refused());
        }
        let (nonce, ct) = raw.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| refused())?;
        // The opened bytes are wiped when `buf` drops; the one copy left is the SecretValue's, wiped on its drop.
        let mut buf = Zeroizing::new(ct.to_vec());
        let plain = key
            .open_in_place(nonce, Aad::from(aad(tenant, name, version)), &mut buf)
            .map_err(|_| refused())?;
        let text = std::str::from_utf8(plain).map_err(|_| refused())?;
        Ok(SecretValue::new(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn ring(spec: &[(&str, u8)]) -> Keyring {
        let src: Vec<String> = spec
            .iter()
            .map(|(id, b)| format!("{id}:{}", STANDARD.encode([*b; 32])))
            .collect();
        Keyring::parse(&src.join(",")).unwrap()
    }

    #[test]
    fn a_sealed_value_opens_only_for_its_tenant_name_and_version() {
        let k = ring(&[("k1", 7)]);
        let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
        let v = SecretValue::new("sk-live-123");
        let (sealed, id) = k.seal(a, "connector.sms.token", 1, &v).unwrap();
        assert_eq!(id, "k1");
        assert!(
            !sealed.contains("sk-live-123"),
            "THE SEALED TEXT HOLDS THE VALUE"
        );
        let ok = k.open(a, "connector.sms.token", 1, &id, &sealed).unwrap();
        assert_eq!(ok.expose(), "sk-live-123");
        for (t, n, ver) in [
            (b, "connector.sms.token", 1),
            (a, "connector.email.password", 1),
            (a, "connector.sms.token", 2),
        ] {
            assert!(
                k.open(t, n, ver, &id, &sealed).is_err(),
                "A SEALED VALUE OPENED ELSEWHERE: {n} {ver}"
            );
        }
        // One changed byte does not open.
        let mut raw = STANDARD.decode(&sealed).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 1;
        assert!(
            k.open(a, "connector.sms.token", 1, &id, &STANDARD.encode(raw))
                .is_err()
        );
    }

    #[test]
    fn the_newest_key_seals_and_every_key_opens() {
        let old = ring(&[("k1", 1)]);
        let both = ring(&[("k1", 1), ("k2", 2)]);
        let t = TenantId(Uuid::new_v4());
        let v = SecretValue::new("x");
        let (s1, id1) = old.seal(t, "n", 1, &v).unwrap();
        let (s2, id2) = both.seal(t, "n", 1, &v).unwrap();
        assert_eq!((id1.as_str(), id2.as_str()), ("k1", "k2"));
        assert_eq!(both.open(t, "n", 1, &id1, &s1).unwrap().expose(), "x");
        assert_eq!(both.open(t, "n", 1, &id2, &s2).unwrap().expose(), "x");
        assert!(
            old.open(t, "n", 1, &id2, &s2).is_err(),
            "an unknown key id opens nothing"
        );
        // Two seals of one value differ (a fresh nonce each time).
        assert_ne!(
            both.seal(t, "n", 1, &v).unwrap().0,
            s2,
            "TWO SEALS OF ONE VALUE ARE EQUAL"
        );
    }

    #[test]
    fn a_bad_key_list_is_refused_without_naming_a_key() {
        let k32 = STANDARD.encode([3u8; 32]);
        for bad in [
            String::new(),
            "k1".to_string(),
            format!("K1:{k32}"),
            format!("k1:{}", STANDARD.encode([3u8; 16])),
            "k1:not base64!".to_string(),
            format!("k1:{k32},k1:{k32}"),
        ] {
            let e = Keyring::parse(&bad).unwrap_err().to_string();
            assert!(!e.contains(&k32), "an error names a key: {e}");
        }
    }

    #[test]
    fn a_secret_value_prints_redacted() {
        let v = SecretValue::new("hunter2");
        assert_eq!(format!("{v:?}"), "SecretValue(<redacted>)");
        let k = ring(&[("k1", 9)]);
        assert!(!format!("{k:?}").contains(&STANDARD.encode([9u8; 32])));
    }
}
