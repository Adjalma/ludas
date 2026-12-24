//! SQLite para executáveis Sentinela.
use rusqlite::params_from_iter;
pub use rusqlite::{types::Value, Connection};

pub fn open(path: &str) -> Result<Connection, String> {
    let db = Connection::open(path).map_err(|e| e.to_string())?;
    db.pragma_update(None, "foreign_keys", true)
        .map_err(|e| e.to_string())?;
    Ok(db)
}

pub fn exec(db: &Connection, sql: &str, params: &[Value]) -> Result<i64, String> {
    db.prepare_cached(sql)
        .and_then(|mut stmt| stmt.execute(params_from_iter(params)))
        .map(|n| n as i64)
        .map_err(|e| e.to_string())
}

pub fn scalar(db: &Connection, sql: &str, params: &[Value]) -> Result<i64, String> {
    let mut stmt = db.prepare_cached(sql).map_err(|e| e.to_string())?;
    if !stmt.readonly() || stmt.column_count() != 1 {
        return Err("Consulta deve ler uma coluna".into());
    }
    stmt.query_row(params_from_iter(params), |r| r.get(0))
        .map_err(|e| e.to_string())
}

/// Uma linha de inteiros, sem materializar o restante da consulta.
pub fn int_row(db: &Connection, sql: &str, params: &[Value]) -> Result<Vec<i64>, String> {
    let mut stmt = db.prepare(sql).map_err(|e| e.to_string())?;
    let width = stmt.column_count();
    if !stmt.readonly() || !(1..=64).contains(&width) {
        return Err("Esperada consulta de 1 a 64 colunas".into());
    }
    let mut rows = stmt
        .query(params_from_iter(params))
        .map_err(|e| e.to_string())?;
    let row = rows
        .next()
        .map_err(|e| e.to_string())?
        .ok_or("Consulta sem linhas")?;
    let values = (0..width)
        .map(|index| row.get::<_, i64>(index))
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    if rows.next().map_err(|e| e.to_string())?.is_some() {
        return Err("Consulta retornou mais de uma linha".into());
    }
    Ok(values)
}

pub fn readonly(path: &str) -> Result<Connection, String> {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    db.busy_timeout(std::time::Duration::from_millis(100))
        .map_err(|e| e.to_string())?;
    Ok(db)
}

/// O prazo é da conexão inteira, inclusive entre duas consultas da mesma transação.
pub fn readonly_for(path: &str, millis: i64) -> Result<Connection, String> {
    if !(1..=60000).contains(&millis) {
        return Err("Prazo SQLite inválido".into());
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(millis as u64);
    let mut db = readonly(path)?;
    db.progress_handler(1000, Some(move || std::time::Instant::now() >= deadline))
        .map_err(|e| e.to_string())?;
    Ok(db)
}

pub fn texts(db: &Connection, sql: &str, params: &[Value]) -> Result<Vec<String>, String> {
    let mut stmt = db.prepare_cached(sql).map_err(|e| e.to_string())?;
    if !stmt.readonly() || stmt.column_count() != 1 {
        return Err("Consulta deve ler uma coluna".into());
    }
    let mut rows = stmt
        .query(params_from_iter(params))
        .map_err(|e| e.to_string())?;
    let mut result = Vec::new();
    let mut remaining = 1024 * 1024usize;
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let text = row
            .get_ref(0)
            .map_err(|e| e.to_string())?
            .as_str()
            .map_err(|_| "Esperado texto não nulo")?;
        if result.len() >= 1024 || text.len() > remaining {
            return Err("Resultado textual excede o limite".into());
        }
        remaining -= text.len();
        result.push(text.to_owned());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_integer_row() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE t(n INTEGER); INSERT INTO t VALUES (1),(2);")
            .unwrap();
        assert_eq!(
            int_row(
                &db,
                "SELECT count(*),sum(n) FROM t WHERE n>=?",
                &[Value::Integer(1)]
            )
            .unwrap(),
            [2, 3]
        );
        for sql in [
            "SELECT NULL",
            "SELECT 2.5",
            "SELECT '1'",
            "SELECT n FROM t",
            "SELECT 1 WHERE 0",
            "DELETE FROM t RETURNING n",
            "SELECT 1; DELETE FROM t",
        ] {
            assert!(int_row(&db, sql, &[]).is_err(), "{sql}");
        }
        assert!(int_row(&db, &format!("SELECT {}", ["1"; 65].join(",")), &[]).is_err());
        assert_eq!(scalar(&db, "SELECT count(*) FROM t", &[]).unwrap(), 2);
    }

    #[test]
    fn bounded_text_results() {
        let db = open(":memory:").unwrap();
        let query = "WITH RECURSIVE t(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM t WHERE n<?) SELECT 'a' FROM t";
        assert_eq!(
            texts(&db, query, &[Value::Integer(1024)]).unwrap().len(),
            1024
        );
        assert!(texts(&db, query, &[Value::Integer(1025)]).is_err());
        for sql in [
            "SELECT NULL",
            "SELECT 42",
            "SELECT 'a','b'",
            "SELECT hex(zeroblob(524289))",
            "CREATE TABLE tmp(a)",
        ] {
            assert!(texts(&db, sql, &[]).is_err());
        }
        assert_eq!(texts(&db, "SELECT 'ação'", &[]).unwrap(), ["ação"]);
    }

    #[test]
    fn bound_parameters_and_rollback() {
        let db = open(":memory:").unwrap();
        exec(
            &db,
            "CREATE TABLE items(k TEXT PRIMARY KEY, n INTEGER)",
            &[],
        )
        .unwrap();
        let insert = "INSERT INTO items VALUES (?,?)";
        exec(
            &db,
            insert,
            &[Value::Text("d'água".into()), Value::Integer(12)],
        )
        .unwrap();
        exec(&db, "BEGIN", &[]).unwrap();
        exec(
            &db,
            insert,
            &[Value::Text("novo".into()), Value::Integer(10)],
        )
        .unwrap();
        exec(&db, "ROLLBACK", &[]).unwrap();
        assert_eq!(scalar(&db, "SELECT sum(n) FROM items", &[]).unwrap(), 12);
        assert!(scalar(&db, "SELECT * FROM items", &[]).is_err());
        assert!(scalar(&db, "DELETE FROM items RETURNING n", &[]).is_err());
        assert!(exec(&db, insert, &[]).is_err());
    }

    #[test]
    fn read_deadline_interrupts_long_queries() {
        assert!(readonly_for(":memory:", 0).is_err());
        let db = readonly_for(":memory:", 1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let result=scalar(&db,"WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<100000) SELECT sum(x) FROM n",&[]);
        assert!(result.unwrap_err().contains("interrupted"));
    }
}
