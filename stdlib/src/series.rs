//! Transformações de séries, textos, documentos e datas para a API nativa.
use super::{field, instant, Bytes, Document, Result};

fn buffer<T>(n: usize) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| "Memória insuficiente para a série")?;
    Ok(out)
}

pub fn int_unique_sorted(v: &[i64]) -> Result<Vec<i64>> {
    let mut out = buffer(v.len())?;
    out.extend_from_slice(v);
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

pub fn int_cumsum(v: &[i64]) -> Result<Vec<i64>> {
    let mut out = buffer(v.len())?;
    let mut sum = 0_i64;
    for &x in v {
        sum = sum
            .checked_add(x)
            .ok_or("Soma acumulada fora do intervalo")?;
        out.push(sum);
    }
    Ok(out)
}

pub fn int_diff(v: &[i64]) -> Result<Vec<i64>> {
    let mut out = buffer(v.len().saturating_sub(1))?;
    for pair in v.windows(2) {
        out.push(
            pair[1]
                .checked_sub(pair[0])
                .ok_or("Diferença fora do intervalo")?,
        );
    }
    Ok(out)
}

pub fn int_product(v: &[i64]) -> Result<i64> {
    if v.contains(&0) {
        return Ok(0);
    }
    v.iter().try_fold(1_i64, |a, &b| {
        a.checked_mul(b)
            .ok_or_else(|| "Produto fora do intervalo".into())
    })
}

// Exigem entrada crescente. Verificar a pré-condição uma vez antes de buscas repetidas.
pub fn int_lower_bound(v: &[i64], x: i64) -> i64 {
    v.partition_point(|&item| item < x) as i64
}
pub fn int_upper_bound(v: &[i64], x: i64) -> i64 {
    v.partition_point(|&item| item <= x) as i64
}

pub fn text_count(s: &str, sep: &str) -> Result<i64> {
    if sep.is_empty() {
        return Err("Separador vazio".into());
    }
    Ok(s.matches(sep).count() as i64)
}
pub fn text_before(s: &str, sep: &str) -> Result<String> {
    Ok(split(s, sep)?.0.to_owned())
}
pub fn text_after(s: &str, sep: &str) -> Result<String> {
    Ok(split(s, sep)?.1.to_owned())
}
fn split<'a>(s: &'a str, sep: &str) -> Result<(&'a str, &'a str)> {
    if sep.is_empty() {
        return Err("Separador vazio".into());
    }
    s.split_once(sep).ok_or_else(|| "Separador ausente".into())
}
pub fn text_slice(s: &str, start: i64, end: i64) -> Result<String> {
    if start < 0 || end < start || end as u64 > s.len() as u64 {
        return Err("Intervalo inválido".into());
    }
    let mut positions = s
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(s.len()));
    let a = positions.nth(start as usize).ok_or("Início inválido")?;
    if start == end {
        return Ok(String::new());
    }
    let b = positions
        .nth((end - start - 1) as usize)
        .ok_or("Fim inválido")?;
    Ok(s[a..b].to_owned())
}
pub fn text_reverse(s: &str) -> String {
    s.chars().rev().collect()
}
pub fn text_normalize_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ')
        }
        out.push_str(word);
    }
    out
}
pub fn utc_start_day_ms(ms: i64) -> Result<i64> {
    instant(ms)?;
    Ok(ms.div_euclid(86_400_000) * 86_400_000)
}
pub fn utc_weekday(ms: i64) -> Result<i64> {
    Ok(instant(ms)?.weekday().number_from_monday().into())
}
pub fn utc_add_days(ms: i64, days: i64) -> Result<i64> {
    instant(ms)?;
    let out = days
        .checked_mul(86_400_000)
        .and_then(|delta| ms.checked_add(delta))
        .ok_or("Data fora do intervalo")?;
    instant(out)?;
    Ok(out)
}
pub fn hex_encode(data: &[u8]) -> Result<String> {
    let digits = b"0123456789abcdef";
    let mut out = String::new();
    out.try_reserve_exact(data.len().checked_mul(2).ok_or("Tamanho excessivo")?)
        .map_err(|_| "Memória insuficiente")?;
    for &b in data {
        out.push(digits[(b >> 4) as usize] as char);
        out.push(digits[(b & 15) as usize] as char);
    }
    Ok(out)
}
pub fn hex_decode(s: &str) -> Result<Bytes> {
    let (pairs, remainder) = s.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("Hexadecimal incompleto".into());
    }
    let mut out = buffer(s.len() / 2)?;
    let digit = |b: u8| (b as char).to_digit(16).ok_or("Hexadecimal inválido");
    for pair in pairs {
        out.push(((digit(pair[0])? << 4) | digit(pair[1])?) as u8);
    }
    Ok(out)
}
pub fn json_get(doc: &Document, p: &str) -> Result<Document> {
    field(doc, p).cloned()
}
pub fn json_is_null(doc: &Document, p: &str) -> Result<bool> {
    Ok(field(doc, p)?.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        float_iqr, float_mad, float_mae, float_max, float_min, float_range, float_rmse,
        utc_parse_ms,
    };
    #[test]
    fn series_limits() {
        assert!(int_cumsum(&[i64::MAX, 1]).is_err());
        assert!(int_diff(&[i64::MIN, 1]).is_err());
        assert!(int_diff(&[]).unwrap().is_empty());
        assert_eq!(int_product(&[]).unwrap(), 1);
        assert!(int_product(&[i64::MIN, -1]).is_err());
        assert_eq!(int_product(&[i64::MAX, 2, 0]).unwrap(), 0);
        assert_eq!(int_lower_bound(&[], 1), 0);
        let v = [-5, 1, 1, 1, 3, 6];
        for x in -6..8 {
            assert_eq!(
                int_lower_bound(&v, x),
                v.iter().filter(|&&n| n < x).count() as i64
            );
            assert_eq!(
                int_upper_bound(&v, x),
                v.iter().filter(|&&n| n <= x).count() as i64
            );
        }
    }

    #[test]
    fn robust_stats() {
        let data = [9., 1., 2., 3.];
        assert_eq!(float_mad(&data).unwrap(), 1.);
        assert_eq!(float_iqr(&data).unwrap(), 2.75);
        assert_eq!(data, [9., 1., 2., 3.]);
        assert!(float_range(&[-f64::MAX, f64::MAX]).is_err());
        for f in [float_min, float_max, float_mad, float_range, float_iqr] {
            assert!(f(&[]).is_err());
            assert!(f(&[f64::NAN]).is_err());
            assert!(f(&[f64::INFINITY]).is_err());
        }
        for f in [float_mae, float_rmse] {
            assert_eq!(f(&[f64::MAX; 2], &[0.; 2]).unwrap(), f64::MAX);
            assert_eq!(f(&[1.; 2], &[1.; 2]).unwrap(), 0.);
            assert!(f(&[f64::NAN], &[1.]).is_err());
            assert!(f(&[1.], &[]).is_err());
            assert!(f(&[], &[]).is_err());
        }
        assert_eq!(float_mae(&[0., 0.], &[3., 4.]).unwrap(), 3.5);
        assert_eq!(float_rmse(&[0., 0.], &[3., 4.]).unwrap(), 12.5_f64.sqrt());
    }

    #[test]
    fn unicode_and_bytes() {
        assert_eq!(text_slice("🌍é", 2, 2).unwrap(), "");
        assert!(text_slice("🌍é", 0, 3).is_err());
        assert!(text_slice("🌍é", -1, 0).is_err());
        assert_eq!(text_normalize_spaces(" a\t\n\u{a0}b "), "a b");
        assert!(text_before("a", "").is_err());
        assert!(text_after("a", "=").is_err());
        assert!(text_count("a", "").is_err());
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(hex_decode(&hex_encode(&bytes).unwrap()).unwrap(), bytes);
        for bad in ["a", "zz", "é", "0 "] {
            assert!(hex_decode(bad).is_err());
        }
    }

    #[test]
    fn utc_and_documents() {
        let day = utc_parse_ms("2024-02-28T12:01:00Z").unwrap();
        assert_eq!(
            utc_add_days(day, 1).unwrap(),
            utc_parse_ms("2024-02-29T12:01:00Z").unwrap()
        );
        assert!(utc_add_days(0, i64::MAX).is_err());
        assert!(utc_start_day_ms(i64::MIN).is_err());
        let d = serde_json::json!({"a/b":[null]});
        assert!(json_is_null(&d, "/a~1b/0").unwrap());
        assert!(json_get(&d, "/a/b").is_err());
    }
}
