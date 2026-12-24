//! Parâmetros HTTP com decodificação UTF-8 estrita e sem chaves ambíguas.
use super::Request;
use std::collections::BTreeMap;

pub(super) type Query = BTreeMap<String, String>;

fn decode(raw: &str, form: bool) -> Result<String, String> {
    let mut input = raw.bytes();
    let mut data = Vec::with_capacity(raw.len());
    while let Some(byte) = input.next() {
        let value = match byte {
            b'+' if form => b' ',
            b'%' => {
                let mut hex = || {
                    input
                        .next()
                        .and_then(|b| (b as char).to_digit(16))
                        .ok_or("Escape inválido")
                };
                (hex()? * 16 + hex()?) as u8
            }
            b => b,
        };
        if value == 0 {
            return Err("Byte nulo em parâmetro".into());
        }
        data.push(value);
    }
    String::from_utf8(data).map_err(|_| "Parâmetro fora de UTF-8".into())
}

pub(super) fn parse_query(raw: &str) -> Result<Query, String> {
    let mut values = Query::new();
    if raw.is_empty() {
        return Ok(values);
    }
    if raw.len() > 8192 {
        return Err("Consulta extensa demais".into());
    }
    for pair in raw.split('&') {
        if values.len() >= 64 {
            return Err("Excesso de parâmetros".into());
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(key, true)?;
        if key.is_empty() || values.insert(key, decode(value, true)?).is_some() {
            return Err("Parâmetro vazio ou duplicado".into());
        }
    }
    Ok(values)
}

pub fn query_param(req: &Request, key: &str, default: &str) -> Result<String, String> {
    let values = req.query.as_ref().map_err(Clone::clone)?;
    Ok(values
        .get(key)
        .map(String::as_str)
        .unwrap_or(default)
        .to_owned())
}

pub fn query_int(
    req: &Request,
    key: &str,
    default: i64,
    min: i64,
    max: i64,
) -> Result<i64, String> {
    if !(min..=max).contains(&default) {
        return Err("Intervalo ou padrão inválido".into());
    }
    let values = req.query.as_ref().map_err(Clone::clone)?;
    let Some(raw) = values.get(key) else {
        return Ok(default);
    };
    raw.parse::<i64>()
        .ok()
        .filter(|n| !raw.starts_with('+') && (min..=max).contains(n))
        .ok_or_else(|| "Parâmetro inteiro inválido".into())
}

pub fn query_bool(req: &Request, key: &str, default: bool) -> Result<bool, String> {
    match req
        .query
        .as_ref()
        .map_err(Clone::clone)?
        .get(key)
        .map(String::as_str)
    {
        None => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        _ => Err("Parâmetro booleano inválido".into()),
    }
}

pub fn page_limit(req: &Request, key: &str, default: i64, max: i64) -> Result<i64, String> {
    if !(1..=max).contains(&default) {
        return Err("Limites de página inválidos".into());
    }
    let values = req.query.as_ref().map_err(Clone::clone)?;
    let Some(raw) = values.get(key) else {
        return Ok(default);
    };
    raw.parse::<i64>()
        .ok()
        .filter(|n| (1..=max).contains(n) && raw.bytes().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| "Tamanho de página inválido".into())
}

pub fn path_param(req: &Request, prefix: &str) -> Result<Option<String>, String> {
    if !prefix.ends_with('/') {
        return Err("Prefixo deve terminar em barra".into());
    }
    let Some(tail) = req.path.strip_prefix(prefix) else {
        return Ok(None);
    };
    if tail.is_empty() || tail.contains('/') {
        return Ok(None);
    }
    let value = decode(tail, false)?;
    if value.contains(['/', '\\']) || matches!(value.as_str(), "." | "..") {
        return Err("Segmento inválido".into());
    }
    Ok(Some(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_request;
    use serde_json::Value;
    #[test]
    fn typed_query() {
        let req = mock_request("GET", "/?n=-2&ativo=false", Value::Null);
        assert_eq!(query_int(&req, "n", 0, -2, 2), Ok(-2));
        assert_eq!(query_int(&req, "x", 1, 0, 2), Ok(1));
        assert!(query_int(&req, "x", 3, 0, 2).is_err());
        assert_eq!(query_bool(&req, "ativo", true), Ok(false));
        assert_eq!(query_bool(&req, "x", true), Ok(true));
        for raw in ["", "3", "%2B1", "1.0", "0&n=0", "9223372036854775808"] {
            let invalid = mock_request("GET", &format!("/?n={raw}"), Value::Null);
            assert!(query_int(&invalid, "n", 0, -2, 2).is_err());
            assert!(query_bool(&invalid, "n", false).is_err());
        }
    }

    #[test]
    fn decoding_and_limits() {
        let req = mock_request(
            "GET",
            "/itens/a+b?nome=a%C3%A7%C3%A3o+%2B&n=10",
            Value::Null,
        );
        assert_eq!(req.path, "/itens/a+b");
        assert_eq!(path_param(&req, "/itens/").unwrap().unwrap(), "a+b");
        assert_eq!(query_param(&req, "nome", "").unwrap(), "ação +");
        assert_eq!(page_limit(&req, "n", 1, 10).unwrap(), 10);
        assert!(page_limit(&req, "n", 1, 9).is_err());
        assert_eq!(page_limit(&req, "x", 3, 10).unwrap(), 3);
        for raw in ["a=%", "a=%ff", "a=%00", "a=1&%61=2", "=x", "a&"] {
            assert!(parse_query(raw).is_err());
        }
        assert!(parse_query(&"a".repeat(8193)).is_err());
        for segment in ["%2F", "..", "%5C", "%ff"] {
            let req = mock_request("GET", &format!("/i/{segment}"), Value::Null);
            assert!(path_param(&req, "/i/").is_err());
        }
    }
}
