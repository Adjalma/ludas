fn sentinela_sci_arg_float(i: i64, fallback: f64) -> f64 {
    assert!(i >= 0, "Índice de argumento negativo");
    std::env::args()
        .skip(1)
        .nth(i as usize)
        .map_or(fallback, |s| {
            s.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .unwrap_or_else(|| panic!("Argumento {i} inválido"))
        })
}

fn sentinela_sci_dot(a: &[f64], b: &[f64]) -> f64 {
    assert!(a.len() == b.len(), "Vetores de tamanhos diferentes");
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn sentinela_sci_width(a: &[impl AsRef<[f64]>]) -> usize {
    let cols = a.first().map_or(0, |row| row.as_ref().len());
    assert!(
        cols > 0 && a.iter().all(|row| row.as_ref().len() == cols),
        "Matriz vazia ou irregular"
    );
    cols
}
fn sentinela_sci_transpose(a: &[impl AsRef<[f64]>]) -> Vec<Vec<f64>> {
    let mut result = vec![vec![0.; a.len()]; sentinela_sci_width(a)];
    for (i, row) in a.iter().enumerate() {
        for (col, &x) in result.iter_mut().zip(row.as_ref()) {
            col[i] = x;
        }
    }
    result
}
fn sentinela_sci_matmul<A: AsRef<[f64]> + Sync, B: AsRef<[f64]> + Sync>(
    a: &[A],
    b: &[B],
) -> Vec<Vec<f64>> {
    let inner = sentinela_sci_width(a);
    let cols = sentinela_sci_width(b);
    assert!(inner == b.len(), "Dimensões incompatíveis em matmul");
    let work = a.len().saturating_mul(inner).saturating_mul(cols);
    let mode = std::env::var("SENTINELA_MATMUL").unwrap_or_else(|_| "auto".into());
    if sentinela_sci_use_cuda(&mode, work) {
        #[cfg(sentinela_cuda)]
        if sentinela_cuda::available() {
            let flatten = |rows: Vec<&[f64]>| rows.concat();
            let x = flatten(a.iter().map(AsRef::as_ref).collect());
            let y = flatten(b.iter().map(AsRef::as_ref).collect());
            if let Some(output) = sentinela_cuda::matmul(&x, &y, a.len(), inner, cols) {
                return output.chunks_exact(cols).map(<[f64]>::to_vec).collect();
            }
        }
        assert!(
            mode != "cuda",
            "Falha em matmul CUDA. Verifique GPU, driver, CUDA Runtime e cuBLAS."
        );
    }
    sentinela_sci_cpu(a, b, cols, work).unwrap_or_else(|e| panic!("{e}"))
}

fn sentinela_sci_matmul_checked<A: AsRef<[f64]> + Sync, B: AsRef<[f64]> + Sync>(
    a: &[A],
    b: &[B],
    max_cells: i64,
) -> Result<Vec<Vec<f64>>, String> {
    let inner = a.first().map_or(0, |row| row.as_ref().len());
    let cols = b.first().map_or(0, |row| row.as_ref().len());
    if inner == 0 || cols == 0 || inner != b.len() {
        return Err("Matrizes vazias ou dimensões incompatíveis".into());
    }
    let max = usize::try_from(max_cells).map_err(|_| "Limite de células inválido")?;
    if a.len() > max / cols {
        return Err("Resultado excede o limite de células".into());
    }
    let valid = |row: &[f64], width| row.len() == width && row.iter().all(|x| x.is_finite());
    if !a.iter().all(|r| valid(r.as_ref(), inner)) || !b.iter().all(|r| valid(r.as_ref(), cols)) {
        return Err("Matriz irregular ou valor não finito".into());
    }
    let work = a.len().saturating_mul(inner).saturating_mul(cols);
    let out = sentinela_sci_cpu(a, b, cols, work)?;
    if out.iter().flatten().any(|x| !x.is_finite()) {
        return Err("Produto matricial fora do intervalo finito".into());
    }
    Ok(out)
}

fn sentinela_sci_cpu<A: AsRef<[f64]> + Sync, B: AsRef<[f64]> + Sync>(
    a: &[A],
    b: &[B],
    cols: usize,
    work: usize,
) -> Result<Vec<Vec<f64>>, String> {
    // Blocos de quatro linhas reutilizam cada leitura de B. Para cada
    // célula mantemos a ordem original das somas, inclusive na cauda.
    let product = |rows: &[A], out: &mut [Vec<f64>]| {
        for (rows, dest) in rows.chunks(4).zip(out.chunks_mut(4)) {
            if let [d0, d1, d2, d3] = dest {
                let (r0, r1, r2, r3) = (
                    rows[0].as_ref(),
                    rows[1].as_ref(),
                    rows[2].as_ref(),
                    rows[3].as_ref(),
                );
                // Com AVX-512 há espaço para quatro linhas de 32 valores.
                #[cfg(target_feature = "avx512f")]
                let (start, full) = {
                    // Acumule o bloco em registradores antes de gravar a saída.
                    const WIDTH: usize = 32;
                    let full = cols / WIDTH * WIDTH;
                    for j in (0..full).step_by(WIDTH) {
                        let (mut a0, mut a1, mut a2, mut a3) =
                            ([0.; WIDTH], [0.; WIDTH], [0.; WIDTH], [0.; WIDTH]);
                        for (k, rhs) in b.iter().enumerate() {
                            let x = &rhs.as_ref()[j..j + WIDTH];
                            for t in 0..WIDTH {
                                a0[t] += r0[k] * x[t];
                                a1[t] += r1[k] * x[t];
                                a2[t] += r2[k] * x[t];
                                a3[t] += r3[k] * x[t];
                            }
                        }
                        d0[j..j + WIDTH].copy_from_slice(&a0);
                        d1[j..j + WIDTH].copy_from_slice(&a1);
                        d2[j..j + WIDTH].copy_from_slice(&a2);
                        d3[j..j + WIDTH].copy_from_slice(&a3);
                    }
                    if full == cols {
                        continue;
                    }
                    (0, full)
                };
                #[cfg(not(target_feature = "avx512f"))]
                let (start, full) = {
                    // Conserve a ordem das somas e grave cada célula uma vez por par.
                    let mut pairs = b.chunks_exact(2);
                    for (pair, rhs) in pairs.by_ref().enumerate() {
                        let k = 2 * pair;
                        let x = &rhs[0].as_ref()[..cols];
                        let y = &rhs[1].as_ref()[..cols];
                        let (a0, a1, a2, a3) = (
                            &mut d0[..cols], &mut d1[..cols], &mut d2[..cols], &mut d3[..cols],
                        );
                        for j in 0..cols {
                            a0[j] = (a0[j] + r0[k] * x[j]) + r0[k + 1] * y[j];
                            a1[j] = (a1[j] + r1[k] * x[j]) + r1[k + 1] * y[j];
                            a2[j] = (a2[j] + r2[k] * x[j]) + r2[k + 1] * y[j];
                            a3[j] = (a3[j] + r3[k] * x[j]) + r3[k + 1] * y[j];
                        }
                    }
                    if pairs.remainder().is_empty() {
                        continue;
                    }
                    (b.len() - 1, 0)
                };
                // Sobram colunas no caminho AVX-512 ou uma linha de B no portátil.
                for (k, rhs) in b.iter().enumerate().skip(start) {
                    let (x0, x1, x2, x3) = (r0[k], r1[k], r2[k], r3[k]);
                    let rhs = rhs.as_ref();
                    let (a0, a1, a2, a3) = (
                        &mut d0[..cols],
                        &mut d1[..cols],
                        &mut d2[..cols],
                        &mut d3[..cols],
                    );
                    for (j, &x) in rhs[full..cols].iter().enumerate() {
                        a0[full + j] += x0 * x;
                        a1[full + j] += x1 * x;
                        a2[full + j] += x2 * x;
                        a3[full + j] += x3 * x;
                    }
                }
            } else {
                for (row, line) in rows.iter().zip(dest) {
                    for (&factor, rhs) in row.as_ref().iter().zip(b) {
                        for (cell, x) in line.iter_mut().zip(rhs.as_ref()) {
                            *cell += factor * x;
                        }
                    }
                }
            }
        }
    };
    let allocation_error = |_| "Memória insuficiente para o produto matricial".to_owned();
    let mut out = Vec::new();
    out.try_reserve_exact(a.len()).map_err(allocation_error)?;
    for _ in a {
        let mut row = Vec::new();
        row.try_reserve_exact(cols).map_err(allocation_error)?;
        row.resize(cols, 0.0);
        out.push(row);
    }
    let wanted = (work / 1_000_000).min(a.len()).min(16).saturating_sub(1);
    let slots = crate::SentinelaSlots::reserve(wanted, crate::sentinela_parallel_limit());
    if slots.0 == 0 {
        product(a, &mut out);
    } else {
        let chunk = a.len().div_ceil(slots.0 + 1);
        let mut batches: Vec<_> = a
            .chunks(chunk)
            .zip(out.chunks_mut(chunk))
            .map(Some)
            .collect();
        std::thread::scope(|scope| {
            let (local, remote) = batches.split_at_mut(1);
            for batch in remote {
                if std::thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        let (rows, dest) = batch.take().unwrap();
                        product(rows, dest);
                    })
                    .is_err()
                {
                    break;
                }
            }
            let (rows, dest) = local[0].take().unwrap();
            product(rows, dest);
        });
        // Se o sistema recusou alguma thread, termine os lotes pendentes aqui.
        for (rows, dest) in batches.into_iter().flatten() {
            product(rows, dest);
        }
    }
    Ok(out)
}

fn sentinela_sci_use_cuda(mode: &str, work: usize) -> bool {
    match mode {
        "cpu" => false,
        "cuda" => true,
        "auto" => work >= 256 * 256 * 256,
        _ => panic!("SENTINELA_MATMUL deve ser auto, cpu ou cuda"),
    }
}

fn sentinela_sci_cuda_available() -> bool {
    #[cfg(sentinela_cuda)]
    {
        sentinela_cuda::available()
    }
    #[cfg(not(sentinela_cuda))]
    {
        false
    }
}
