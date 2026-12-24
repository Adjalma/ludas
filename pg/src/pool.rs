//! Um destino por processo. Uma conexão fica indisponível durante toda a limpeza.
use super::{Client, Database};
use std::{
    env,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Target {
    pub socket: PathBuf,
    pub user: String,
    pub name: String,
}

struct State {
    // A identidade do Arc muda também em uma sequência A → B → A.
    socket: Arc<PathBuf>,
    leased: usize,
    idle: Vec<Client>,
}
struct Pool {
    target: Target,
    capacity: usize,
    state: Mutex<State>,
}
static POOL: OnceLock<Pool> = OnceLock::new();

pub fn pooled(name: &str) -> Result<Database, String> {
    let mut target = Target::read(name)?;
    // Uma única resolução por empréstimo. A conexão nova usa o mesmo caminho
    // que serviu para escolher o conjunto de conexões ociosas.
    let resolved = target
        .socket
        .canonicalize()
        .map_err(|_| "Diretório de socket indisponível")?;
    let capacity = match env::var_os("SENTINELA_PG_POOL") {
        None => 8,
        Some(v) => v
            .to_str()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=64).contains(n))
            .ok_or("SENTINELA_PG_POOL deve estar entre 1 e 64")?,
    };
    let pool = POOL.get_or_init(|| Pool {
        target: target.clone(),
        capacity,
        state: Mutex::new(State {
            socket: Arc::new(resolved.clone()),
            leased: 0,
            idle: Vec::new(),
        }),
    });
    if pool.target != target || pool.capacity != capacity {
        return Err("O pool já está associado a outra configuração".into());
    }
    let (idle, socket, stale) = {
        let mut state = pool.state.lock().unwrap();
        if state.leased >= capacity {
            return Err("Pool PostgreSQL ocupado".into());
        }
        let stale = if *state.socket != resolved {
            state.socket = Arc::new(resolved);
            std::mem::take(&mut state.idle)
        } else {
            Vec::new()
        };
        state.leased += 1;
        (state.idle.pop(), state.socket.clone(), stale)
    };
    let mut db = Database {
        client: idle,
        statements: Default::default(),
        pool_socket: Some(socket.clone()),
    };
    // Desconectar pode bloquear. Não segure o mutex durante a limpeza.
    drop(stale);
    if db
        .client
        .as_mut()
        .is_none_or(|c| c.is_closed() || c.simple_query("SELECT 1").is_err())
    {
        db.client = None;
        target.socket = (*socket).clone();
        db.client = Some(target.connect()?);
    }
    Ok(db)
}

impl Drop for Database {
    fn drop(&mut self) {
        let Some(socket) = self.pool_socket.take() else {
            return;
        };
        // Libera os statements antes de descartar o estado da sessão.
        self.statements.clear();
        let clean = self.client.take().and_then(|mut client| {
            if std::thread::panicking() || client.is_closed() {
                return None;
            }
            client.batch_execute("ROLLBACK").ok()?;
            client.batch_execute("DISCARD ALL").ok()?;
            Some(client)
        });
        let mut state = POOL.get().unwrap().state.lock().unwrap();
        state.leased -= 1;
        if Arc::ptr_eq(&state.socket, &socket) {
            if let Some(c) = clean {
                state.idle.push(c);
            }
        }
    }
}
