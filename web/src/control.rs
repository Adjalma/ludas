//! Estado por processo. Apenas identidades autenticadas e duas filas públicas
//! podem ocupar entradas, independentemente do número de tokens recebidos.
use super::{json, Principal, Value};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
    time::Instant,
};

#[derive(Hash, PartialEq, Eq, Clone)]
pub(crate) enum Key {
    Admission,
    Health,
    Invalid,
    User(Principal),
}

struct Bucket {
    updated: Instant,
    credit: f64,
}
// Limites superiores inclusivos. A última faixa não tem limite.
const BOUNDS_US: [u64; 8] = [
    1_000, 5_000, 10_000, 25_000, 50_000, 150_000, 500_000, 1_000_000,
];

#[derive(Default)]
struct Stats {
    codes: BTreeMap<i64, u64>,
    micros: u64,
    histogram: [u64; BOUNDS_US.len() + 1],
    dropped: u64,
}

pub(crate) struct Control {
    rate: u32,
    buckets: Mutex<HashMap<Key, Bucket>>,
    stats: Mutex<Stats>,
    started: Instant,
}

impl Control {
    pub(crate) fn new(rate: u32) -> Self {
        Self {
            rate,
            buckets: Mutex::default(),
            stats: Mutex::default(),
            started: Instant::now(),
        }
    }
    pub(crate) fn allow(&self, key: Key) -> bool {
        let mut buckets = self.buckets.lock().unwrap();
        let now = Instant::now();
        let cap = if matches!(key, Key::Admission) {
            self.rate.saturating_mul(32).clamp(64, 4096) as f64
        } else {
            self.rate as f64
        };
        let bucket = buckets.entry(key).or_insert(Bucket {
            credit: cap,
            updated: now,
        });
        bucket.credit =
            (bucket.credit + now.duration_since(bucket.updated).as_secs_f64() * cap).min(cap);
        bucket.updated = now;
        if bucket.credit < 1.0 {
            return false;
        }
        bucket.credit -= 1.0;
        true
    }
    pub(crate) fn record(&self, status: i64, elapsed: u64, dropped: bool) {
        let mut stats = self.stats.lock().unwrap();
        *stats.codes.entry(status).or_default() += 1;
        let bucket = BOUNDS_US.partition_point(|&max| max < elapsed);
        stats.histogram[bucket] += 1;
        stats.micros = stats.micros.saturating_add(elapsed);
        stats.dropped += u64::from(dropped);
    }
    pub(crate) fn snapshot(&self, slots: usize) -> Value {
        let stats = self.stats.lock().unwrap();
        json!({"ativo_s":self.started.elapsed().as_secs(),"limite_rps":self.rate,
            "vagas_livres":slots,"respostas":stats.codes,"duracao_total_us":stats.micros,
            "latencia_us":{"limites":BOUNDS_US, "contagens":stats.histogram},
            "erros_escrita_log":super::LOG_ERRORS.load(std::sync::atomic::Ordering::Relaxed),"logs_descartados":stats.dropped})
    }
}

#[test]
fn latency_bucket_boundaries() {
    let stats = Control::new(50);
    for us in [0, 1000, 1001, 50_000, 150_000, 1_000_001] {
        stats.record(200, us, false);
    }
    stats.record(503, 1_000_000, true);
    let snapshot = stats.snapshot(10);
    assert_eq!(
        snapshot["latencia_us"]["contagens"],
        json!([2, 1, 0, 0, 1, 1, 0, 1, 1])
    );
    assert_eq!(snapshot["respostas"]["503"], 1);
    assert_eq!(snapshot["logs_descartados"], 1);
}

#[test]
fn admission_is_bounded_before_authentication() {
    let control = Control::new(1);
    assert!((0..256).any(|_| !control.allow(Key::Admission)));
    assert!(control.allow(Key::Health));
}
