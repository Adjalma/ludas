//! Redução incremental de colunas inteiras. Cada tarefa tem seu próprio leitor.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct StatsTask {
    handle: Option<JoinHandle<Result<Frame>>>,
    _slot: Arc<Permit>,
    completed: Receiver<()>,
    cancel: Arc<AtomicBool>,
}
impl Drop for StatsTask {
    fn drop(&mut self) {
        df_cancel(self);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub fn df_stats_async(path: &str, name: &str) -> Result<StatsTask> {
    let (path, name) = (path.to_owned(), name.to_owned());
    spawn_task(move |flag| scan(&path, &name, flag, None))
}

pub struct StatsGroup(Arc<AtomicBool>);

pub fn df_task_group() -> StatsGroup {
    StatsGroup(Arc::new(AtomicBool::new(false)))
}

pub fn df_cancel_group(group: &StatsGroup) {
    group.0.store(true, Ordering::Release);
}

pub fn df_stats_in(group: &StatsGroup, path: &str, name: &str) -> Result<StatsTask> {
    if group.0.load(Ordering::Acquire) {
        return Err("Grupo cancelado".into());
    }
    let parent = group.0.clone();
    let (path, name) = (path.to_owned(), name.to_owned());
    spawn_task(move |flag| scan(&path, &name, flag, Some(&parent)))
}

fn spawn_task(
    work: impl FnOnce(&AtomicBool) -> Result<Frame> + Send + 'static,
) -> Result<StatsTask> {
    ACTIVE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 4).then_some(n + 1)
        })
        .map_err(|_| "Limite de quatro tarefas de estatística")?;
    // Depois de um prazo vencido, a thread ainda ocupa sua vaga até sair.
    let permit = Arc::new(Permit);
    let worker_slot = permit.clone();
    let (done, completed) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let handle = Builder::new()
        .spawn(move || {
            let _slot = worker_slot;
            let result = work(&flag);
            // O fechamento é observável por várias consultas, inclusive após erro.
            drop(done);
            result
        })
        .map_err(error)?;
    Ok(StatsTask {
        handle: Some(handle),
        _slot: permit,
        completed,
        cancel,
    })
}

pub fn df_cancel(task: &StatsTask) {
    task.cancel.store(true, Ordering::Release);
}

pub fn df_ready(task: &StatsTask) -> bool {
    task.handle.as_ref().is_none_or(JoinHandle::is_finished)
}

/// Espera limitada sem consumir nem cancelar a tarefa.
pub fn df_poll(task: &StatsTask, millis: i64) -> Result<bool> {
    let ms = u64::try_from(millis).map_err(|_| "Prazo de espera negativo")?;
    Ok(
        match task.completed.recv_timeout(Duration::from_millis(ms)) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => true,
            Err(RecvTimeoutError::Timeout) => false,
        },
    )
}

pub fn df_wait_timeout(mut task: StatsTask, millis: i64) -> Result<Frame> {
    let error = match df_poll(&task, millis) {
        Ok(true) => return df_wait(task),
        Ok(false) => "Tempo de espera excedido".to_owned(),
        Err(e) => e,
    };
    df_cancel(&task);
    // O Drop normal aguarda a thread. Aqui a operação de E/S pode estar bloqueada.
    drop(task.handle.take());
    Err(error)
}

pub fn df_wait(mut task: StatsTask) -> Result<Frame> {
    task.handle
        .take()
        .ok_or("Tarefa consumida")?
        .join()
        .map_err(|_| "Falha na tarefa")?
}

pub fn df_stats(path: &str, name: &str) -> Result<Frame> {
    scan(path, name, &AtomicBool::new(false), None)
}

fn int_reader(
    path: &str,
    name: &str,
    floor: Option<i64>,
    check: &impl Fn() -> Result<()>,
) -> Result<parquet::arrow::arrow_reader::ParquetRecordBatchReader> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(parquet_file(path)?).map_err(error)?;
    let index = builder.schema().index_of(name).map_err(error)?;
    if builder.schema().field(index).data_type() != &DataType::Int64 {
        return Err("Estatística exige coluna int".into());
    }
    // O índice Arrow conta colunas de topo. Uma coluna aninhada anterior
    // pode ter várias folhas físicas, cada uma com estatísticas próprias.
    let schema = builder.parquet_schema();
    let mut selected = None;
    if let Some(min) = floor.filter(|_| {
        std::env::var_os("LUDAS_TRUST_PARQUET_STATS").as_deref() == Some(std::ffi::OsStr::new("1"))
    }) {
        let leaf = (0..schema.num_columns())
            .find(|&i| schema.get_column_root_idx(i) == index)
            .ok_or("Coluna física ausente")?;
        let mut groups = Vec::new();
        for (i, group) in builder.metadata().row_groups().iter().enumerate() {
            check()?;
            let stats = group
                .columns()
                .get(leaf)
                .ok_or("Metadados incompletos")?
                .statistics();
            if let Some(parquet::file::statistics::Statistics::Int64(stats)) = stats {
                if stats.max_is_exact() && stats.max_opt().is_some_and(|&max| max < min) {
                    continue;
                }
            }
            groups.push(i);
        }
        selected = Some(groups);
    }
    let builder = match selected {
        Some(groups) => builder.with_row_groups(groups),
        None => builder,
    };
    let mask = parquet::arrow::ProjectionMask::roots(builder.parquet_schema(), [index]);
    builder
        .with_projection(mask)
        .with_batch_size(8192)
        .build()
        .map_err(error)
}

/// Filtra e agrega Int64 no mesmo percurso, sem materializar o arquivo.
pub fn df_sum_ge(path: &str, name: &str, floor: i64) -> Result<Frame> {
    sum_ge(path, name, floor, || Ok(()))
}

pub fn df_sum_ge_timeout(path: &str, name: &str, floor: i64, ms: i64) -> Result<Frame> {
    sum_ge(path, name, floor, deadline(ms)?)
}

pub(super) fn sum_ge(
    path: &str,
    name: &str,
    floor: i64,
    check: impl Fn() -> Result<()>,
) -> Result<Frame> {
    check()?;
    let mut count = 0i64;
    let mut sum = 0i128;
    let mut reader = int_reader(path, name, Some(floor), &check)?;
    loop {
        check()?;
        let Some(batch) = reader.next() else { break };
        check()?;
        let batch = batch.map_err(error)?;
        let mut reserved = Reservation::default();
        reserved.add(batch.get_array_memory_size())?;
        let values = batch
            .column(0)
            .as_any()
            .downcast_ref::<Int64Array>()
            .ok_or("Esperado Int64")?;
        let mut matched = 0i64;
        let mut subtotal = 0i128;
        if values.null_count() == 0 {
            // Uma amostra com acerto evita o custo da pré-verificação no caso
            // denso. Só descartamos um lote após conferir todos os valores.
            let data = values.values();
            if data.iter().take(16).all(|&n| n < floor)
                && !data.iter().fold(false, |hit, &n| hit | (n >= floor))
            {
                continue;
            }
            for &n in data {
                matched += i64::from(n >= floor);
                subtotal += if n >= floor { n as i128 } else { 0 };
            }
        } else if let Some(validity) = values.nulls() {
            let bits = validity.inner().bit_chunks();
            let blocks = values.values().chunks(64).zip(bits.iter_padded());
            // Escolha uma vez por lote. Com até 25% de valores presentes,
            // visite só os bits válidos, inclusive no último bloco parcial.
            if values.len() - values.null_count() <= values.len() / 4 {
                for (block, mut valid) in blocks {
                    while valid != 0 {
                        let n = block[valid.trailing_zeros() as usize];
                        valid &= valid - 1;
                        if n >= floor {
                            matched += 1;
                            subtotal += n as i128;
                        }
                    }
                }
            } else {
                for (block, mut valid) in blocks {
                    for &n in block {
                        let keep = (valid & 1 != 0) & (n >= floor);
                        matched += i64::from(keep);
                        subtotal += if keep { n as i128 } else { 0 };
                        valid >>= 1;
                    }
                }
            }
        }
        count = count.checked_add(matched).ok_or("Contagem fora de i64")?;
        sum += subtotal;
    }
    check()?;
    let total = i64::try_from(sum).map_err(|_| "Soma fora de i64")?;
    let output = RecordBatch::try_from_iter([
        ("count", Arc::new(Int64Array::from(vec![count])) as ArrayRef),
        (
            "sum",
            Arc::new(Int64Array::from(vec![(count > 0).then_some(total)])) as ArrayRef,
        ),
    ])
    .map_err(error)
    .and_then(Frame::owned)?;
    check()?;
    Ok(output)
}

fn scan(path: &str, name: &str, cancel: &AtomicBool, parent: Option<&AtomicBool>) -> Result<Frame> {
    scan_columns(path, &[name], false, cancel, parent)
}

fn validate_names(names: &[&str]) -> Result<()> {
    if !(1..=64).contains(&names.len()) {
        return Err("Escolha de 1 a 64 colunas".into());
    }
    let mut seen = HashSet::new();
    for &name in names {
        if name.is_empty() || !seen.insert(name) {
            return Err("Coluna sem nome ou repetida".into());
        }
    }
    Ok(())
}

pub fn df_stats_many(path: &str, names: &[&str]) -> Result<Frame> {
    validate_names(names)?;
    scan_columns(path, names, true, &AtomicBool::new(false), None)
}

pub fn df_stats_many_in(group: &StatsGroup, path: &str, names: &[&str]) -> Result<StatsTask> {
    if group.0.load(Ordering::Acquire) {
        return Err("Grupo cancelado".into());
    }
    validate_names(names)?;
    let parent = group.0.clone();
    let path = path.to_owned();
    let names: Vec<_> = names.iter().map(|s| s.to_string()).collect();
    spawn_task(move |cancel| {
        let columns: Vec<_> = names.iter().map(String::as_str).collect();
        scan_columns(&path, &columns, true, cancel, Some(&parent))
    })
}

#[derive(Default)]
struct Summary {
    count: i64,
    sum: i128,
    min: Option<i64>,
    max: Option<i64>,
    origin: i64,
    mean: f64,
    m2: f64,
}

impl Summary {
    fn update(&mut self, values: &Int64Array) {
        if values.null_count() == 0 {
            self.accumulate(values.values().iter().copied());
        } else {
            self.accumulate(values.iter().flatten());
        }
    }

    fn accumulate(&mut self, values: impl Iterator<Item = i64>) {
        for x in values {
            if self.count == 0 {
                self.origin = x;
            }
            self.count += 1;
            self.sum += x as i128;
            self.min = Some(self.min.map_or(x, |n| n.min(x)));
            self.max = Some(self.max.map_or(x, |n| n.max(x)));
            // Welford centrado preserva diferenças pequenas entre inteiros grandes.
            let y = match x.checked_sub(self.origin) {
                Some(diff) => diff as f64,
                None => (x as i128 - self.origin as i128) as f64,
            };
            let delta = y - self.mean;
            self.mean += delta / self.count as f64;
            self.m2 += delta * (y - self.mean);
        }
    }
}

fn scan_columns(
    path: &str,
    names: &[&str],
    named: bool,
    cancel: &AtomicBool,
    parent: Option<&AtomicBool>,
) -> Result<Frame> {
    let check = || {
        if cancel.load(Ordering::Acquire) || parent.is_some_and(|p| p.load(Ordering::Acquire)) {
            Err("Tarefa cancelada")
        } else {
            Ok(())
        }
    };
    check()?;
    let builder = ParquetRecordBatchReaderBuilder::try_new(parquet_file(path)?).map_err(error)?;
    let mut indices = Vec::with_capacity(names.len());
    for &name in names {
        let i = builder.schema().index_of(name).map_err(error)?;
        if builder.schema().field(i).data_type() != &DataType::Int64 {
            return Err("Estatística exige coluna int".into());
        }
        indices.push(i);
    }
    // A projeção lê em ordem física. Mantenha a posição pedida na saída.
    let mut physical: Vec<_> = (0..indices.len()).collect();
    physical.sort_unstable_by_key(|&i| indices[i]);
    let mask = parquet::arrow::ProjectionMask::roots(builder.parquet_schema(), indices);
    let mut reader = builder
        .with_projection(mask)
        .with_batch_size(8192 / names.len())
        .build()
        .map_err(error)?;
    let mut summaries: Vec<_> = names.iter().map(|_| Summary::default()).collect();
    let mut rows = 0i64;
    loop {
        check()?;
        let Some(batch) = reader.next() else { break };
        check()?;
        let batch = batch.map_err(error)?;
        let mut reserved = Reservation::default();
        reserved.add(batch.get_array_memory_size())?;
        rows = rows
            .checked_add(batch.num_rows() as i64)
            .ok_or("Contagem fora de i64")?;
        for (index, &output) in physical.iter().enumerate() {
            let values = batch
                .column(index)
                .as_any()
                .downcast_ref::<Int64Array>()
                .ok_or("Esperado Int64")?;
            summaries[output].update(values);
        }
    }
    check()?;
    let mut fields = Vec::<(&str, ArrayRef)>::new();
    if named {
        fields.push((
            "column",
            Arc::new(StringArray::from_iter_values(names.iter().copied())),
        ));
    }
    let totals = summaries
        .iter()
        .map(|s| {
            let n = i64::try_from(s.sum).map_err(|_| "Soma fora de i64")?;
            Ok((s.count > 0).then_some(n))
        })
        .collect::<Result<Vec<_>>>()?;
    let int = |f: fn(&Summary) -> Option<i64>| {
        Arc::new(Int64Array::from_iter(summaries.iter().map(f))) as ArrayRef
    };
    fields.push(("count", int(|s| Some(s.count))));
    fields.push((
        "nulls",
        Arc::new(Int64Array::from_iter_values(
            summaries.iter().map(|s| rows - s.count),
        )),
    ));
    fields.push(("sum", Arc::new(Int64Array::from(totals))));
    fields.push(("min", int(|s| s.min)));
    fields.push(("max", int(|s| s.max)));
    let real = |f: fn(&Summary) -> f64| {
        Arc::new(Float64Array::from_iter(
            summaries.iter().map(|s| (s.count > 0).then(|| f(s))),
        )) as ArrayRef
    };
    fields.push(("mean", real(|s| s.sum as f64 / s.count as f64)));
    fields.push((
        "stddev_pop",
        real(|s| (s.m2.max(0.0) / s.count as f64).sqrt()),
    ));
    RecordBatch::try_from_iter(fields)
        .map_err(error)
        .and_then(Frame::owned)
}

#[cfg(test)]
#[test]
fn cancellation_before_open() {
    assert_eq!(
        scan("missing", "n", &AtomicBool::new(true), None).unwrap_err(),
        "Tarefa cancelada"
    );
}

// Os testes de saturação precisam de todas as vagas do processo.
#[cfg(test)]
pub(crate) static TASK_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[test]
fn timeout_holds_slot_until_worker_exits() {
    let _guard = TASK_TEST.lock().unwrap();
    let (release, blocked) = mpsc::channel();
    let (notify, cancelled) = mpsc::channel();
    let task = spawn_task(move |flag| {
        blocked.recv_timeout(Duration::from_secs(5)).unwrap();
        notify.send(flag.load(Ordering::Acquire)).unwrap();
        Err("encerrada".into())
    })
    .unwrap();
    let slot = Arc::downgrade(&task._slot);
    assert!(!df_ready(&task));
    let others: Vec<_> = (0..3).map(|_| df_stats_async("", "n").unwrap()).collect();
    assert_eq!(
        df_wait_timeout(task, 1).unwrap_err(),
        "Tempo de espera excedido"
    );
    assert!(df_stats_async("", "n").is_err());
    release.send(()).unwrap();
    assert!(cancelled.recv_timeout(Duration::from_secs(5)).unwrap());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while slot.strong_count() != 0 || ACTIVE.load(Ordering::Relaxed) != 3 {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let next = spawn_task(|_| Err("erro original".into())).unwrap();
    while !df_ready(&next) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(df_wait_timeout(next, 0).unwrap_err(), "erro original");
    drop(others);
}

#[cfg(test)]
#[test]
fn timeout_rejects_negative_and_reports_worker_failure() {
    let _guard = TASK_TEST.lock().unwrap();
    let invalid = spawn_task(|_| Err("erro".into())).unwrap();
    assert_eq!(
        df_wait_timeout(invalid, -1).unwrap_err(),
        "Prazo de espera negativo"
    );
    // O prazo negativo devolve imediatamente e solta o JoinHandle.
    // A thread ainda pode reter a vaga necessária ao próximo teste.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while ACTIVE.load(Ordering::Relaxed) != 0 {
        assert!(std::time::Instant::now() < deadline, "Vaga não liberada");
        std::thread::yield_now();
    }
    let failed = spawn_task(|_| panic!("falha simulada")).unwrap();
    assert_eq!(
        df_wait_timeout(failed, 5000).unwrap_err(),
        "Falha na tarefa"
    );
}

#[cfg(test)]
#[test]
fn group_cancel_is_sticky_and_isolated() {
    let _guard = TASK_TEST.lock().unwrap();
    let group = df_task_group();
    let other = df_task_group();
    let blocked_job = |group: &StatsGroup| {
        let parent = group.0.clone();
        let (release, gate) = mpsc::channel();
        let task = spawn_task(move |flag| {
            gate.recv_timeout(Duration::from_secs(5)).map_err(error)?;
            scan("missing", "n", flag, Some(&parent))
        })
        .unwrap();
        (release, task)
    };
    let jobs = (0..4).map(|_| blocked_job(&group)).collect::<Vec<_>>();
    assert!(df_stats_in(&other, "missing", "n").is_err());
    df_cancel_group(&group);
    df_cancel_group(&group);
    for (release, job) in jobs {
        release.send(()).unwrap();
        assert_eq!(df_wait(job).unwrap_err(), "Tarefa cancelada");
    }
    let (release, one) = blocked_job(&other);
    df_cancel(&one);
    release.send(()).unwrap();
    assert_eq!(df_wait(one).unwrap_err(), "Tarefa cancelada");
    assert_eq!(ACTIVE.load(Ordering::Relaxed), 0);
    assert_eq!(
        df_stats_in(&group, "missing", "n").err().unwrap(),
        "Grupo cancelado"
    );
    let next = df_stats_in(&other, "missing", "n").unwrap();
    assert_ne!(df_wait(next).unwrap_err(), "Tarefa cancelada");
}

#[cfg(test)]
#[test]
fn polling_preserves_task_and_original_error() {
    let _guard = TASK_TEST.lock().unwrap();
    let (send, recv) = mpsc::channel();
    let task = spawn_task(move |cancel| {
        recv.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!cancel.load(Ordering::Acquire));
        Err("erro preservado".into())
    })
    .unwrap();
    assert!(df_poll(&task, -1).is_err());
    assert_eq!(df_poll(&task, 0), Ok(false));
    send.send(()).unwrap();
    assert_eq!(df_poll(&task, 5000), Ok(true));
    assert_eq!(df_poll(&task, 0), Ok(true));
    assert_eq!(df_wait_timeout(task, 0).unwrap_err(), "erro preservado");
}
