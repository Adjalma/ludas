use super::Result;

fn finite(value: f64) -> Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err("Valor ou cálculo fora do intervalo finito".into())
    }
}

// Compensação de Neumaier para parcelas de magnitudes muito diferentes.
fn compensated(values: impl Iterator<Item = f64>) -> Result<f64> {
    let (mut sum, mut correction) = (0.0_f64, 0.0);
    for x in values {
        let next = sum + x;
        correction += if sum.abs() >= x.abs() {
            (sum - next) + x
        } else {
            (x - next) + sum
        };
        sum = next;
    }
    finite(sum + correction)
}

pub fn float_sum(values: &[f64]) -> Result<f64> {
    compensated(values.iter().copied())
}

pub fn float_mean(values: &[f64]) -> Result<f64> {
    if values.is_empty() {
        return Err("Média de lista vazia".into());
    }
    let n = values.len() as f64;
    match float_sum(values) {
        Ok(sum) => Ok(sum / n),
        Err(_) => {
            let scale = values.iter().fold(0.0_f64, |a, x| a.max(x.abs()));
            finite((compensated(values.iter().map(|x| x / scale))? / n) * scale)
        }
    }
}

fn magnitude(values: &[f64]) -> Result<f64> {
    let mut scale = 0.0_f64;
    for &x in values {
        scale = scale.max(finite(x)?.abs());
    }
    Ok(scale)
}

// A escala mantém os quadrados em [0, 1], mesmo para extremos de f64.
fn quadratic(values: &[f64], divisor: f64) -> Result<f64> {
    let scale = magnitude(values)?;
    if scale == 0.0 {
        return Ok(0.0);
    }
    let squares = compensated(values.iter().map(|x| (x / scale).powi(2)))?;
    finite(scale * (squares / divisor).sqrt())
}

pub fn float_rms(values: &[f64]) -> Result<f64> {
    if values.is_empty() {
        return Err("Amostra vazia".into());
    }
    quadratic(values, values.len() as f64)
}

pub fn float_norm(values: &[f64]) -> Result<f64> {
    quadratic(values, 1.0)
}

pub fn float_dot(a: &[f64], b: &[f64]) -> Result<f64> {
    if a.len() != b.len() {
        return Err("Vetores com tamanhos diferentes".into());
    }
    compensated(a.iter().zip(b).map(|(x, y)| x * y))
}

// A correção da média em coordenadas locais preserva diferenças pequenas
// mesmo quando a média absoluta cai entre dois números representáveis.
fn centered(values: &[f64]) -> Result<(f64, impl Iterator<Item = f64> + Clone + '_)> {
    let mean = float_mean(values)?;
    let distance = values.iter().fold(0.0_f64, |a, x| a.max((x - mean).abs()));
    let scale = distance.min(f64::MAX);
    let normalized = values.iter().map(move |&x| {
        if scale == 0.0 {
            0.0
        } else if distance.is_finite() {
            (x - mean) / scale
        } else {
            x / scale - mean / scale
        }
    });
    let offset = compensated(normalized.clone())? / values.len() as f64;
    Ok((scale, normalized.map(move |x| x - offset)))
}

fn deviation(values: &[f64], correction: usize) -> Result<f64> {
    if correction != 0 && values.len() <= correction {
        return Err("São necessárias pelo menos duas observações".into());
    }
    let (scale, centered) = centered(values)?;
    let squares = compensated(centered.map(|x| x * x))?;
    finite(scale * (squares / (values.len() - correction) as f64).sqrt())
}

pub fn float_stddev(values: &[f64]) -> Result<f64> {
    deviation(values, 0)
}

pub fn float_variance(values: &[f64]) -> Result<f64> {
    finite(float_stddev(values)?.powi(2))
}

pub fn float_sample_stddev(values: &[f64]) -> Result<f64> {
    deviation(values, 1)
}

pub fn float_sample_variance(values: &[f64]) -> Result<f64> {
    finite(float_sample_stddev(values)?.powi(2))
}

fn similarity(
    a: impl Iterator<Item = f64> + Clone,
    b: impl Iterator<Item = f64> + Clone,
) -> Result<f64> {
    let aa = compensated(a.clone().map(|x| x * x))?;
    let bb = compensated(b.clone().map(|x| x * x))?;
    let ab = compensated(a.zip(b).map(|(x, y)| x * y))?;
    Ok(finite(ab / (aa * bb).sqrt())?.clamp(-1.0, 1.0))
}

pub fn float_cosine(a: &[f64], b: &[f64]) -> Result<f64> {
    if a.len() != b.len() {
        return Err("Vetores com tamanhos diferentes".into());
    }
    let (x, y) = (magnitude(a)?, magnitude(b)?);
    if x == 0.0 || y == 0.0 {
        return Err("Similaridade exige dois vetores de norma não nula".into());
    }
    similarity(a.iter().map(|n| n / x), b.iter().map(|n| n / y))
}

pub fn float_pearson(a: &[f64], b: &[f64]) -> Result<f64> {
    if a.len() != b.len() || a.len() < 2 {
        return Err("Correlação exige pelo menos dois pares de observações".into());
    }
    let (x, left) = centered(a)?;
    let (y, right) = centered(b)?;
    if x == 0.0 || y == 0.0 {
        return Err("Correlação indefinida para série constante".into());
    }
    similarity(left, right)
}

fn check_sample(values: &[f64]) -> Result<()> {
    if values.is_empty() {
        return Err("Amostra vazia".into());
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err("Amostra contém valor não finito".into());
    }
    Ok(())
}

fn check_probability(q: f64) -> Result<()> {
    if !(0.0..=1.0).contains(&q) {
        return Err("Probabilidade fora do intervalo [0, 1]".into());
    }
    Ok(())
}

fn copy_sample(values: &[f64]) -> Result<Vec<f64>> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(values.len())
        .map_err(|_| "Memória insuficiente para a amostra")?;
    copy.extend_from_slice(values);
    Ok(copy)
}

// Interpolação linear (tipo 7). A diferença entre extremos de sinais
// opostos pode ultrapassar f64 mesmo quando o resultado é finito.
fn interpolate(a: f64, b: f64, t: f64) -> f64 {
    if a.is_sign_negative() != b.is_sign_negative() {
        a * (1.0 - t) + b * t
    } else {
        a + (b - a) * t
    }
}

pub fn float_quantile(values: &[f64], q: f64) -> Result<f64> {
    check_sample(values)?;
    check_probability(q)?;
    if q == 0.0 {
        return Ok(values.iter().copied().fold(f64::INFINITY, f64::min));
    }
    if q == 1.0 {
        return Ok(values.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    }
    select_quantile(&mut copy_sample(values)?, q)
}

// A amostra já foi validada. Permite reutilizar o mesmo buffer no cálculo do MAD.
fn select_quantile(sample: &mut [f64], q: f64) -> Result<f64> {
    let pos = q * (sample.len() - 1) as f64;
    let (_, lower, rest) = sample.select_nth_unstable_by(pos as usize, f64::total_cmp);
    if pos.fract() == 0.0 {
        return Ok(*lower);
    }
    let upper = rest.iter().copied().fold(f64::INFINITY, f64::min);
    finite(interpolate(*lower, upper, pos.fract()))
}

pub fn float_median(values: &[f64]) -> Result<f64> {
    float_quantile(values, 0.5)
}

pub fn float_quantiles(values: &[f64], probabilities: &[f64]) -> Result<Vec<f64>> {
    check_sample(values)?;
    for &q in probabilities {
        check_probability(q)?;
    }
    if probabilities.is_empty() {
        return Ok(Vec::new());
    }
    let mut owned;
    let sample = if values.is_sorted_by(|a, b| !a.total_cmp(b).is_gt()) {
        values
    } else {
        owned = copy_sample(values)?;
        owned.sort_unstable_by(f64::total_cmp);
        &owned
    };
    let mut result = copy_sample(probabilities)?;
    for q in &mut result {
        let pos = *q * (sample.len() - 1) as f64;
        *q = finite(interpolate(
            sample[pos as usize],
            sample[pos.ceil() as usize],
            pos.fract(),
        ))?;
    }
    Ok(result)
}

pub fn float_min(v: &[f64]) -> Result<f64> {
    check_sample(v)?;
    Ok(v.iter().copied().fold(f64::INFINITY, f64::min))
}
pub fn float_max(v: &[f64]) -> Result<f64> {
    check_sample(v)?;
    Ok(v.iter().copied().fold(f64::NEG_INFINITY, f64::max))
}
pub fn float_range(v: &[f64]) -> Result<f64> {
    check_sample(v)?;
    let (lo, hi) = v
        .iter()
        .fold((v[0], v[0]), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    finite(hi - lo)
}
pub fn float_iqr(v: &[f64]) -> Result<f64> {
    let q = float_quantiles(v, &[0.25, 0.75])?;
    finite(q[1] - q[0])
}
pub fn float_mad(v: &[f64]) -> Result<f64> {
    check_sample(v)?;
    let mut d = copy_sample(v)?;
    let m = select_quantile(&mut d, 0.5)?;
    for x in &mut d {
        *x = finite((*x - m).abs())?;
    }
    select_quantile(&mut d, 0.5)
}
fn errors<'a>(a: &'a [f64], b: &'a [f64]) -> Result<impl Iterator<Item = f64> + Clone + 'a> {
    if a.len() != b.len() || a.is_empty() {
        return Err("Esperados vetores não vazios de mesmo tamanho".into());
    }
    Ok(a.iter().zip(b).map(|(x, y)| (x - y).abs()))
}
pub fn float_mae(a: &[f64], b: &[f64]) -> Result<f64> {
    let d = errors(a, b)?;
    let scale = d.clone().fold(0.0, f64::max);
    if scale == 0.0 {
        return compensated(d);
    }
    finite(compensated(d.map(|x| x / scale))? / a.len() as f64 * scale)
}
pub fn float_rmse(a: &[f64], b: &[f64]) -> Result<f64> {
    let d = errors(a, b)?;
    let scale = d.clone().fold(0.0, f64::max);
    if scale == 0.0 {
        return compensated(d);
    }
    finite((compensated(d.map(|x| (x / scale).powi(2)))? / a.len() as f64).sqrt() * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantiles_keep_input_and_probability_order() {
        let data = [9., 1., 5., 3.];
        assert_eq!(float_median(&data), Ok(4.));
        assert_eq!(
            float_quantiles(&data, &[1., 0.25, 0., 0.25]),
            Ok(vec![9., 2.5, 1., 2.5])
        );
        assert_eq!(data, [9., 1., 5., 3.]);
        assert_eq!(float_median(&[f64::MAX, -f64::MAX]), Ok(0.));
        assert_eq!(float_median(&[f64::MAX, f64::MAX]), Ok(f64::MAX));
        for n in 1..100 {
            let v: Vec<_> = (0..n).map(|i| f64::from(i * 37 % 11 - 5)).collect();
            let qs = [0., 0.01, 0.1, 0.5, 0.9, 0.99, 1.];
            let many = float_quantiles(&v, &qs).unwrap();
            for (q, expected) in qs.into_iter().zip(many) {
                assert_eq!(float_quantile(&v, q), Ok(expected));
            }
        }
    }

    #[test]
    fn reject_invalid_quantiles() {
        for q in [f64::NAN, f64::INFINITY, -0.1, 1.1] {
            assert!(float_quantile(&[1.], q).is_err());
            assert!(float_quantiles(&[1.], &[0., q]).is_err());
        }
        assert!(float_quantile(&[1., f64::NAN], 0.).is_err());
        assert!(float_quantiles(&[f64::NEG_INFINITY], &[]).is_err());
        assert!(float_median(&[]).is_err());
        assert_eq!(float_quantiles(&[1.], &[]), Ok(vec![]));
    }

    #[test]
    fn cancellation_and_scale() {
        assert_eq!(float_sum(&[1e16, 1., -1e16]), Ok(1.));
        assert_eq!(float_mean(&[f64::MAX; 2]), Ok(f64::MAX));
        assert_eq!(float_stddev(&[1e16, 1e16 + 2.]), Ok(1.));
        assert!((float_norm(&[3e200, 4e200]).unwrap() / 5e200 - 1.0).abs() <= f64::EPSILON);
        assert_eq!(float_stddev(&[-f64::MAX, f64::MAX]), Ok(f64::MAX));
        assert!(float_stddev(&[-f64::MAX, f64::MAX, f64::MAX]).unwrap() > 1e308);
        assert_eq!(float_variance(&[2., 4., 4., 4., 5., 5., 7., 9.]), Ok(4.));
        assert!(float_variance(&[-1e200, 1e200]).is_err());
    }

    #[test]
    fn invalid_and_empty_inputs() {
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(float_sum(&[x]).is_err());
            assert!(float_norm(&[x]).is_err());
            assert!(float_mean(&[x]).is_err());
            assert!(float_stddev(&[x]).is_err());
            assert!(float_variance(&[x]).is_err());
        }
        assert_eq!(float_sum(&[]), Ok(0.));
        assert_eq!(float_norm(&[]), Ok(0.));
        assert!(float_mean(&[]).is_err());
        assert!(float_variance(&[]).is_err());
    }
}

#[test]
fn vector_arithmetic() {
    assert_eq!(float_dot(&[1e20, 1., -1e20], &[1., 1., 1.]).unwrap(), 1.);
    assert_eq!(float_dot(&[], &[]).unwrap(), 0.);
    assert!(float_dot(&[1.], &[]).is_err());
    assert!(float_dot(&[f64::MAX], &[2.]).is_err());
    assert!(float_rms(&[]).is_err());
    assert!(float_rms(&[f64::NAN]).is_err());
    assert_eq!(float_rms(&[f64::MAX, -f64::MAX]).unwrap(), f64::MAX);
    assert_eq!(float_rms(&[0., 0.]).unwrap(), 0.);
    assert_eq!(
        float_quantiles(&[-1., 0., 2.], &[0.75, 0.5]).unwrap(),
        [1., 0.]
    );
}

#[test]
fn paired_statistics_and_sample_divisor() {
    let a = [1., 2., 3.];
    assert_eq!(float_sample_variance(&a), Ok(1.));
    assert_eq!(float_sample_stddev(&a), Ok(1.));
    assert_eq!(float_sample_variance(&[7.; 4]), Ok(0.));
    assert_eq!(float_pearson(&a, &[3., 2., 1.]), Ok(-1.));
    assert_eq!(float_pearson(&a, &[1., 3., 1.]), Ok(0.));
    assert_eq!(float_cosine(&[1., 0.], &[0., 1.]), Ok(0.));
    assert!((float_cosine(&[3., 4.], &[1., 0.]).unwrap() - 0.6).abs() < 1e-15);
    assert!((float_pearson(&a, &[1., 2., 4.]).unwrap() - (27_f64 / 28.).sqrt()).abs() < 1e-15);
}

#[test]
fn vector_extremes_and_invalid_pairs() {
    let tiny = f64::from_bits(1);
    assert_eq!(float_norm(&[tiny, 0.]), Ok(tiny));
    assert_eq!(float_cosine(&[tiny, -tiny], &[f64::MAX, -f64::MAX]), Ok(1.));
    assert_eq!(float_pearson(&[1e16, 1e16 + 2.], &[1., 2.]), Ok(1.));
    let extremes = [-f64::MAX, f64::MAX, f64::MAX];
    assert_eq!(float_pearson(&extremes, &extremes), Ok(1.));
    assert!(float_norm(&extremes).is_err());
    assert!(float_sample_stddev(&extremes).is_err());
    assert!(float_sample_variance(&[1e200, -1e200]).is_err());
    assert!(float_cosine(&[0., 0.], &[1., 2.]).is_err());
    assert!(float_pearson(&[3., 3.], &[1., 2.]).is_err());
    for bad in [&[][..], &[1.], &[0., f64::NAN], &[f64::INFINITY, 2.]] {
        assert!(float_sample_stddev(bad).is_err());
        assert!(float_sample_variance(bad).is_err());
        assert!(float_pearson(&[1., 2.], bad).is_err());
        assert!(float_cosine(bad, &[1., 2.]).is_err());
    }
}
