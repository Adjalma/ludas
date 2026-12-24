//! Publicação sem sobrescrita. O nome final só aparece após concluir a escrita.
use super::*;

pub(super) fn save(path: &str, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let dest = Path::new(path);
    let dir = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{linkat, AtFlags, OFlags, CWD};
        use rustix::io::Errno;
        use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};

        match File::options()
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(OFlags::TMPFILE.bits() as i32)
            .open(dir)
        {
            Ok(mut file) => {
                write(&mut file)?;
                file.sync_all().map_err(error)?;
                // /proc permite publicar o descritor sem exigir CAP_DAC_READ_SEARCH.
                let src = format!("/proc/self/fd/{}", file.as_raw_fd());
                return linkat(CWD, src, CWD, dest, AtFlags::SYMLINK_FOLLOW).map_err(error);
            }
            Err(e)
                if matches!(
                    Errno::from_io_error(&e),
                    Some(Errno::OPNOTSUPP | Errno::ISDIR | Errno::NOENT)
                ) => {}
            Err(e) => return Err(error(e)),
        }
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(error)?;
    write(tmp.as_file_mut())?;
    tmp.as_file().sync_all().map_err(error)?;
    tmp.persist_noclobber(dest).map_err(error)?;
    Ok(())
}

// Uma linha CSV pode exigir simultaneamente o campo formatado e o registro.
// Para Parquet, os offsets delimitam o texto efetivo de cada fatia Arrow.
fn scratch(batch: &RecordBatch, csv: bool) -> usize {
    let mut bytes = 8192usize;
    for (field, column) in batch.schema().fields().iter().zip(batch.columns()) {
        let payload = if let Some(text) = column.as_any().downcast_ref::<StringArray>() {
            let offsets = text.value_offsets();
            if csv {
                offsets
                    .windows(2)
                    .map(|w| (w[1] - w[0]) as usize)
                    .max()
                    .unwrap_or(0)
            } else {
                (offsets[text.len()] - offsets[0]) as usize
            }
        } else if csv {
            32
        } else {
            0
        };
        bytes = bytes
            .saturating_add(field.name().len())
            .saturating_add(256)
            .saturating_add(payload.saturating_mul(2));
        if !csv {
            bytes = bytes.saturating_add(column.len().saturating_mul(16));
        }
    }
    bytes
}

pub fn df_write_csv(df: &Frame, path: &str) -> Result<()> {
    let mut buffer = Reservation::default();
    if budget::limited()? {
        buffer.add(scratch(&df.0, true))?;
    }
    save(path, |file| {
        arrow_csv::Writer::new(file).write(&df.0).map_err(error)
    })
}

pub fn df_write_parquet(df: &Frame, path: &str) -> Result<()> {
    save(path, |file| {
        let mut buffer = Reservation::default();
        let limited = budget::limited()?;
        if limited {
            buffer.add(8192)?;
        }
        let mut writer = ArrowWriter::try_new(file, df.0.schema(), None).map_err(error)?;
        if limited {
            for start in (0..df.0.num_rows()).step_by(8192) {
                let batch = df.0.slice(start, (df.0.num_rows() - start).min(8192));
                buffer.ensure(scratch(&batch, false))?;
                writer.write(&batch).map_err(error)?;
                buffer.ensure(writer.memory_size())?;
                writer.flush().map_err(error)?;
                buffer.shrink_to(8192);
            }
        } else {
            writer.write(&df.0).map_err(error)?;
        }
        writer.close().map_err(error)?;
        Ok(())
    })
}

fn file_hash(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut reader = File::open(path).map_err(error)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut reader, &mut hash).map_err(error)?;
    Ok(format!("{:x}", hash.finalize()))
}

/// Publish two immutable files in a private directory. Readers require the
/// final .ready marker. Interrupted batches without a marker are incomplete.
pub fn df_write_pair(df: &Frame, parquet: &str, csv: &str) -> Result<()> {
    publish_pair(df, parquet, csv, |_| {})
}

fn publish_pair(df: &Frame, parquet: &str, csv: &str, checkpoint: impl Fn(u8)) -> Result<()> {
    use std::fs;
    use std::io::Write;
    let p = Path::new(parquet);
    let c = Path::new(csv);
    let marker = format!("{parquet}.ready");
    if p.parent() != c.parent() || p == c || c == Path::new(&marker) {
        return Err("Use destinos distintos no mesmo diretório".into());
    }
    let csv_name = c
        .file_name()
        .and_then(|x| x.to_str())
        .filter(|s| !s.contains(['\r', '\n']))
        .ok_or("Nome CSV inválido")?;
    let dir = p
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parquet_name = p
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.contains(['\n', '\r']))
        .ok_or("Nome Parquet inválido")?;
    let directory = File::open(dir).map_err(error)?;
    let staged = tempfile::tempdir_in(dir).map_err(error)?;
    let a = staged.path().join("data.parquet");
    let b = staged.path().join("data.csv");
    if Path::new(&marker).try_exists().map_err(error)? {
        return Err("Lote já publicado".into());
    }
    let path = a.to_str().ok_or("Caminho inválido")?;
    df_write_parquet(df, path)?;
    df_write_csv(&df_parquet(path)?, b.to_str().ok_or("Caminho inválido")?)?;
    let schema: Vec<_> = df.0.schema().fields().iter().map(|f|
        serde_json::json!({"name": f.name(), "type": f.data_type().to_string(), "nullable": f.is_nullable()})
    ).collect();
    let manifest = serde_json::json!({
        "version": 1, "rows": df.0.num_rows(), "schema": schema,
        "csv": {"name":csv_name, "sha256":file_hash(&b)?},
        "parquet":{"name":parquet_name, "sha256":file_hash(&a)?}
    });
    // A hard link only succeeds for a new name. Never remove a pre-existing output.
    fs::hard_link(&a, p).map_err(error)?;
    checkpoint(1);
    if let Err(e) = fs::hard_link(&b, c) {
        fs::remove_file(p).map_err(error)?;
        return Err(error(e));
    }
    checkpoint(2);
    if let Err(e) = directory
        .sync_all()
        .map_err(error)
        .and_then(|()| save(&marker, |file| writeln!(file, "{manifest}").map_err(error)))
    {
        let a = fs::remove_file(c);
        let b = fs::remove_file(p);
        a.and(b).map_err(error)?;
        return Err(e);
    }
    checkpoint(3);
    // Once readers can see the marker, never roll back visible files.
    directory
        .sync_all()
        .map_err(|e| format!("Lote visível, durabilidade incerta: {e}"))
}

#[test]
fn interruption_at_each_link() {
    use std::{fs, process::Command};
    const PHASE: &str = "LUDAS_TEST_PAIR_PHASE";
    if let Ok(stop) = std::env::var(PHASE) {
        let frame = df_csv("source.csv", &["n:int"]).unwrap();
        publish_pair(&frame, "result.parquet", "result.csv", |phase| {
            if phase.to_string() == stop {
                std::process::exit(76);
            }
        })
        .unwrap();
        panic!("Checkpoint ausente");
    }
    for phase in 1..=3 {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        fs::write(base.join("source.csv"), "n\n10\n20\n").unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "output::interruption_at_each_link"])
            .current_dir(base)
            .env(PHASE, phase.to_string())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(76));
        let marker = base.join("result.parquet.ready");
        assert_eq!(marker.exists(), phase == 3);
        assert!(base.join("result.parquet").is_file());
        assert_eq!(base.join("result.csv").is_file(), phase >= 2);
        if phase == 3 {
            let data: serde_json::Value =
                serde_json::from_slice(&fs::read(marker).unwrap()).unwrap();
            for ext in ["parquet", "csv"] {
                assert_eq!(
                    data[ext]["sha256"],
                    file_hash(&base.join(format!("result.{ext}"))).unwrap()
                );
            }
        }
    }
}
