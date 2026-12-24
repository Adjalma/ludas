use super::*;

fn path(dir: &tempfile::TempDir, name: &str) -> String {
    dir.path().join(name).to_str().unwrap().to_owned()
}

#[test]
fn nullable_types_and_aggregation() {
    let dir = tempfile::tempdir().unwrap();
    let p = path(&dir, "input.csv");
    std::fs::write(&p, "k,n,d,b\nA,1,1.5,true\nA,0,,false\nA,,,\nB,,,\n,4,,\n").unwrap();
    let x = df_csv(&p, &["k:text", "n:int", "d:float", "b:bool"]).unwrap();
    assert_eq!(df_bool(&x, "b", 1).unwrap(), Some(false));
    assert_eq!(df_float(&x, "d", 0).unwrap(), Some(1.5));
    assert_eq!(df_int(&x, "n", 2).unwrap(), None);
    assert!(df_int(&x, "k", 0).is_err());
    assert!(df_int(&x, "n", -1).is_err());
    assert!(df_text(&x, "k", 5).is_err());
    let groups = df_group(&x, "k", "n").unwrap();
    assert_eq!(df_rows(&groups), 3);
    assert_eq!(df_text(&groups, "key", 0).unwrap(), None);
    assert_eq!(df_int(&groups, "count", 1).unwrap(), Some(2));
    assert_eq!(df_float(&groups, "mean", 1).unwrap(), Some(0.5));
    assert_eq!(df_int(&groups, "sum", 2).unwrap(), None);
    assert_eq!(df_int(&groups, "count", 2).unwrap(), Some(0));
    assert_eq!(df_rows(&df_ge(&x, "n", 0).unwrap()), 3);
    let out = path(&dir, "test.parquet");
    df_write_parquet(&x, &out).unwrap();
    assert!(df_write_parquet(&groups, &out).is_err());
    let restored = df_parquet(&out).unwrap();
    assert_eq!(x.0, restored.0);
    assert_eq!(df_group(&restored, "k", "n").unwrap().0, groups.0);
    assert_eq!(df_float(&groups, "mean", 2).unwrap(), None);
}

#[test]
fn join_duplicates_and_nulls() {
    let dir = tempfile::tempdir().unwrap();
    let left = path(&dir, "left.csv");
    let right = path(&dir, "right.csv");
    std::fs::write(&left, "k,n\na,2\na,3\n,9\nb,1\n").unwrap();
    std::fs::write(&right, "k,v\na,X\na,Y\n,Z\n").unwrap();
    let a = df_csv(&left, &["k:text", "n:int"]).unwrap();
    let b = df_csv(&right, &["k:text", "v:text"]).unwrap();
    let joined = df_join(&a, &b, "k").unwrap();
    assert_eq!(df_rows(&joined), 4);
    assert_eq!(df_text(&joined, "v", 3).unwrap().as_deref(), Some("Y"));
    assert!(df_join(&a, &a, "k").is_err());
    assert!(df_select(&a, &["n", "n"]).is_err());
    assert!(df_csv(&left, &["wrong:text", "n:int"]).is_err());
}

#[test]
fn empty_and_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(&dir, "input.csv");
    std::fs::write(&path, "k,n\na,9223372036854775807\na,1\n").unwrap();
    let df = df_csv(&path, &["k:text", "n:int"]).unwrap();
    assert!(df_group(&df, "k", "n").is_err());
    let empty = df_eq(&df, "k", "z").unwrap();
    assert_eq!(df_rows(&df_group(&empty, "k", "n").unwrap()), 0);
    std::fs::write(&path, "k,n\n").unwrap();
    assert_eq!(df_rows(&df_csv(&path, &["k:text", "n:int"]).unwrap()), 0);
}

#[test]
fn parquet_projection() {
    let dir = tempfile::tempdir().unwrap();
    let csv = path(&dir, "in.csv");
    let out = path(&dir, "out.parquet");
    for input in ["k,n,b\nx,1,true\n", "k,n,b\n"] {
        std::fs::write(&csv, input).unwrap();
        let df = df_csv(&csv, &["k:text", "n:int", "b:bool"]).unwrap();
        df_write_parquet(&df, &out).unwrap();
        let names = ["b", "k"];
        assert_eq!(
            df_parquet_select(&out, &names).unwrap().0,
            df_select(&df, &names).unwrap().0
        );
        for invalid in [&[][..], &["x"], &["n", "n"]] {
            assert!(df_parquet_select(&out, invalid).is_err());
        }
        std::fs::remove_file(&out).unwrap();
    }
}

#[test]
fn incremental_stats() {
    let _guard = stats::TASK_TEST.lock().unwrap();
    let jobs: Vec<_> = (0..4).map(|_| df_stats_async("", "n").unwrap()).collect();
    assert!(df_stats_async("", "n").is_err());
    drop(jobs);

    let dir = tempfile::tempdir().unwrap();
    for (label, data) in [
        ("ok", "1,a\n,b\n3,c\n"),
        ("null", ",a\n"),
        ("empty", ""),
        ("overflow", "9223372036854775807,a\n1,b\n"),
    ] {
        let file = path(&dir, label);
        let csv = path(&dir, "input.csv");
        std::fs::write(&csv, format!("n,k\n{data}")).unwrap();
        df_write_parquet(&df_csv(&csv, &["n:int", "k:text"]).unwrap(), &file).unwrap();
        assert!(df_stats(&file, "k").is_err());
        assert!(df_sum_ge(&file, "k", 0).is_err());
        assert!(df_sum_ge(&file, "missing", 0).is_err());
        let filtered = df_sum_ge(&file, "n", 3).unwrap();
        let expected = match label {
            "ok" => Some(3),
            "overflow" => Some(i64::MAX),
            _ => None,
        };
        assert_eq!(df_int(&filtered, "sum", 0).unwrap(), expected);
        assert_eq!(
            df_int(&filtered, "count", 0).unwrap(),
            Some(i64::from(expected.is_some()))
        );
        assert_eq!(
            df_sum_ge(&file, "n", i64::MIN).is_err(),
            label == "overflow"
        );
        let stats = df_wait(df_stats_async(&file, "n").unwrap());
        if label == "overflow" {
            assert!(stats.is_err());
            continue;
        }
        let t = stats.unwrap();
        assert_eq!(
            df_float(&t, "stddev_pop", 0).unwrap(),
            (label == "ok").then_some(1.0)
        );
        assert_eq!(
            df_int(&t, "nulls", 0).unwrap(),
            Some(i64::from(label != "empty"))
        );
    }
    assert!(df_wait(df_stats_async(&path(&dir, "missing"), "n").unwrap()).is_err());
}

#[test]
fn concurrent_publication_preserves_one_complete_file() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let out = path(&dir, "race.csv");
    use std::sync::mpsc::{channel, Receiver, Sender};
    let write_one = |byte, ready: Sender<()>, other: Receiver<()>| {
        save(&out, |file| {
            file.write_all(&[byte; 8192]).map_err(error)?;
            assert!(!Path::new(&out).exists());
            ready.send(()).unwrap();
            other
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            file.write_all(&[byte; 8192]).map_err(error)
        })
    };
    let winner = std::thread::scope(|s| {
        let (a_ready, from_a) = channel();
        let (b_ready, from_b) = channel();
        let a = s.spawn(|| write_one(b'a', a_ready, from_b));
        let b = s.spawn(|| write_one(b'b', b_ready, from_a));
        match (a.join().unwrap(), b.join().unwrap()) {
            (Ok(()), Err(_)) => b'a',
            (Err(_), Ok(())) => b'b',
            _ => panic!("Apenas um gravador deve publicar"),
        }
    });
    assert_eq!(std::fs::read(out).unwrap(), vec![winner; 16384]);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn checked_column_arithmetic() {
    let dir = tempfile::tempdir().unwrap();
    let p = path(&dir, "ops.csv");
    std::fs::write(&p, "a,b,x,y\n-7,2,1.5,2.0\n,0,,0.0\n").unwrap();
    let types = ["a:int", "b:int", "x:float", "y:float"];
    let t = df_csv(&p, &types).unwrap();
    let q = df_div(&t, "a", "b", "q").unwrap();
    assert_eq!(df_int(&q, "q", 0).unwrap(), Some(-3));
    assert_eq!(df_int(&q, "q", 1).unwrap(), None);
    assert!(df_int(&t, "q", 0).is_err());
    for (op, expected) in [
        (df_add as fn(&Frame, &str, &str, &str) -> Result<Frame>, 3.5),
        (df_sub, -0.5),
        (df_mul, 3.0),
        (df_div, 0.75),
    ] {
        let out = op(&t, "x", "y", "v").unwrap();
        assert_eq!(df_float(&out, "v", 0).unwrap(), Some(expected));
        assert_eq!(df_float(&out, "v", 1).unwrap(), None);
        assert!(op(&t, "x", "a", "v").is_err());
        assert!(op(&t, "a", "b", "b").is_err());
        assert!(op(&t, "a", "b", "").is_err());
        assert!(op(&t, "a", "missing", "v").is_err());
    }
    std::fs::write(&p, "a,b,x,y\n-9223372036854775808,-1,1e308,2\n").unwrap();
    let limits = df_csv(&p, &types).unwrap();
    assert!(df_div(&limits, "a", "b", "q").is_err());
    assert!(df_mul(&limits, "a", "b", "q").is_err());
    assert!(df_sub(&limits, "a", "b", "q").is_ok());
    assert!(df_mul(&limits, "x", "y", "q").is_err());
    std::fs::write(&p, "a,b,x,y\n1,0,2,-0.0\n").unwrap();
    let zeros = df_csv(&p, &types).unwrap();
    for (a, b) in [("a", "b"), ("x", "y")] {
        assert_eq!(
            df_div(&zeros, a, b, "q").unwrap_err(),
            "Divisão por zero na linha 0"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn publication_survives_process_loss_and_allocation_failure() {
    use std::io::Write;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const MODE: &str = "SENTINELA_TEST_PUBLICATION";
    if let Ok(mode) = std::env::var(MODE) {
        let result = save("out", |file| {
            file.write_all(&[7; 65536]).map_err(error)?;
            file.sync_all().map_err(error)?;
            assert!(!Path::new("out").exists());
            if mode == "interrupt" {
                std::fs::write("ready", []).unwrap();
                std::thread::sleep(Duration::from_secs(30));
                panic!("Interrupção não recebida");
            }
            // O processo filho só dispõe de 256 MiB de espaço virtual.
            Vec::<u8>::new()
                .try_reserve_exact(512 * 1024 * 1024)
                .map_err(|_| "Alocação recusada pelo sistema".to_owned())
        });
        assert_eq!(result.unwrap_err(), "Alocação recusada pelo sistema");
        assert!(!Path::new("out").exists());
        save("out", |file| file.write_all(b"recuperado").map_err(error)).unwrap();
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let child = |mode: &str| {
        Command::new("prlimit")
            .args(["--as=268435456", "--"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::publication_survives_process_loss_and_allocation_failure",
            ])
            .current_dir(dir.path())
            .env(MODE, mode)
            .spawn()
            .unwrap()
    };
    let mut interrupted = child("interrupt");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dir.path().join("ready").exists() {
        assert!(interrupted.try_wait().unwrap().is_none());
        if Instant::now() > deadline {
            let _ = interrupted.kill();
            let _ = interrupted.wait();
            panic!("O gravador não sinalizou a escrita");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    interrupted.kill().unwrap();
    assert_eq!(interrupted.wait().unwrap().signal(), Some(9));
    let out = dir.path().join("out");
    assert!(!out.exists());
    use std::os::unix::fs::OpenOptionsExt;
    if File::options()
        .write(true)
        .custom_flags(rustix::fs::OFlags::TMPFILE.bits() as i32)
        .open(dir.path())
        .is_ok()
    {
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    assert!(child("memory").wait().unwrap().success());
    assert_eq!(std::fs::read(out).unwrap(), b"recuperado");
}

#[test]
fn conditional_sum_without_statistics() {
    use parquet::file::properties::{EnabledStatistics, WriterProperties};
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "plain.parquet");
    let props = WriterProperties::builder()
        .set_statistics_enabled(EnabledStatistics::None)
        .build();
    let data = vec![Some(i64::MAX), None, Some(i64::MIN), Some(1)];
    let batch =
        RecordBatch::try_from_iter([("n", Arc::new(Int64Array::from(data)) as ArrayRef)]).unwrap();
    let mut writer =
        ArrowWriter::try_new(File::create(&file).unwrap(), batch.schema(), Some(props)).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();
    let stats = df_stats_many(&file, &["n"]).unwrap();
    assert_eq!(df_int(&stats, "sum", 0).unwrap(), Some(0));
    let sigma = df_float(&stats, "stddev_pop", 0).unwrap().unwrap();
    let expected = (2.0_f64 / 3.0).sqrt() * i64::MAX as f64;
    assert!((sigma / expected - 1.0).abs() < 1e-14);
    let all = df_sum_ge(&file, "n", i64::MIN).unwrap();
    assert_eq!(df_int(&all, "sum", 0).unwrap(), Some(0));
    assert_eq!(df_int(&all, "count", 0).unwrap(), Some(3));
    let top = df_sum_ge(&file, "n", i64::MAX).unwrap();
    assert_eq!(df_int(&top, "sum", 0).unwrap(), Some(i64::MAX));
    assert_eq!(df_int(&top, "count", 0).unwrap(), Some(1));
    assert_eq!(df_sum_ge(&file, "n", 1).unwrap_err(), "Soma fora de i64");
}

#[test]
fn multi_stats_order_validation_and_task_limits() {
    let _guard = stats::TASK_TEST.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let csv = path(&dir, "data.csv");
    let file = path(&dir, "data.parquet");
    std::fs::write(&csv, "a,b,c,d\n1,x,9,\n2,y,,\n3,z,3,\n").unwrap();
    let data = df_csv(&csv, &["a:int", "b:text", "c:int", "d:int"]).unwrap();
    df_write_parquet(&data, &file).unwrap();
    for names in [
        vec![],
        vec!["a", "a"],
        vec!["a", "missing"],
        vec!["b"],
        vec!["a"; 65],
    ] {
        assert!(df_stats_many(&file, &names).is_err());
    }
    let group = df_task_group();
    let tasks: Vec<_> = (0..4)
        .map(|_| df_stats_many_in(&group, &file, &["c", "a", "d"]).unwrap())
        .collect();
    assert!(df_stats_async(&file, "a").is_err());
    for task in tasks {
        let table = df_wait_timeout(task, 5000).unwrap();
        assert_eq!(df_rows(&table), 3);
        for (i, name) in ["c", "a", "d"].iter().enumerate() {
            let single = df_stats(&file, name).unwrap();
            assert_eq!(
                df_text(&table, "column", i as i64).unwrap().as_deref(),
                Some(*name)
            );
            for field in ["count", "nulls", "sum", "min", "max"] {
                assert_eq!(df_int(&table, field, i as i64), df_int(&single, field, 0));
            }
            for field in ["mean", "stddev_pop"] {
                assert_eq!(
                    df_float(&table, field, i as i64),
                    df_float(&single, field, 0)
                );
            }
        }
    }
    df_cancel_group(&group);
    assert!(df_stats_many_in(&group, &file, &["a"]).is_err());
}

#[test]
fn multi_stats_reports_overflow_and_empty_files() {
    let dir = tempfile::tempdir().unwrap();
    let csv = path(&dir, "data.csv");
    for (name, body) in [("empty", ""), ("overflow", "1,9223372036854775807\n1,1\n")] {
        let file = path(&dir, name);
        std::fs::write(&csv, format!("a,b\n{body}")).unwrap();
        df_write_parquet(&df_csv(&csv, &["a:int", "b:int"]).unwrap(), &file).unwrap();
        let result = df_stats_many(&file, &["a", "b"]);
        if body.is_empty() {
            let table = result.unwrap();
            assert_eq!(df_int(&table, "count", 1), Ok(Some(0)));
            assert_eq!(df_int(&table, "sum", 0), Ok(None));
        } else {
            assert_eq!(result.unwrap_err(), "Soma fora de i64");
        }
    }
}

#[test]
fn conditional_sum_sparse_dense_and_partial_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "sparse.parquet");
    let mut data = vec![None; 2 * 8192 + 67];
    for (block, count) in [(1, 16), (2, 17), (3, 64), (127, 1), (128, 3)] {
        for i in 0..count {
            data[block * 64 + 63 - i] = Some(i as i64 - 12);
        }
    }
    // Um lote com um valor acima do limiar e uma cauda parcial esparsa.
    data[8192..8192 + 2049].fill(Some(-3));
    data[2 * 8192 + 66] = Some(99);
    let batch =
        RecordBatch::try_from_iter([("n", Arc::new(Int64Array::from(data.clone())) as ArrayRef)])
            .unwrap();
    let mut writer =
        ArrowWriter::try_new(File::create(&file).unwrap(), batch.schema(), None).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();
    for floor in [i64::MIN, -12, 0, 99, 100] {
        let kept: Vec<_> = data
            .iter()
            .flatten()
            .copied()
            .filter(|&n| n >= floor)
            .collect();
        let result = df_sum_ge(&file, "n", floor).unwrap();
        assert_eq!(
            df_int(&result, "count", 0).unwrap(),
            Some(kept.len() as i64)
        );
        assert_eq!(
            df_int(&result, "sum", 0).unwrap(),
            (!kept.is_empty()).then(|| kept.iter().sum())
        );
    }
}

#[test]
fn csv_group_matches_materialized_across_batches() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "group.csv");
    let spec = &["k:text", "n:int", "flag:bool"];
    let group = || df_csv_group(&file, spec, "k", "n");
    let header = "k,n,flag\n";
    std::fs::write(&file, header).unwrap();
    assert_eq!(df_rows(&group().unwrap()), 0);
    assert!(df_csv_group(&file, spec, "k", "flag").is_err());
    assert!(df_csv_group(&file, spec, "missing", "n").is_err());
    let mut data = header.to_owned();
    data.push_str("a,9223372036854775807,true\n");
    data.push_str(&",,false\n\"São,Paulo\",-4,true\nvazio,,true\n".repeat(3000));
    data.push_str("a,1,false\na,-1,true\n,7,true\n");
    std::fs::write(&file, &data).unwrap();
    let expected = df_group(&df_csv(&file, spec).unwrap(), "k", "n").unwrap();
    assert_eq!(group().unwrap().0, expected.0);
    std::fs::write(&file, format!("{data}a,1,true\n")).unwrap();
    assert_eq!(group().unwrap_err(), "Soma fora de i64");
    std::fs::write(&file, format!("{data}a,1,invalido\n")).unwrap();
    assert!(group().is_err());
}

#[test]
fn deadlines_interrupt_each_stage_and_preserve_retries() {
    use std::cell::Cell;
    let dir = tempfile::tempdir().unwrap();
    let csv = path(&dir, "input.csv");
    let parquet = path(&dir, "input.parquet");
    std::fs::write(&csv, format!("k,n\n{}", "a,1\n".repeat(9000))).unwrap();
    let spec = &["k:text", "n:int"];
    df_write_parquet(&df_csv(&csv, spec).unwrap(), &parquet).unwrap();
    for use_csv in [true, false] {
        let run = |check: &dyn Fn() -> Result<()>| {
            if use_csv {
                csv_group(&csv, spec, "k", "n", check)
            } else {
                stats::sum_ge(&parquet, "n", 0, check)
            }
        };
        let checks = Cell::new(0);
        let expected = run(&|| {
            checks.set(checks.get() + 1);
            Ok(())
        })
        .unwrap();
        assert!(checks.get() >= 6);
        for stop in 1..=checks.get() {
            let calls = Cell::new(0);
            let error = run(&|| {
                calls.set(calls.get() + 1);
                if calls.get() == stop {
                    Err("interrompido".into())
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
            assert_eq!(error, "interrompido");
            assert_eq!(run(&|| Ok(())).unwrap().0, expected.0);
        }
    }
}

#[test]
fn conditional_sum_checks_inside_blocks_and_tail() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "blocks.parquet");
    let mut data = vec![-10_i64; 16385];
    for index in [128, 255, 256, 8191, 16384] {
        data[index] = 7;
    }
    let batch =
        RecordBatch::try_from_iter([("n", Arc::new(Int64Array::from(data)) as ArrayRef)]).unwrap();
    let mut writer =
        ArrowWriter::try_new(File::create(&file).unwrap(), batch.schema(), None).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();
    for (floor, count, sum) in [(7, 5, 35), (8, 0, 0), (-10, 16385, 35 - 163800)] {
        let result = df_sum_ge(&file, "n", floor).unwrap();
        assert_eq!(df_int(&result, "count", 0).unwrap(), Some(count));
        assert_eq!(
            df_int(&result, "sum", 0).unwrap(),
            (count > 0).then_some(sum)
        );
    }
}
