//! Biblioteca padrão da Sentinela.
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Component, Path},
    time::{SystemTime, UNIX_EPOCH},
};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

mod shutdown;
pub use shutdown::{interruptible_file, shutdown_requested, watch_shutdown};
mod maps;
mod series;
mod stats;
pub use maps::*;
pub use series::*;
pub use stats::*;

pub type Document = serde_json::Value;
pub type Bytes = Vec<u8>;
type Result<T> = std::result::Result<T, String>;

pub fn utf8_encode(s: &str) -> Bytes {
    s.as_bytes().to_vec()
}
pub fn utf8_decode(b: &[u8]) -> Result<String> {
    std::str::from_utf8(b)
        .map(str::to_owned)
        .map_err(|_| "UTF-8 inválido".into())
}
pub fn bytes_len(b: &[u8]) -> i64 {
    b.len() as i64
}
pub fn bytes_slice(b: &[u8], start: i64, end: i64) -> Result<Bytes> {
    if start >= 0 && end >= start && end as u64 <= b.len() as u64 {
        Ok(b[start as usize..end as usize].to_vec())
    } else {
        Err("Intervalo de bytes inválido".into())
    }
}
pub fn base64_encode(b: &[u8]) -> String {
    STANDARD.encode(b)
}
pub fn base64_decode(s: &str) -> Result<Bytes> {
    STANDARD.decode(s).map_err(|_| "Base64 inválido".into())
}
pub fn sha256(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

pub fn path_join(base: &str, relative: &str) -> Result<String> {
    let child = Path::new(relative);
    if relative.is_empty()
        || base.contains('\0')
        || relative.contains('\0')
        || child
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err("Caminho relativo inválido".into());
    }
    Ok(Path::new(base).join(child).to_string_lossy().into_owned())
}
pub fn path_name(s: &str) -> Option<String> {
    Path::new(s).file_name()?.to_str().map(str::to_owned)
}
pub fn path_extension(s: &str) -> Option<String> {
    Path::new(s).extension()?.to_str().map(str::to_owned)
}
const MAX_FILE_BYTES: i64 = 64 * 1024 * 1024;

pub fn read_bytes(path: &str, limit: i64) -> Result<Bytes> {
    if !(0..=MAX_FILE_BYTES).contains(&limit) {
        return Err("Limite de leitura inválido".into());
    }
    let p = Path::new(path);
    if !p.is_file() {
        return Err("Esperado arquivo regular".into());
    }
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = options.open(p).map_err(|_| "Falha ao abrir arquivo")?;
    // O caminho pode ter mudado desde is_file(). Confira o descritor aberto.
    let metadata = file.metadata().map_err(|_| "Falha ao consultar arquivo")?;
    if !metadata.is_file() {
        return Err("Esperado arquivo regular".into());
    }
    if metadata.len() > limit as u64 {
        return Err("Arquivo excede o limite".into());
    }
    let mut data = Vec::new();
    data.try_reserve_exact(metadata.len() as usize + 1)
        .map_err(|_| "Memória insuficiente para leitura")?;
    // A leitura continua limitada mesmo se o tamanho mudar após metadata().
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Falha de leitura")?;
    if data.len() > limit as usize {
        return Err("Arquivo excede o limite".into());
    }
    Ok(data)
}
pub fn read_text(path: &str, limit: i64) -> Result<String> {
    String::from_utf8(read_bytes(path, limit)?).map_err(|_| "UTF-8 inválido".into())
}

/// Publica um arquivo completo no mesmo diretório, sem substituir um destino existente.
pub fn write_bytes(path: &str, data: &[u8], limit: i64) -> Result<()> {
    if !(0..=MAX_FILE_BYTES).contains(&limit) {
        return Err("Limite de gravação inválido".into());
    }
    if data.len() > limit as usize {
        return Err("Dados excedem o limite".into());
    }
    let path = Path::new(path);
    let parent = path.parent().ok_or("Caminho de saída inválido")?;
    let mut tmp =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| "Falha ao criar temporário")?;
    tmp.write_all(data).map_err(|_| "Falha ao gravar dados")?;
    tmp.as_file()
        .sync_all()
        .map_err(|_| "Falha ao sincronizar dados")?;
    tmp.persist_noclobber(path)
        .map_err(|e| match e.error.kind() {
            std::io::ErrorKind::AlreadyExists => "Arquivo de destino já existe",
            _ => "Falha ao publicar arquivo",
        })?;
    Ok(())
}

pub fn write_text(path: &str, text: &str, limit: i64) -> Result<()> {
    write_bytes(path, text.as_bytes(), limit)
}

pub fn monotonic_ms() -> i64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

pub fn utc_now_ms() -> Result<i64> {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Relógio anterior a 1970")?;
    i64::try_from(t.as_millis()).map_err(|_| "Relógio fora do intervalo".into())
}
pub fn utc_parse_ms(s: &str) -> Result<i64> {
    // O parser RFC 3339 pode normalizar um segundo intercalar. A API deve rejeitá-lo.
    if s.as_bytes().get(17..19) == Some(b"60") {
        return Err("Segundo intercalar não suportado".into());
    }
    let dt = OffsetDateTime::parse(s, &Rfc3339).map_err(|_| "Data RFC 3339 inválida")?;
    let ms = dt.unix_timestamp_nanos().div_euclid(1_000_000) as i64;
    instant(ms)?;
    Ok(ms)
}
fn instant(ms: i64) -> Result<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .filter(|t| (0..=9999).contains(&t.year()))
        .ok_or_else(|| "Data UTC fora do intervalo".into())
}
pub fn utc_format_ms(ms: i64) -> Result<String> {
    let t = instant(ms)?;
    Ok(format!(
        "{}T{:02}:{:02}:{:02}.{:03}Z",
        t.date(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    ))
}
pub fn utc_date(ms: i64) -> Result<String> {
    Ok(instant(ms)?.date().to_string())
}

pub fn json_parse(s: &str) -> Result<Document> {
    serde_json::from_str(s)
        .map_err(|e| format!("JSON inválido na linha {}, coluna {}", e.line(), e.column()))
}
pub fn json_stringify(d: &Document) -> String {
    d.to_string()
}
pub fn json_has(d: &Document, p: &str) -> bool {
    d.pointer(p).is_some()
}
fn field<'a>(d: &'a Document, p: &str) -> Result<&'a Document> {
    d.pointer(p).ok_or_else(|| "Campo JSON ausente".into())
}
pub fn json_text(d: &Document, p: &str) -> Result<String> {
    field(d, p)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "Esperado texto JSON".into())
}
pub fn json_int(d: &Document, p: &str) -> Result<i64> {
    field(d, p)?
        .as_i64()
        .ok_or_else(|| "Esperado inteiro JSON".into())
}
pub fn json_float(d: &Document, p: &str) -> Result<f64> {
    field(d, p)?
        .as_f64()
        .ok_or_else(|| "Esperado número JSON".into())
}
pub fn json_bool(d: &Document, p: &str) -> Result<bool> {
    field(d, p)?
        .as_bool()
        .ok_or_else(|| "Esperado booleano JSON".into())
}
pub fn json_array_len(d: &Document, p: &str) -> Result<i64> {
    field(d, p)?
        .as_array()
        .map(|a| a.len() as i64)
        .ok_or_else(|| "Esperada lista JSON".into())
}

pub fn json_kind(d: &Document, p: &str) -> Result<String> {
    Ok(match field(d, p)? {
        Document::Null => "null",
        Document::Bool(_) => "boolean",
        Document::Number(_) => "number",
        Document::String(_) => "string",
        Document::Array(_) => "array",
        Document::Object(_) => "object",
    }
    .to_owned())
}

pub fn json_keys(d: &Document, p: &str) -> Result<Vec<String>> {
    let object = field(d, p)?.as_object().ok_or("Esperado objeto JSON")?;
    let mut keys: Vec<_> = object.keys().cloned().collect();
    keys.sort_unstable();
    Ok(keys)
}

// Escapa um segmento literal, inclusive chaves vazias ou com barras.
pub fn json_child(pointer: &str, key: &str) -> String {
    let mut path = String::with_capacity(pointer.len() + key.len() + 1);
    path.push_str(pointer);
    path.push('/');
    for ch in key.chars() {
        match ch {
            '~' => path.push_str("~0"),
            '/' => path.push_str("~1"),
            other => path.push(other),
        }
    }
    path
}

fn json_list<T>(
    d: &Document,
    p: &str,
    kind: &str,
    get: impl Fn(&Document) -> Option<T>,
) -> Result<Vec<T>> {
    let values = field(d, p)?.as_array().ok_or("Esperada lista JSON")?;
    let mut result = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        result.push(get(value).ok_or_else(|| format!("Esperado {kind} JSON no índice {index}"))?);
    }
    Ok(result)
}

pub fn json_ints(d: &Document, p: &str) -> Result<Vec<i64>> {
    json_list(d, p, "inteiro", Document::as_i64)
}
pub fn json_floats(d: &Document, p: &str) -> Result<Vec<f64>> {
    json_list(d, p, "número", Document::as_f64)
}
pub fn json_texts(d: &Document, p: &str) -> Result<Vec<String>> {
    json_list(d, p, "texto", |v| v.as_str().map(str::to_owned))
}
pub fn json_bools(d: &Document, p: &str) -> Result<Vec<bool>> {
    json_list(d, p, "booleano", Document::as_bool)
}

pub fn text_starts(s: &str, prefix: &str) -> bool {
    s.starts_with(prefix)
}
pub fn text_ends(s: &str, suffix: &str) -> bool {
    s.ends_with(suffix)
}
pub fn text_join(values: &[String], sep: &str) -> String {
    values.join(sep)
}
/// Conta linhas sem materializar um vetor de String.
pub fn text_count_lines_starting(s: &str, prefix: &str) -> i64 {
    s.lines().filter(|line| line.starts_with(prefix)).count() as i64
}
pub fn text_lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_owned).collect()
}
pub fn parse_bool(s: &str) -> Result<bool> {
    s.parse().map_err(|_| "Booleano inválido".into())
}
pub fn int_sum(values: &[i64]) -> Result<i64> {
    i64::try_from(values.iter().map(|&n| n as i128).sum::<i128>())
        .map_err(|_| "Soma fora de i64".into())
}
pub fn int_min(values: &[i64]) -> Option<i64> {
    values.iter().min().copied()
}
pub fn int_max(values: &[i64]) -> Option<i64> {
    values.iter().max().copied()
}
pub fn int_is_sorted(values: &[i64]) -> bool {
    values.is_sorted()
}
pub fn int_argmin(values: &[i64]) -> Option<i64> {
    values
        .iter()
        .enumerate()
        .min_by_key(|(_, x)| *x)
        .map(|(i, _)| i as i64)
}
pub fn int_argmax(values: &[i64]) -> Option<i64> {
    values
        .iter()
        .enumerate()
        .min_by_key(|(_, x)| std::cmp::Reverse(*x))
        .map(|(i, _)| i as i64)
}
#[test]
fn arg_extrema() {
    assert_eq!(int_argmin(&[]), None);
    assert_eq!(int_argmax(&[]), None);
    assert_eq!(int_argmax(&[i64::MIN, 3, 3]), Some(1));
    assert_eq!(int_argmin(&[2, i64::MIN, i64::MIN]), Some(1));
    assert!(int_is_sorted(&[1, 1, 3]));
    assert!(!int_is_sorted(&[2, 1]));
}
pub fn int_sorted(values: &[i64]) -> Vec<i64> {
    let mut out = values.to_vec();
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn count_lines_matches_materialized_text() {
        for text in [
            "",
            "\n",
            "α\nαção\r\n",
            "ação\r\nx\n\nÁ",
            "a\rb",
            "á\nç",
            "x\r",
        ] {
            let lines = text_lines(text);
            for prefix in ["", "α", "a", "ação", "x\r", "Á", "a\r", "ç"] {
                let expected = lines
                    .iter()
                    .filter(|line| text_starts(line, prefix))
                    .count();
                assert_eq!(text_count_lines_starting(text, prefix), expected as i64);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_fifo_and_large_sparse_file() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("fifo");
        rustix::fs::mkfifoat(rustix::fs::CWD, &fifo, rustix::fs::Mode::RUSR).unwrap();
        assert!(read_bytes(fifo.to_str().unwrap(), 10).is_err());
        let sparse = dir.path().join("sparse");
        std::fs::File::create(&sparse)
            .unwrap()
            .set_len(1 << 30)
            .unwrap();
        assert_eq!(
            read_bytes(sparse.to_str().unwrap(), 64).unwrap_err(),
            "Arquivo excede o limite"
        );
    }

    #[test]
    fn publish_limits_and_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saída.txt");
        let name = path.to_str().unwrap();
        for limit in [-1, 0, 1, MAX_FILE_BYTES + 1] {
            assert!(write_text(name, "á", limit).is_err());
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
        write_text(name, "á", 2).unwrap();
        assert!(write_bytes(name, &[255], 1).is_err());
        assert_eq!(read_text(name, 2).unwrap(), "á");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        let empty = dir.path().join("empty");
        write_bytes(empty.to_str().unwrap(), &[], 0).unwrap();
        assert_eq!(empty.metadata().unwrap().len(), 0);
    }

    #[test]
    fn single_writer_wins() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("output");
        let name = path.to_str().unwrap();
        let winners = std::thread::scope(|scope| {
            let handles = (0..8u8)
                .map(|n| scope.spawn(move || write_bytes(name, &[n; 4096], 4096).map(|_| n)))
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .filter_map(|h| h.join().unwrap().ok())
                .collect::<Vec<_>>()
        });
        assert_eq!(winners.len(), 1);
        assert_eq!(read_bytes(name, 4096).unwrap(), vec![winners[0]; 4096]);
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn codecs() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&bytes)).unwrap(), bytes);
        assert!(utf8_decode(&bytes).is_err());
        assert_eq!(bytes_slice(&bytes, 256, 256).unwrap(), Vec::<u8>::new());
        assert!(bytes_slice(&bytes, -1, 0).is_err());
        assert!(bytes_slice(&bytes, 0, 257).is_err());
    }

    #[test]
    fn paths_and_limits() {
        assert!(path_join("src", "/etc").is_err());
        assert!(path_join("src", "a/../b").is_err());
        assert!(path_join("src", "a\0b").is_err());
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let size = std::fs::metadata(path).unwrap().len() as i64;
        assert_eq!(bytes_len(&read_bytes(path, size).unwrap()), size);
        for n in [-1, 0, size - 1, 67108865] {
            assert!(read_bytes(path, n).is_err())
        }
    }

    #[test]
    fn json_arrays_and_keys() {
        let d = json_parse(r#"{"z":[], "a~/":{"":[9223372036854775807,-1]}, "n":null}"#).unwrap();
        assert_eq!(json_keys(&d, "").unwrap(), ["a~/", "n", "z"]);
        let path = json_child(&json_child("", "a~/"), "");
        assert_eq!(path, "/a~0~1/");
        assert_eq!(json_ints(&d, &path).unwrap(), [i64::MAX, -1]);
        assert_eq!(json_kind(&d, "/n").unwrap(), "null");
        assert!(json_kind(&d, "/missing").is_err());
        assert!(json_keys(&d, "/z").is_err());
        assert!(json_texts(&d, "/z").unwrap().is_empty());
        assert!(json_texts(&d, "/n").is_err());
        assert_eq!(json_child("", "~1"), "/~01");
    }

    #[test]
    fn json_array_types() {
        let d = json_parse(r#"[[true,false],["ação",""],[1,2.5]]"#).unwrap();
        assert_eq!(json_bools(&d, "/0").unwrap(), [true, false]);
        assert_eq!(json_texts(&d, "/1").unwrap(), ["ação", ""]);
        assert_eq!(json_floats(&d, "/2").unwrap(), [1., 2.5]);
        for text in [
            "[0,null]",
            "[0,true]",
            "[0,1.0]",
            "[0,9223372036854775808]",
            r#"[0,"1"]"#,
        ] {
            let error = json_ints(&json_parse(text).unwrap(), "").unwrap_err();
            assert_eq!(error, "Esperado inteiro JSON no índice 1");
        }
    }

    #[test]
    fn json_pointers() {
        let d = json_parse(r#"{"a/b":{"~":[null,9223372036854775807,"1"]}}"#).unwrap();
        assert!(json_has(&d, "/a~1b/~0/0"));
        assert!(!json_has(&d, "/a~1b/~0/3"));
        assert_eq!(json_int(&d, "/a~1b/~0/1").unwrap(), i64::MAX);
        assert!(json_int(&d, "/a~1b/~0/2").is_err());
        assert!(json_parse("[1,]").is_err());
    }

    #[test]
    fn calendar() {
        for ms in [-62167219200000, -1, 0, 1709164800000, 253402300799999] {
            assert_eq!(utc_parse_ms(&utc_format_ms(ms).unwrap()).unwrap(), ms);
        }
        assert_eq!(utc_parse_ms("1969-12-31T23:59:59.999999Z").unwrap(), -1);
        assert_eq!(utc_parse_ms("1970-01-01T03:00:00+03:00").unwrap(), 0);
        assert_eq!(utc_format_ms(0).unwrap(), "1970-01-01T00:00:00.000Z");
        assert!(utc_parse_ms("0000-01-01T00:00:00+01:00").is_err());
        assert!(utc_parse_ms("9999-12-31T23:59:59-01:00").is_err());
        assert!(utc_format_ms(i64::MAX).is_err());
        assert!(utc_parse_ms("2024-01-01T00:00:00").is_err());
        assert!(utc_parse_ms("2016-12-31T23:59:60Z").is_err());
    }

    #[test]
    fn empty_and_extreme_numbers() {
        assert_eq!(int_sum(&[]).unwrap(), 0);
        assert_eq!(int_min(&[]), None);
        assert_eq!(int_max(&[]), None);
        assert_eq!(int_sum(&[i64::MAX, 1, -1]).unwrap(), i64::MAX);
        assert!(int_sum(&[i64::MIN, -1]).is_err());
    }
}
