//! PostgreSQL local via socket Unix. Não abre conexões TCP.
use postgres::{types::ToSql, Client, Config, NoTls, Statement};
use std::{collections::HashMap, env, path::PathBuf, sync::Arc, time::Duration};

mod pool;
pub use pool::pooled;
use pool::Target;

pub struct Database {
    client: Option<Client>,
    pool_socket: Option<Arc<PathBuf>>,
    statements: HashMap<String, Statement>,
}

pub enum Param {
    Text(String),
    Int(i64),
}

impl Target {
    fn read(name: &str) -> Result<Self, String> {
        let socket =
            PathBuf::from(env::var_os("SENTINELA_PG_SOCKET").ok_or("Defina SENTINELA_PG_SOCKET")?);
        if !socket.is_absolute() || !socket.is_dir() {
            return Err("Diretório de socket inválido".into());
        }
        let user = env::var("SENTINELA_PG_USER").map_err(|_| "Defina SENTINELA_PG_USER")?;
        Ok(Self {
            socket,
            user,
            name: name.into(),
        })
    }
    fn connect(&self) -> Result<Client, String> {
        Config::new().host_path(&self.socket).user(&self.user).dbname(&self.name)
        .connect_timeout(Duration::from_secs(3))
        .options("-c statement_timeout=3000 -c lock_timeout=500 -c idle_in_transaction_session_timeout=15000")
        .connect(NoTls).map_err(|_|"PostgreSQL local indisponível".into())
    }
}
pub fn local(name: &str) -> Result<Database, String> {
    Ok(Database {
        client: Some(Target::read(name)?.connect()?),
        pool_socket: None,
        statements: HashMap::new(),
    })
}

fn diagnostic(e: postgres::Error) -> String {
    match e.code() {
        Some(code) => format!("Erro PostgreSQL (SQLSTATE {})", code.code()),
        None => "Falha na operação PostgreSQL".into(),
    }
}

impl Database {
    fn prepare(&mut self, sql: &str) -> Result<Statement, String> {
        if let Some(s) = self.statements.get(sql) {
            return Ok(s.clone());
        }
        let stmt = self
            .client
            .as_mut()
            .unwrap()
            .prepare(sql)
            .map_err(diagnostic)?;
        if self.statements.len() < 64 {
            self.statements.insert(sql.to_owned(), stmt.clone());
        }
        Ok(stmt)
    }
}

fn params(values: &[Param]) -> Vec<&(dyn ToSql + Sync)> {
    values
        .iter()
        .map(|v| -> &(dyn ToSql + Sync) {
            match v {
                Param::Text(t) => t,
                Param::Int(n) => n,
            }
        })
        .collect()
}

pub fn exec(db: &mut Database, sql: &str, values: &[Param]) -> Result<i64, String> {
    let stmt = db.prepare(sql)?;
    if !stmt.columns().is_empty() {
        return Err("Use pg_int para consultas".into());
    }
    let n = db
        .client
        .as_mut()
        .unwrap()
        .execute(&stmt, &params(values))
        .map_err(diagnostic)?;
    n.try_into().map_err(|_| "Contagem fora de i64".into())
}
pub fn scalar(db: &mut Database, sql: &str, values: &[Param]) -> Result<i64, String> {
    let stmt = db.prepare(sql)?;
    if stmt.columns().len() != 1 {
        return Err("Esperada uma coluna".into());
    }
    let row = db
        .client
        .as_mut()
        .unwrap()
        .query_one(&stmt, &params(values))
        .map_err(diagnostic)?;
    row.try_get(0)
        .map_err(|_| "Esperado BIGINT não nulo".into())
}

/// Lista de uma coluna textual, com limite de linhas e de bytes no resultado.
pub fn texts(db: &mut Database, sql: &str, values: &[Param]) -> Result<Vec<String>, String> {
    use postgres::fallible_iterator::FallibleIterator;
    let stmt = db.prepare(sql)?;
    if stmt.columns().len() != 1 {
        return Err("Esperada uma coluna".into());
    }
    let mut rows = db
        .client
        .as_mut()
        .unwrap()
        .query_raw(&stmt, params(values))
        .map_err(diagnostic)?;
    let mut result = Vec::new();
    let mut remaining = 1024 * 1024usize;
    while let Some(row) = rows.next().map_err(diagnostic)? {
        let text: &str = row.try_get(0).map_err(|_| "Esperado texto não nulo")?;
        if result.len() >= 1024 || text.len() > remaining {
            return Err("Resultado textual excede o limite".into());
        }
        remaining -= text.len();
        result.push(text.to_owned());
    }
    Ok(result)
}
