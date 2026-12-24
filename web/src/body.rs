//! Leitura tipada de campos e rejeição de chaves JSON duplicadas na entrada HTTP.
use super::{Request, Value};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

struct Unique(Value);

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Unique;
    fn expecting(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.write_str("JSON sem chaves repetidas")
    }
    fn visit_unit<E>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }
    fn visit_bool<E>(self, value: bool) -> Result<Unique, E> {
        Ok(Unique(value.into()))
    }
    fn visit_i64<E>(self, value: i64) -> Result<Unique, E> {
        Ok(Unique(value.into()))
    }
    fn visit_u64<E>(self, value: u64) -> Result<Unique, E> {
        Ok(Unique(value.into()))
    }
    fn visit_f64<E>(self, value: f64) -> Result<Unique, E> {
        Ok(Unique(value.into()))
    }
    fn visit_str<E>(self, value: &str) -> Result<Unique, E> {
        Ok(Unique(value.into()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Unique, A::Error> {
        let mut items = Vec::new();
        while let Some(Unique(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(Unique(Value::Array(items)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Unique, A::Error> {
        let mut object = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(serde::de::Error::custom("Chave JSON repetida"));
            }
            object.insert(key, map.next_value::<Unique>()?.0);
        }
        Ok(Unique(Value::Object(object)))
    }
}

pub(super) fn parse(bytes: &[u8]) -> serde_json::Result<Value> {
    serde_json::from_slice::<Unique>(bytes).map(|v| v.0)
}

pub fn body_only(req: &Request, allowed: &[&str]) -> Result<(), String> {
    let fields = req.body.as_object().ok_or("Esperado objeto JSON")?;
    if fields.keys().any(|name| !allowed.contains(&name.as_str())) {
        return Err("Campo JSON não permitido".into());
    }
    Ok(())
}

pub fn body_int(req: &Request, key: &str) -> Result<i64, String> {
    req.body
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| "Esperado inteiro JSON".into())
}

pub fn body_text(req: &Request, key: &str) -> Result<String, String> {
    req.body
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "Esperado texto JSON".into())
}

pub fn body_bool(req: &Request, key: &str) -> Result<bool, String> {
    req.body
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| "Esperado booleano JSON".into())
}

fn array<T>(
    req: &Request,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
    error: &str,
) -> Result<Vec<T>, String> {
    let values = req
        .body
        .get(key)
        .and_then(Value::as_array)
        .ok_or("Esperada lista JSON")?;
    values
        .iter()
        .map(|item| read(item).ok_or_else(|| error.to_owned()))
        .collect()
}

pub fn body_ints(req: &Request, key: &str) -> Result<Vec<i64>, String> {
    array(req, key, Value::as_i64, "Esperada lista de inteiros JSON")
}

pub fn body_texts(req: &Request, key: &str) -> Result<Vec<String>, String> {
    array(
        req,
        key,
        |v| v.as_str().map(str::to_owned),
        "Esperada lista de textos JSON",
    )
}

pub fn body_bools(req: &Request, key: &str) -> Result<Vec<bool>, String> {
    array(req, key, Value::as_bool, "Esperada lista de booleanos JSON")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_request;

    #[test]
    fn duplicate_keys_and_exact_numbers() {
        for input in [
            r#"{"id":1,"id":2}"#,
            r#"[{"a":1,"\u0061":2}]"#,
            "null null",
            "1e500",
        ] {
            assert!(parse(input.as_bytes()).is_err());
        }
        let input = r#"{"id":9007199254740993,"ok":true,"nome":"ação","lista":[null,1.2,-3,18446744073709551615]}"#;
        let body = parse(input.as_bytes()).unwrap();
        assert_eq!(body, serde_json::from_str::<Value>(input).unwrap());
        let req = mock_request("POST", "/", body);
        assert_eq!(body_int(&req, "id"), Ok(9007199254740993));
        assert_eq!(body_text(&req, "nome"), Ok("ação".into()));
        assert_eq!(body_bool(&req, "ok"), Ok(true));
        assert!(body_only(&req, &["id", "nome", "lista", "ok"]).is_ok());
        assert!(body_only(&req, &["id"]).is_err());
    }

    #[test]
    fn typed_arrays_reject_partial_results_and_coercion() {
        let req = mock_request(
            "POST",
            "/",
            serde_json::json!({
                "ids": [i64::MIN, 9007199254740993_i64, i64::MAX],
                "flags":[true,false], "names":["ação",""], "empty":[], "scalar":1
            }),
        );
        assert_eq!(
            body_ints(&req, "ids").unwrap(),
            [i64::MIN, 9007199254740993, i64::MAX]
        );
        assert_eq!(body_bools(&req, "flags").unwrap(), [true, false]);
        assert_eq!(body_texts(&req, "names").unwrap(), ["ação", ""]);
        assert!(body_ints(&req, "empty").unwrap().is_empty());
        for key in ["flags", "names", "absent", "scalar"] {
            assert!(body_ints(&req, key).is_err());
        }
        for invalid in [
            "1.0",
            "null",
            "true",
            "[]",
            "{}",
            "18446744073709551615",
            r#""2""#,
        ] {
            let input = format!(r#"{{"ids":[1,{invalid}]}}"#);
            let req = mock_request("POST", "/", parse(input.as_bytes()).unwrap());
            assert!(body_ints(&req, "ids").is_err());
            assert!(body_texts(&req, "ids").is_err());
            assert!(body_bools(&req, "ids").is_err());
        }
    }

    #[test]
    fn invalid_fields_are_recoverable() {
        for value in [
            serde_json::json!(1.0),
            serde_json::json!("3"),
            Value::Null,
            serde_json::json!(u64::MAX),
        ] {
            let req = mock_request("POST", "/", serde_json::json!({"n":value}));
            assert!(body_int(&req, "n").is_err());
            assert!(body_bool(&req, "n").is_err());
            assert!(body_text(&req, "missing").is_err());
        }
        assert!(body_only(&mock_request("POST", "/", Value::Null), &[]).is_err());
    }
}
