//! A política seleciona um único modo de autenticação.
use super::access::Access;
use hyper::{header::AUTHORIZATION, HeaderMap};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Principal {
    Anonymous,
    Admin,
    Client(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    sha256: String,
    expires: u64,
    role: String,
    client: Option<String>,
}

pub(crate) enum Policy {
    Local(HashMap<String, (Principal, u64)>),
    OAuth(Box<Access>),
}

pub(super) fn principal(role: &str, client: Option<String>) -> Result<Principal, &'static str> {
    match (role, client) {
        ("admin", None) => Ok(Principal::Admin),
        ("cliente", Some(id)) if !id.trim().is_empty() && id.len() <= 256 => {
            Ok(Principal::Client(id))
        }
        _ => Err("Perfil ou cliente inválido"),
    }
}

pub(super) fn now() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

fn valid_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Policy {
    pub(crate) fn load() -> Result<Self, &'static str> {
        let path = std::env::var_os("SENTINELA_AUTH_FILE").ok_or("Defina SENTINELA_AUTH_FILE")?;
        Self::from_path(std::path::Path::new(&path))
    }

    fn from_path(path: &std::path::Path) -> Result<Self, &'static str> {
        #[cfg(target_os = "linux")]
        let file = {
            use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
            let owner = std::fs::metadata("/proc/self")
                .map_err(|_| "UID indisponível")?
                .uid();
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(std::path::Path::new("."));
            let open = |path: &std::path::Path, flags| {
                File::options()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | flags)
                    .open(path)
                    .map_err(|_| "Não foi possível abrir a política")
            };
            let dir = open(parent, libc::O_DIRECTORY)?;
            let meta = dir.metadata().map_err(|_| "Diretório inválido")?;
            if meta.uid() != owner || meta.mode() & 0o022 != 0 {
                return Err("Diretório da política não confiável");
            }
            use std::os::fd::AsRawFd;
            let pinned = std::path::PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
                .join(path.file_name().ok_or("Nome inválido")?);
            let file = open(&pinned, 0)?;
            if file.metadata().map_err(|_| "Política inválida")?.uid() != owner {
                return Err("Proprietário da política inválido");
            }
            file
        };
        #[cfg(not(target_os = "linux"))]
        let file = File::open(path).map_err(|_| "Não foi possível abrir a política")?;
        let meta = file
            .metadata()
            .map_err(|_| "Falha ao verificar a política")?;
        if !meta.is_file() {
            return Err("A política deve ser um arquivo regular");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err("Restrinja a política ao proprietário (0600)");
            }
        }
        let mut raw = Vec::new();
        file.take(1_048_577)
            .read_to_end(&mut raw)
            .map_err(|_| "Falha ao ler política")?;
        if raw.len() > 1_048_576 {
            return Err("Política acima de 1 MiB");
        }
        Self::parse(&raw)
    }

    fn parse(raw: &[u8]) -> Result<Self, &'static str> {
        if raw.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
            return Access::parse(raw).map(|p| Self::OAuth(Box::new(p)));
        }
        let entries: Vec<Entry> =
            serde_json::from_slice(raw).map_err(|_| "Formato de política inválido")?;
        let mut map = HashMap::new();
        for e in entries {
            let principal = principal(&e.role, e.client)?;
            if !valid_hex(&e.sha256) || map.insert(e.sha256, (principal, e.expires)).is_some() {
                return Err("Hash inválido ou repetido");
            }
        }
        let time = now().ok_or("Relógio inválido")?;
        if !map.values().any(|(_, exp)| *exp > time) {
            return Err("Nenhuma credencial vigente");
        }
        Ok(Self::Local(map))
    }

    pub(crate) fn authenticate(&self, headers: &HeaderMap) -> Option<Principal> {
        let mut values = headers.get_all(AUTHORIZATION).iter();
        let value = values.next()?.to_str().ok()?;
        let (scheme, token) = value.split_once(' ')?;
        if values.next().is_some() || !scheme.eq_ignore_ascii_case("Bearer") {
            return None;
        }
        let entries = match self {
            Self::OAuth(access) => return access.authenticate(token),
            Self::Local(entries) if valid_hex(token) => entries,
            _ => return None,
        };
        let key = format!("{:x}", Sha256::digest(token.as_bytes()));
        let (user, exp) = entries.get(&key)?;
        (now()? < *exp).then(|| user.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn expires_and_rejects_duplicates() {
        let token = "a".repeat(64);
        let key = format!("{:x}", Sha256::digest(token.as_bytes()));
        let entry = json!({"sha256":key,"role":"cliente","client":"A","expires":u64::MAX});
        let parse = |v: serde_json::Value| Policy::parse(v.to_string().as_bytes());
        assert!(parse(json!([])).is_err());
        assert!(parse(json!([entry, entry])).is_err());
        let mut policy = parse(json!([entry])).unwrap();
        let mut headers = HeaderMap::new();
        let value = hyper::header::HeaderValue::from_str(&format!("Bearer {token}")).unwrap();
        headers.insert(AUTHORIZATION, value.clone());
        assert_eq!(
            policy.authenticate(&headers),
            Some(Principal::Client("A".into()))
        );
        headers.append(AUTHORIZATION, value.clone());
        assert!(policy.authenticate(&headers).is_none());
        headers.insert(AUTHORIZATION, value);
        let Policy::Local(ref mut entries) = policy else {
            unreachable!()
        };
        entries.get_mut(&key).unwrap().1 = 0;
        assert!(policy.authenticate(&headers).is_none());
    }
}
