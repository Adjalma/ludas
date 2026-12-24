//! HTTP/1 local para aplicações Sentinela. O código do usuário é confiável.
// A CLI liga o driver diretamente ao programa gerado na compilação conjunta.
#[cfg(feature = "sentinela-pg")]
use sentinela_pg as _;
mod access;
mod auth;
mod body;
pub use body::{body_bool, body_bools, body_int, body_ints, body_only, body_text, body_texts};
mod params;
pub use params::{page_limit, path_param, query_bool, query_int, query_param};
mod control;
use auth::{Policy, Principal};
use control::{Control, Key};
use hyper::{
    body::HttpBody,
    service::{make_service_fn, service_fn},
    Body, Server,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::{convert::Infallible, time::Duration};
use tokio::sync::Semaphore;

pub use serde_json::json as object;
pub struct Request {
    pub method: String,
    pub path: String,
    body: Value,
    query: Result<params::Query, String>,
    principal: Principal,
}
pub struct Response {
    pub status: i64,
    pub body: Value,
}
pub fn response(status: i64, body: Value) -> Response {
    assert!((200..=599).contains(&status), "Código HTTP inválido");
    Response { status, body }
}
pub fn mock_request(method: &str, path: &str, body: Value) -> Request {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    Request {
        query: params::parse_query(query),
        method: method.into(),
        path: path.into(),
        body,
        principal: Principal::Anonymous,
    }
}
pub fn has_number(req: &Request, key: &str) -> bool {
    req.body[key].is_number()
}
pub fn number(req: &Request, key: &str) -> f64 {
    req.body[key]
        .as_f64()
        .expect("Verifique o campo com has_number")
}
pub fn has_text(req: &Request, key: &str) -> bool {
    req.body[key].is_string()
}
pub fn field_text(req: &Request, key: &str) -> String {
    req.body[key]
        .as_str()
        .expect("Verifique o campo com has_text")
        .into()
}
pub fn response_number(res: &Response, key: &str) -> f64 {
    res.body[key].as_f64().expect("Resposta sem campo numérico")
}

async fn read_body(body: &mut Body) -> Result<hyper::body::Bytes, Response> {
    const LIMIT: usize = 65536;
    let too_large = || response(413, json!({"erro":"Limite de 64 KiB"}));
    let hint = body.size_hint();
    if hint.lower() > LIMIT as u64 {
        return Err(too_large());
    }
    // O primeiro bloco pode ser o corpo inteiro. Só aloque ao receber outro.
    let mut first = hyper::body::Bytes::new();
    let mut buffer = Vec::new();
    while let Some(chunk) = body.data().await {
        let data = chunk.map_err(|_| response(400, json!({"erro":"Corpo inválido"})))?;
        if data.is_empty() {
            continue;
        }
        let used = first.len() + buffer.len();
        if data.len() > LIMIT - used {
            return Err(too_large());
        }
        if used == 0 {
            if body.is_end_stream() {
                return Ok(data);
            }
            first = data;
            continue;
        }
        if !first.is_empty() {
            let size = hint.exact().unwrap_or(0).min(LIMIT as u64) as usize;
            buffer.reserve_exact(size.max(used + data.len()));
            buffer.extend_from_slice(&first);
            first = hyper::body::Bytes::new();
        }
        if buffer.len() + data.len() > buffer.capacity() {
            let capacity = (buffer.capacity() * 2)
                .min(LIMIT)
                .max(buffer.len() + data.len());
            buffer.reserve_exact(capacity - buffer.len());
        }
        buffer.extend_from_slice(&data);
    }
    Ok(if buffer.is_empty() {
        first
    } else {
        buffer.into()
    })
}

async fn parse(mut req: hyper::Request<Body>) -> Result<Request, Response> {
    let query = params::parse_query(req.uri().query().unwrap_or(""))
        .map_err(|_| response(400, json!({"erro":"Parâmetros inválidos"})))?;
    let bytes = read_body(req.body_mut()).await?;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        let media = req
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .unwrap_or("")
            .trim();
        if !media.eq_ignore_ascii_case("application/json") {
            return Err(response(415, json!({"erro":"Use application/json"})));
        }
        body::parse(&bytes).map_err(|_| response(400, json!({"erro":"JSON inválido"})))?
    };
    Ok(Request {
        query: Ok(query),
        method: req.method().to_string(),
        path: req.uri().path().into(),
        body,
        principal: Principal::Anonymous,
    })
}

pub fn method(req: &Request) -> &str {
    &req.method
}
pub fn path(req: &Request) -> &str {
    &req.path
}
pub fn status(res: &Response) -> i64 {
    res.status
}

pub fn is_admin(req: &Request) -> bool {
    req.principal == Principal::Admin
}
pub fn client_id(req: &Request) -> Option<String> {
    match &req.principal {
        Principal::Client(id) => Some(id.clone()),
        _ => None,
    }
}

type Handler = fn(Request) -> Response;
fn unix_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn instance() -> &'static str {
    static INSTANCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    INSTANCE.get_or_init(|| format!("{}-{}", unix_ms(), std::process::id()))
}

static LOG_ERRORS: AtomicU64 = AtomicU64::new(0);

struct Event {
    timestamp: u128,
    id: u64,
    status: i64,
    us: u128,
    role: &'static str,
    action: &'static str,
    target: &'static str,
}

struct App {
    supervised: bool,
    proxy_hash: Option<String>,
    health: Arc<Semaphore>,
    handler: Handler,
    policy: Option<std::sync::RwLock<Option<Policy>>>,
    control: Control,
    slots: Arc<Semaphore>,
    timeout: Duration,
    log: Option<std::sync::mpsc::SyncSender<Event>>,
}

impl App {
    #[cfg(test)]
    async fn run(&self, req: hyper::Request<Body>) -> Response {
        let mut role = "anonimo";
        self.run_logged(req, &mut role).await
    }

    async fn run_logged(&self, req: hyper::Request<Body>, role: &mut &'static str) -> Response {
        use sha2::{Digest, Sha256};
        if let Some(expected) = &self.proxy_hash {
            let mut values = req.headers().get_all("x-ludas-proxy").iter();
            let authentic = values.next().is_some_and(|token| {
                token.as_bytes().len() == 64
                    && format!("{:x}", Sha256::digest(token.as_bytes())) == *expected
            }) && values.next().is_none();
            if !authentic {
                return response(403, json!({"erro":"Proxy obrigatório"}));
            }
        }
        let mut principal = Principal::Anonymous;
        if let Some(policy) = &self.policy {
            let key = if req.method() == hyper::Method::GET && req.uri().path() == "/saude" {
                Key::Health
            } else if !self.control.allow(Key::Admission) {
                return response(429, json!({"erro":"Limite antes da autenticação"}));
            } else if let Some(user) = policy
                .read()
                .ok()
                .and_then(|p| p.as_ref()?.authenticate(req.headers()))
            {
                *role = match &user {
                    Principal::Admin => "admin",
                    Principal::Client(_) => "cliente",
                    Principal::Anonymous => "anonimo",
                };
                principal = user;
                Key::User(principal.clone())
            } else {
                Key::Invalid
            };
            let invalid = matches!(key, Key::Invalid);
            if !self.control.allow(key) {
                return response(429, json!({"erro":"Limite de requisições"}));
            }
            if invalid {
                return response(401, json!({"erro":"Autenticação necessária"}));
            }
            if req.method() == hyper::Method::GET && req.uri().path() == "/metricas" {
                return if principal == Principal::Admin {
                    response(200, self.control.snapshot(self.slots.available_permits()))
                } else {
                    response(403, json!({"erro":"Acesso negado"}))
                };
            }
        }
        let slots = if self.policy.is_some()
            && req.method() == hyper::Method::GET
            && req.uri().path() == "/saude"
        {
            &self.health
        } else {
            &self.slots
        };
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            return response(503, json!({"erro":"Serviço ocupado"}));
        };
        let mut request = match tokio::time::timeout(Duration::from_secs(5), parse(req)).await {
            Ok(Ok(request)) => request,
            Ok(Err(e)) => return e,
            Err(_) => return response(408, json!({"erro":"Tempo esgotado"})),
        };
        request.principal = principal;
        let handler = self.handler;
        // A vaga pertence à execução, mesmo se o cliente sair ou o prazo vencer.
        // Only the supervised read-only pilot may restart the entire process.
        // This timer survives cancellation of the HTTP future.
        let completion = self.supervised.then(|| {
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            let limit = self.timeout + Duration::from_secs(2);
            tokio::spawn(async move {
                if tokio::time::timeout(limit, rx).await.is_err() {
                    std::process::exit(75);
                }
            });
            tx
        });
        let job = tokio::task::spawn_blocking(move || {
            let _completion = completion;
            let _permit = permit;
            handler(request)
        });
        match tokio::time::timeout(self.timeout, job).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => response(500, json!({"erro":"Erro interno"})),
            Err(_) => response(504, json!({"erro":"Tempo da rota esgotado"})),
        }
    }

    async fn dispatch(
        &self,
        req: hyper::Request<Body>,
    ) -> Result<hyper::Response<Body>, Infallible> {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let start = std::time::Instant::now();
        // Never log arbitrary paths, query parameters, headers or customer ids.
        let target = match req.uri().path() {
            "/saude" => "saude",
            "/prontidao" => "prontidao",
            "/metricas" => "metricas",
            "/v1/resumos" => "resumos",
            "/v1/pedidos" => "pedidos",
            path if path.starts_with("/v1/pedidos/") => "pedido",
            _ => "outra",
        };
        let action = match *req.method() {
            hyper::Method::GET => "GET",
            hyper::Method::POST => "POST",
            _ => "outro",
        };
        let mut role = "anonimo";
        let res = self.run_logged(req, &mut role).await;
        if let Some(log) = &self.log {
            let elapsed = start.elapsed().as_micros();
            let dropped = log
                .try_send(Event {
                    timestamp: unix_ms(),
                    id,
                    status: res.status,
                    us: elapsed,
                    role,
                    action,
                    target,
                })
                .is_err();
            self.control.record(res.status, elapsed as u64, dropped);
        }
        let mut builder = hyper::Response::builder()
            .status(res.status as u16)
            .header("x-request-id", id)
            .header("x-ludas-instance", instance())
            .header("content-type", "application/json; charset=utf-8")
            .header("x-content-type-options", "nosniff")
            .header("cache-control", "no-store");
        if res.status == 401 {
            builder = builder.header("www-authenticate", "Bearer");
        }
        if matches!(res.status, 429 | 503) {
            builder = builder.header("retry-after", "1");
        }
        Ok(builder.body(Body::from(res.body.to_string())).unwrap())
    }
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM");
        tokio::select! {
            _=term.recv()=>{},
            _=tokio::signal::ctrl_c()=>{},
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

pub fn serve_private(port: i64, handler: Handler) {
    let policy = Policy::load().unwrap_or_else(|e| panic!("API privada não iniciada: {e}"));
    start(port, handler, Some(policy));
}
pub fn serve(port: i64, handler: Handler) {
    start(port, handler, None);
}
fn start(port: i64, handler: Handler, policy: Option<Policy>) {
    if policy.is_some() {
        std::panic::set_hook(Box::new(|_| {
            let _ =
                std::io::Write::write_all(&mut std::io::stderr(), b"LUDAS HTTP: falha interna\n");
        }));
    }
    let port = u16::try_from(port).expect("Porta inválida");
    let limit = match std::env::var_os("SENTINELA_HTTP_CONCURRENCY") {
        None => 32,
        Some(s) => s
            .to_str()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=128).contains(n))
            .expect("SENTINELA_HTTP_CONCURRENCY deve estar entre 1 e 128"),
    };
    let log = policy.as_ref().map(|_| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Event>(1024);
        std::thread::spawn(move || {
            use std::io::Write;
            for Event {timestamp,id, status, us, role, action, target} in rx {
                if writeln!(
                    std::io::stderr(),
                    "{}",
                    json!({"utc_ms":timestamp,"instancia":instance(),"id":id,"status":status,"duracao_us":us,"papel":role,"acao":action,"alvo":target})
                ).is_err() { LOG_ERRORS.fetch_add(1, Ordering::Relaxed); }
            }
        });
        tx
    });
    let rate = match (policy.is_some(), std::env::var_os("SENTINELA_HTTP_RPS")) {
        (true, Some(v)) => v
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|n| (1..=100000).contains(n))
            .expect("SENTINELA_HTTP_RPS deve estar entre 1 e 100000"),
        _ => 250,
    };
    let proxy_hash = std::env::var_os("LUDAS_PROXY_SHA256").map(|value| {
        let digest = value.into_string().expect("LUDAS_PROXY_SHA256 inválido");
        assert!(
            digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
            "LUDAS_PROXY_SHA256 inválido"
        );
        digest.to_ascii_lowercase()
    });
    let app = Arc::new(App {
        supervised: std::env::var_os("LUDAS_SUPERVISED_READONLY").as_deref()
            == Some(std::ffi::OsStr::new("1")),
        proxy_hash,
        health: Arc::new(Semaphore::new(2)),
        control: Control::new(rate),
        handler,
        policy: policy.map(|p| std::sync::RwLock::new(Some(p))),
        slots: Arc::new(Semaphore::new(limit)),
        timeout: Duration::from_secs(5),
        log,
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async move {
        #[cfg(unix)]
        if app.policy.is_some() {
            let mut hup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
                .expect("Não foi possível registrar SIGHUP");
            let state = app.clone();
            tokio::spawn(async move {
                while hup.recv().await.is_some() {
                    let next = tokio::task::spawn_blocking(Policy::load)
                        .await
                        .ok()
                        .and_then(Result::ok);
                    let valid = next.is_some();
                    if let Some(lock) = &state.policy {
                        *lock.write().unwrap() = next;
                    }
                    eprintln!(
                        "{}",
                        serde_json::json!({"utc_ms":unix_ms(),"instancia":instance(),"evento":"politica_recarregada","valida":valid,"acao":"SIGHUP","alvo":"politica","origem":"sinal_local"})
                    );
                }
            });
        }
        let connections = Arc::new(Semaphore::new(256));
        let server = Server::try_bind(&([127, 0, 0, 1], port).into())
            .expect("Porta indisponível")
            .http1_only(true)
            .http1_max_buf_size(32768)
            .http1_header_read_timeout(Duration::from_secs(5))
            .serve(make_service_fn(move |_| {
                let app = app.clone();
                let slot = connections.clone().try_acquire_owned();
                async move {
                    let slot = slot?;
                    Ok::<_, tokio::sync::TryAcquireError>(service_fn(move |req| {
                        let _keep = &slot;
                        let app = app.clone();
                        async move { app.dispatch(req).await }
                    }))
                }
            }));
        eprintln!("LUDAS HTTP em {}", server.local_addr());
        let (tx, rx) = tokio::sync::oneshot::channel();
        let server = server.with_graceful_shutdown(async {
            let _ = rx.await;
        });
        tokio::pin!(server);
        tokio::select! {
            result=&mut server=>result.expect("Erro no servidor HTTP"),
            _=shutdown()=>{
                let _=tx.send(());
                let _=tokio::time::timeout(Duration::from_secs(11),server).await;
            }
        }
    });
    runtime.shutdown_timeout(Duration::from_secs(1));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(handler: Handler) -> App {
        App {
            supervised: false,
            proxy_hash: None,
            health: Arc::new(Semaphore::new(2)),
            handler,
            policy: None,
            control: Control::new(250),
            slots: Arc::new(Semaphore::new(1)),
            timeout: Duration::from_secs(2),
            log: None,
        }
    }
    fn request() -> hyper::Request<Body> {
        hyper::Request::new(Body::empty())
    }

    #[tokio::test]
    async fn timeout_preserves_capacity_limit_until_work_finishes() {
        use std::sync::{Condvar, Mutex};
        static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
        let mut server = app(|_| {
            let guard = GATE.0.lock().unwrap();
            let _wait = GATE
                .1
                .wait_timeout_while(guard, Duration::from_secs(5), |release| !*release)
                .unwrap();
            response(200, Value::Null)
        });
        server.timeout = Duration::from_millis(25);
        assert_eq!(server.run(request()).await.status, 504);
        assert_eq!(server.run(request()).await.status, 503);
        *GATE.0.lock().unwrap() = true;
        GATE.1.notify_all();
        server.timeout = Duration::from_secs(2);
        let permit = tokio::time::timeout(server.timeout, server.slots.acquire())
            .await
            .unwrap()
            .unwrap();
        drop(permit);
        assert_eq!(server.run(request()).await.status, 200);
    }

    #[test]
    fn supervised_timeout_restarts_only_the_worker_process() {
        const FLAG: &str = "LUDAS_TEST_READONLY_WORKER";
        if std::env::var_os(FLAG).is_some() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let mut server = app(|_| {
                    std::thread::sleep(Duration::from_secs(5));
                    response(200, json!({}))
                });
                server.supervised = true;
                server.timeout = Duration::from_millis(50);
                assert_eq!(server.run(request()).await.status, 504);
                tokio::time::sleep(Duration::from_secs(3)).await;
            });
            panic!("Supervisão ausente");
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::supervised_timeout_restarts_only_the_worker_process",
            ])
            .env(FLAG, "1")
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(75));
    }

    #[tokio::test]
    async fn health_has_separate_capacity() {
        let mut server = app(|_| response(200, json!({})));
        server.policy = Some(std::sync::RwLock::new(None));
        let _full = server.slots.clone().acquire_owned().await.unwrap();
        let mut health = request();
        *health.uri_mut() = "/saude".parse().unwrap();
        assert_eq!(server.run(health).await.status, 200);
    }

    #[tokio::test]
    async fn body_limits_and_single_chunk_reuse() {
        let original = hyper::body::Bytes::from(vec![b'x'; 65536]);
        let body = read_body(&mut Body::from(original.clone()))
            .await
            .ok()
            .unwrap();
        assert_eq!(body.as_ptr(), original.as_ptr());
        assert_eq!(
            read_body(&mut Body::from(vec![0; 65537]))
                .await
                .unwrap_err()
                .status,
            413
        );
        for extra in [0, 1] {
            let (mut tx, mut body) = Body::channel();
            let sender = tokio::spawn(async move {
                for size in [0, 1, 1024, 0, 64511, extra] {
                    tx.send_data(vec![b'a'; size].into()).await.unwrap();
                }
            });
            let result = read_body(&mut body).await;
            sender.await.unwrap();
            if extra == 0 {
                assert_eq!(result.ok().unwrap().as_ref(), vec![b'a'; 65536]);
            } else {
                assert_eq!(result.unwrap_err().status, 413);
            }
        }
    }

    #[tokio::test]
    async fn stalled_body_releases_slot_after_timeout() {
        let server = app(|_| response(200, Value::Null));
        let (sender, body) = Body::channel();
        let slow = server.run(hyper::Request::new(body));
        tokio::pin!(slow);
        // A primeira leitura fica pendente até o prazo ou fechamento do canal.
        tokio::select! {
            biased;
            _ = &mut slow => panic!("Leitura deveria aguardar o corpo"),
            busy = server.run(request()) => assert_eq!(busy.status, 503),
        }
        assert_eq!(slow.await.status, 408);
        drop(sender);
        assert_eq!(server.run(request()).await.status, 200);
    }

    #[tokio::test]
    async fn handler_failure_is_isolated() {
        let server = app(|req| {
            if req.path == "/fail" {
                panic!("detalhes internos")
            }
            response(200, Value::Null)
        });
        let bad = hyper::Request::get("/fail").body(Body::empty()).unwrap();
        let res = server.run(bad).await;
        assert_eq!(res.status, 500);
        assert_eq!(res.body, json!({"erro":"Erro interno"}));
        assert_eq!(server.run(request()).await.status, 200);
    }
}
