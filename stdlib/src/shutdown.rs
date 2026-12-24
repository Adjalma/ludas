//! Sinais optativos para processos de linha de comando.
use super::Result;
use std::fs::File;
use std::io::{self, Read};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, OnceLock,
};

static REQUESTED: OnceLock<Result<Arc<AtomicBool>>> = OnceLock::new();

#[cfg(unix)]
fn install() -> Result<Arc<AtomicBool>> {
    use signal_hook::{
        consts::{SIGINT, SIGTERM},
        flag, low_level,
    };
    let requested = Arc::new(AtomicBool::new(false));
    let first = flag::register(SIGINT, requested.clone()).map_err(|e| e.to_string())?;
    if let Err(e) = flag::register(SIGTERM, requested.clone()) {
        low_level::unregister(first);
        return Err(e.to_string());
    }
    Ok(requested)
}

#[cfg(not(unix))]
fn install() -> Result<Arc<AtomicBool>> {
    Err("Monitoramento de sinais requer Unix".into())
}

pub fn watch_shutdown() -> Result<()> {
    REQUESTED
        .get_or_init(install)
        .as_ref()
        .map(|_| ())
        .map_err(Clone::clone)
}

pub fn shutdown_requested() -> bool {
    matches!(REQUESTED.get(), Some(Ok(flag)) if flag.load(Ordering::Acquire))
}

pub struct Interruptible {
    file: File,
    #[cfg(unix)]
    pipe: bool,
}

#[cfg(unix)]
pub fn interruptible_file(path: &str) -> Result<Interruptible> {
    use rustix::fs::OFlags;
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    watch_shutdown()?;
    let file = File::options()
        .read(true)
        .custom_flags(OFlags::NONBLOCK.bits() as i32)
        .open(path)
        .map_err(|e| format!("CSV {path}: {e}"))?;
    let kind = file.metadata().map_err(|e| e.to_string())?.file_type();
    if !kind.is_file() && !kind.is_fifo() {
        return Err("CSV exige arquivo regular ou FIFO".into());
    }
    Ok(Interruptible {
        file,
        pipe: kind.is_fifo(),
    })
}

#[cfg(not(unix))]
pub fn interruptible_file(_: &str) -> Result<Interruptible> {
    Err("Leitura interrompível requer Unix".into())
}

impl Read for Interruptible {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if shutdown_requested() {
                // BufRead repete automaticamente erros do tipo Interrupted.
                return Err(io::Error::other("Importação cancelada"));
            }
            #[cfg(unix)]
            if self.pipe {
                use rustix::event::{poll, PollFd, PollFlags, Timespec};
                let mut fds = [PollFd::new(&self.file, PollFlags::IN)];
                let limit = Timespec {
                    tv_sec: 0,
                    tv_nsec: 50_000_000,
                };
                match poll(&mut fds, Some(&limit)) {
                    Ok(0) | Err(rustix::io::Errno::INTR) => continue,
                    Err(e) => return Err(e.into()),
                    Ok(_) => {}
                }
            }
            match self.file.read(buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue
                }
                result => return result,
            }
        }
    }
}
