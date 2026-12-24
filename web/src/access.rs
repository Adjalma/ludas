//! Tokens de acesso OAuth (RFC 9068), com emissor e chaves públicas fixados pelo operador.
use super::auth::{now, principal, Principal};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    issuer: String,
    audience: String,
    scope: String,
    keys: Vec<Key>,
    bindings: Vec<Binding>,
    revoked: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    kid: String,
    kty: String,
    alg: String,
    #[serde(rename = "use")]
    purpose: String,
    n: String,
    e: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    sub: String,
    client_id: String,
    role: String,
    client: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    client_id: String,
    scope: String,
    exp: u64,
    iat: u64,
    nbf: Option<u64>,
    jti: String,
    cnf: Option<serde::de::IgnoredAny>,
}

pub(crate) struct Access {
    validation: Validation,
    issuer: String,
    audience: String,
    scope: String,
    keys: HashMap<String, DecodingKey>,
    bindings: HashMap<(String, String), Principal>,
    revoked: HashSet<String>,
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

// RFC 6749, seção 3.3. Cada separador é um único espaço ASCII.
fn valid_scope(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
}

fn permits(scopes: &str, required: &str) -> bool {
    let mut found = false;
    for scope in scopes.split(' ') {
        if !valid_scope(scope) {
            return false;
        }
        found |= scope == required;
    }
    found
}

impl Access {
    pub(crate) fn parse(raw: &[u8]) -> Result<Self, &'static str> {
        let config: Config = serde_json::from_slice(raw).map_err(|_| "Política OAuth inválida")?;
        if !identifier(&config.issuer)
            || !config.issuer.starts_with("https://")
            || config.issuer.len() <= 8
            || config.issuer.contains(['?', '#'])
            || !identifier(&config.audience)
            || !identifier(&config.scope)
            || !valid_scope(&config.scope)
            || !(1..=16).contains(&config.keys.len())
            || config.bindings.is_empty()
        {
            return Err("Configuração OAuth incompleta");
        }
        let mut validation = Validation::new(Algorithm::RS256);
        validation.leeway = 0;
        validation.validate_nbf = true;
        validation.set_required_spec_claims(&["iss", "aud", "sub", "exp"]);
        validation.set_issuer(&[&config.issuer]);
        validation.set_audience(&[&config.audience]);
        let mut keys = HashMap::new();
        for key in config.keys {
            if !identifier(&key.kid)
                || key.kty != "RSA"
                || key.alg != "RS256"
                || key.purpose != "sig"
                || key.e != "AQAB"
                || key.n.len() > 683
            {
                return Err("Chave de assinatura incompatível");
            }
            let modulus = URL_SAFE_NO_PAD
                .decode(key.n)
                .map_err(|_| "Módulo RSA inválido")?;
            if !matches!(modulus.len(), 256 | 384 | 512)
                || modulus[0] < 128
                || modulus[modulus.len() - 1] % 2 == 0
            {
                return Err("Módulo RSA inválido");
            }
            let decoder = DecodingKey::from_rsa_raw_components(&modulus, &[1, 0, 1]);
            if keys.insert(key.kid, decoder).is_some() {
                return Err("Identificador de chave repetido");
            }
        }
        let mut bindings = HashMap::new();
        for b in config.bindings {
            let user = principal(&b.role, b.client)?;
            if !identifier(&b.sub)
                || !identifier(&b.client_id)
                || bindings.insert((b.sub, b.client_id), user).is_some()
            {
                return Err("Vínculo inválido ou repetido");
            }
        }
        if config.revoked.iter().any(|id| !identifier(id)) {
            return Err("Identificador de revogação inválido");
        }
        Ok(Self {
            validation,
            issuer: config.issuer,
            audience: config.audience,
            scope: config.scope,
            keys,
            bindings,
            revoked: config.revoked.into_iter().collect(),
        })
    }

    pub(crate) fn authenticate(&self, token: &str) -> Option<Principal> {
        if token.len() > 8192 {
            return None;
        }
        let header = decode_header(token).ok()?;
        if header.alg != Algorithm::RS256
            || !header
                .typ
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case("at+jwt"))
            || header.crit.is_some()
            || header.jku.is_some()
            || header.jwk.is_some()
            || header.x5u.is_some()
            || header.x5c.is_some()
            || header.zip.is_some()
            || header.enc.is_some()
        {
            return None;
        }
        let key = self.keys.get(header.kid.as_ref()?)?;
        let c = decode::<Claims>(token, key, &self.validation).ok()?.claims;
        let time = now()?;
        if c.iss != self.issuer
            || c.aud != self.audience
            || c.iat > time
            || c.exp <= time
            || c.exp - c.iat > 3600
            || c.nbf.is_some_and(|n| n > time)
            || c.cnf.is_some()
            || !identifier(&c.jti)
            || self.revoked.contains(&c.jti)
            || !permits(&c.scope, &self.scope)
        {
            return None;
        }
        self.bindings.get(&(c.sub, c.client_id)).cloned()
    }
}

#[test]
fn scopes_require_exact_tokens_and_spaces() {
    assert!(permits("dados:r vendas:r", "vendas:r"));
    for scopes in [
        "",
        "vendas:rw",
        " vendas:r",
        "vendas:r ",
        "vendas:r  a",
        "a\tvendas:r",
        "vendas:r\na",
        "vendas:r a\\b",
        "vendas:r \"a\"",
        "vendas:r ação",
    ] {
        assert!(!permits(scopes, "vendas:r"));
    }
}
