//! Contabilização compartilhada entre tabelas e tarefas no mesmo processo.
use super::{Frame, RecordBatch, Result};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, OnceLock,
};

static LIMIT: OnceLock<Result<usize>> = OnceLock::new();
static USED: AtomicUsize = AtomicUsize::new(0);

fn limit() -> Result<usize> {
    LIMIT
        .get_or_init(|| {
            let mut max = usize::MAX;
            for key in ["LUDAS_FRAMES_MIB", "SENTINELA_FRAMES_MIB"] {
                if let Some(raw) = std::env::var_os(key) {
                    let bytes = raw
                        .to_str()
                        .and_then(|v| v.parse::<usize>().ok())
                        .filter(|n| *n > 0)
                        .and_then(|n| n.checked_mul(1024 * 1024))
                        .ok_or_else(|| format!("{key} exige um inteiro positivo em MiB"))?;
                    max = max.min(bytes);
                }
            }
            Ok(max)
        })
        .clone()
}

pub(super) fn limited() -> Result<bool> {
    Ok(limit()? != usize::MAX)
}

#[derive(Debug, Default)]
pub(super) struct Reservation(usize);

impl Reservation {
    pub(super) fn finish(mut self, batch: RecordBatch) -> Result<Frame> {
        let actual = batch.get_array_memory_size();
        self.ensure(actual)?;
        self.shrink_to(actual);
        Ok(Frame(batch, Arc::new(self)))
    }

    pub(super) fn ensure(&mut self, bytes: usize) -> Result<()> {
        if bytes > self.0 {
            self.add(bytes - self.0)?;
        }
        Ok(())
    }

    pub(super) fn shrink_to(&mut self, bytes: usize) {
        if bytes < self.0 {
            USED.fetch_sub(self.0 - bytes, Ordering::Relaxed);
            self.0 = bytes;
        }
    }

    pub(super) fn add(&mut self, bytes: usize) -> Result<()> {
        let max = limit()?;
        USED.try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
            used.checked_add(bytes).filter(|n| *n <= max)
        })
        .map_err(|_| "Orçamento compartilhado de tabelas excedido")?;
        self.0 += bytes;
        Ok(())
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        USED.fetch_sub(self.0, Ordering::Relaxed);
    }
}

impl Frame {
    pub(super) fn owned(batch: RecordBatch) -> Result<Self> {
        let mut reserved = Reservation::default();
        reserved.add(batch.get_array_memory_size())?;
        Ok(Self(batch, Arc::new(reserved)))
    }
}

/// Reservas Arrow e auxiliares compartilhadas neste processo, em bytes.
pub fn df_reserved_bytes() -> i64 {
    i64::try_from(USED.load(Ordering::Relaxed)).unwrap_or(i64::MAX)
}
