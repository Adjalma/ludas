// A chamada atual processa um lote. As demais threads compartilham o mesmo
// teto em todos os módulos, inclusive em chamadas simultâneas ou aninhadas.
static SENTINELA_AUXILIARY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct SentinelaSlots(usize);

impl SentinelaSlots {
    fn reserve(wanted: usize, limit: usize) -> Self {
        use std::sync::atomic::Ordering::Relaxed;
        if wanted == 0 || limit == 0 {
            return Self(0);
        }
        #[allow(deprecated)]
        let previous = SENTINELA_AUXILIARY.fetch_update(Relaxed, Relaxed, |n| {
            (n < limit).then(|| (n + wanted).min(limit))
        });
        Self(previous.map_or(0, |n| (limit - n).min(wanted)))
    }
}

impl Drop for SentinelaSlots {
    fn drop(&mut self) {
        if self.0 != 0 {
            SENTINELA_AUXILIARY.fetch_sub(self.0, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

// Cada trabalhador recebe uma fatia exclusiva. Se a criação de uma
// thread falhar, o lote permanece para a thread atual depois da junção.
fn sentinela_transform_chunks<V: Send + Default>(values: &mut [V], f: fn(V) -> V, limit: usize) {
    let apply = |chunk: &mut [V]| {
        for item in chunk {
            *item = f(std::mem::take(item));
        }
    };
    // Cronometre trabalho útil, sem executar a função duas vezes. Em listas
    // grandes, mantenha a política anterior sem consultar o relógio.
    let auto = values.len() <= 32_768 && sentinela_map_auto();
    // Com poucos itens por trabalhador, aguardar até o primeiro item acabar
    // pode acrescentar uma rodada inteira. Comece com um lote concorrente.
    let probe = auto && values.len() <= 16 * (limit + 1);
    let values = if auto && !probe {
        let count = (values.len() / 16).clamp(1, 16);
        let (sample, rest) = values.split_at_mut(count);
        let start = std::time::Instant::now();
        apply(sample);
        if !sentinela_worth_parallel(count, rest.len(), start.elapsed()) {
            apply(rest);
            return;
        }
        rest
    } else {
        values
    };
    let slots = SentinelaSlots::reserve((values.len() - 1).min(limit), limit);
    if slots.0 == 0 {
        apply(values);
        return;
    }
    let workers = slots.0 + 1;
    // Os lotes diferem em no máximo um elemento, inclusive com poucos itens.
    let width = values.len() / workers;
    let extra = values.len() % workers;
    let (local, mut rest) = values.split_at_mut(width + usize::from(extra > 0));
    let mut remote = Vec::with_capacity(workers - 1);
    for i in 1..workers {
        let (batch, tail) = rest.split_at_mut(width + usize::from(i < extra));
        remote.push(Some(batch));
        rest = tail;
    }
    std::thread::scope(|scope| {
        let mut batches = remote.iter_mut();
        if probe && workers > 2 {
            let first = batches.next().unwrap();
            let (done, signal) = std::sync::mpsc::channel();
            let started = std::thread::Builder::new().spawn_scoped(scope, move || {
                apply(first.take().unwrap());
                let _ = done.send(());
            });
            // A espera tem teto mesmo quando a função de usuário demora.
            // Os lotes pendentes continuam disponíveis para execução local.
            let wait = std::time::Duration::from_nanos(250_000 / workers as u64);
            if started.is_err() || signal.recv_timeout(wait).is_ok() {
                apply(local);
                return;
            }
        }
        for batch in batches {
            if std::thread::Builder::new()
                .spawn_scoped(scope, move || apply(batch.take().unwrap()))
                .is_err()
            {
                break;
            }
        }
        apply(local);
    });
    for batch in remote.into_iter().flatten() {
        apply(batch);
    }
}

fn sentinela_map_auto() -> bool {
    static AUTO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AUTO.get_or_init(|| match std::env::var_os("LUDAS_MAP_MODE") {
        None => true,
        Some(mode) if mode == "auto" => true,
        Some(mode) if mode == "parallel" => false,
        _ => panic!("LUDAS_MAP_MODE requer auto ou parallel"),
    })
}

fn sentinela_worth_parallel(count: usize, remaining: usize, elapsed: std::time::Duration) -> bool {
    // Limiar estimado para compensar a criação e junção de threads.
    remaining >= 2 && elapsed.as_nanos() * remaining as u128 >= 250_000 * count as u128
}

fn sentinela_parallel_map<T: Send + 'static, U: Send + 'static>(mut values: Vec<T>, f: fn(T) -> U) -> Vec<U> {
    let limit = sentinela_parallel_limit();
    if values.len() < 2 || limit == 0 {
        return values.into_iter().map(f).collect();
    }
    // Só reutilize o vetor quando os tipos forem idênticos. Any mantém
    // a verificação segura e o compilador elimina os outros casos por tipo.
    use std::any::Any;
    let mut output = Vec::<U>::new();
    macro_rules! in_place {
        ($ty:ty) => {
            if let (Some(input), Some(map), Some(dest)) = (
                (&mut values as &mut dyn Any).downcast_mut::<Vec<$ty>>(),
                (&f as &dyn Any).downcast_ref::<fn($ty) -> $ty>(),
                (&mut output as &mut dyn Any).downcast_mut::<Vec<$ty>>(),
            ) {
                sentinela_transform_chunks(input, *map, limit);
                std::mem::swap(input, dest);
                return output;
            }
        };
    }
    in_place!(i64);
    in_place!(f64);
    in_place!(bool);
    in_place!(String);
    let slots = SentinelaSlots::reserve((values.len() - 1).min(limit), limit);
    if slots.0 == 0 {
        return values.into_iter().map(f).collect();
    }
    let len = values.len();
    let workers = slots.0 + 1;
    // Divida a partir do fim. O primeiro lote fica no vetor original e
    // map().collect() pode reaproveitar sua capacidade para o resultado.
    let mut local = values;
    let mut remote = Vec::with_capacity(slots.0);
    for i in (1..workers).rev() {
        let start = i * (len / workers) + i.min(len % workers);
        remote.push((local.split_off(start), Vec::new()));
    }
    remote.reverse();
    let mut result: Vec<U> = std::thread::scope(|scope| {
        for (input, output) in &mut remote {
            // Em caso de recusa pelo sistema, o lote permanece disponível.
            if std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    *output = std::mem::take(input).into_iter().map(f).collect();
                })
                .is_err()
            {
                break;
            }
        }
        local.into_iter().map(f).collect()
    });
    drop(slots);
    result.reserve_exact(len - result.len());
    for (input, output) in remote {
        if input.is_empty() {
            result.extend(output);
        } else {
            result.extend(input.into_iter().map(f));
        }
    }
    result
}

fn sentinela_parallel_limit() -> usize {
    static LIMIT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        let requested = std::env::var_os("LUDAS_THREADS").map_or(32, |value| {
            value
                .to_str()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| (1..=32).contains(n))
                .expect("LUDAS_THREADS requer um inteiro de 1 a 32")
        });
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(requested)
            - 1
    })
}

// Uma fatia emprestada por trabalhador, sem materializar os valores transformados.
fn sentinela_parallel_map_sum(values: &[i64], f: fn(i64) -> i64) -> Result<i64, String> {
    sentinela_reduce(values.len(), |range| {
        values[range].iter().map(|&x| i128::from(f(x))).sum()
    })
}

fn sentinela_parallel_range_sum(start: i64, end: i64, f: fn(i64) -> i64) -> Result<i64, String> {
    if end <= start {
        return Ok(0);
    }
    let len = usize::try_from(end.abs_diff(start)).map_err(|_| "Intervalo muito grande")?;
    let sum = move |range: std::ops::Range<usize>| -> i128 {
        let first = start.wrapping_add_unsigned(range.start as u64);
        let last = start.wrapping_add_unsigned(range.end as u64);
        (first..last).map(|x| i128::from(f(x))).sum()
    };
    static REUSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *REUSE.get_or_init(|| match std::env::var_os("LUDAS_RANGE_POOL") {
        None => false,
        Some(v) if v == "0" => false,
        Some(v) if v == "1" => true,
        _ => panic!("LUDAS_RANGE_POOL requer 0 ou 1"),
    }) {
        sentinela_reuse_ranges(len, sum)
    } else {
        sentinela_reduce(len, sum)
    }
}

// Somente intervalos sem prazo podem transferir todo o trabalho por valor.
// Cada auxiliar fica emprestado até a resposta, mesmo durante um pânico.
type SentinelaRangeJob = Box<dyn FnOnce() -> i128 + Send>;
struct SentinelaRangeWorker {
    input: std::sync::mpsc::Sender<SentinelaRangeJob>,
    output: std::sync::mpsc::Receiver<std::thread::Result<i128>>,
}

impl SentinelaRangeWorker {
    fn start() -> Option<Self> {
        let (input, jobs) = std::sync::mpsc::channel::<SentinelaRangeJob>();
        let (results, output) = std::sync::mpsc::channel();
        std::thread::Builder::new().spawn(move || {
            for job in jobs {
                let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                if results.send(value).is_err() {
                    break;
                }
            }
        }).ok()?;
        Some(Self { input, output })
    }
}

static SENTINELA_IDLE: std::sync::Mutex<Vec<SentinelaRangeWorker>> = std::sync::Mutex::new(Vec::new());

fn sentinela_reuse_ranges(
    len: usize,
    sum: impl Fn(std::ops::Range<usize>) -> i128 + Copy + Send + 'static,
) -> Result<i64, String> {
    let limit = sentinela_parallel_limit();
    let slots = SentinelaSlots::reserve((len / 16384).saturating_sub(1).min(limit), limit);
    let width = len.div_ceil(slots.0 + 1);
    let mut busy = Vec::with_capacity(slots.0);
    let mut local_end = len;
    // Entregue o sufixo primeiro. Em caso de falha, o prefixo fica local.
    for i in (1..=slots.0).rev() {
        let idle = SENTINELA_IDLE.lock().unwrap().pop();
        let Some(worker) = idle.or_else(SentinelaRangeWorker::start) else { break };
        let part = i * width..local_end;
        if worker.input.send(Box::new(move || sum(part))).is_err() {
            break;
        }
        busy.push(worker);
        local_end = i * width;
    }
    let mut total = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sum(0..local_end)));
    for worker in busy {
        let answer = worker.output.recv();
        if answer.is_ok() {
            SENTINELA_IDLE.lock().unwrap().push(worker);
        }
        if let Ok(acc) = &mut total {
            match answer {
                Ok(Ok(value)) => *acc += value,
                Ok(Err(error)) => total = Err(error),
                Err(error) => total = Err(Box::new(error)),
            }
        }
    }
    let total = total.unwrap_or_else(|error| std::panic::resume_unwind(error));
    i64::try_from(total).map_err(|_| "Soma fora de i64".to_owned())
}

fn sentinela_reduce(
    len: usize,
    sum: impl Fn(std::ops::Range<usize>) -> i128 + Sync,
) -> Result<i64, String> {
    let sum = &sum;
    let limit = sentinela_parallel_limit();
    let wanted = (len / 16384).saturating_sub(1).min(limit);
    let slots = SentinelaSlots::reserve(wanted, limit);
    let total = if slots.0 == 0 {
        sum(0..len)
    } else {
        std::thread::scope(|scope| {
            let width = len.div_ceil(slots.0 + 1);
            let mut chunks = (0..len)
                .step_by(width)
                .map(|i| i..i.saturating_add(width).min(len));
            let local = chunks.next().unwrap();
            let mut jobs = Vec::with_capacity(slots.0);
            let mut total = 0i128;
            for chunk in chunks {
                let work = chunk.clone();
                match std::thread::Builder::new().spawn_scoped(scope, move || sum(work)) {
                    Ok(job) => jobs.push(job),
                    Err(_) => total += sum(chunk),
                }
            }
            total += sum(local);
            for job in jobs {
                total += job
                    .join()
                    .unwrap_or_else(|err| std::panic::resume_unwind(err));
            }
            total
        })
    };
    i64::try_from(total).map_err(|_| "Soma fora de i64".to_owned())
}

// Um único relógio monotônico cobre a reserva de vagas, o trabalho e a junção.
// Cada função em andamento termina normalmente antes de devolver o erro.
fn sentinela_reduce_timeout(
    len: usize,
    ms: i64,
    transform: impl Fn(usize) -> i64 + Sync,
) -> Result<i64, String> {
    let budget = std::time::Duration::from_millis(
        u64::try_from(ms).map_err(|_| "Prazo negativo na soma paralela")?,
    );
    if len == 0 {
        return Ok(0);
    }
    let start = std::time::Instant::now();
    let expired = || start.elapsed() >= budget;
    let timeout = || "Prazo excedido na soma paralela".to_owned();
    if expired() {
        return Err(timeout());
    }
    let result = sentinela_reduce(len, |range| {
        let mut subtotal = 0i128;
        for i in range {
            if expired() {
                break;
            }
            subtotal += i128::from(transform(i));
        }
        subtotal
    });
    if expired() {
        return Err(timeout());
    }
    result
}

fn sentinela_parallel_range_sum_timeout(
    start: i64,
    end: i64,
    f: fn(i64) -> i64,
    ms: i64,
) -> Result<i64, String> {
    let len = usize::try_from(end.max(start).abs_diff(start)).map_err(|_| "Intervalo muito grande")?;
    sentinela_reduce_timeout(len, ms, |i| f(start.wrapping_add_unsigned(i as u64)))
}

fn sentinela_parallel_map_sum_timeout(
    values: &[i64],
    f: fn(i64) -> i64,
    ms: i64,
) -> Result<i64, String> {
    sentinela_reduce_timeout(values.len(), ms, |i| f(values[i]))
}
