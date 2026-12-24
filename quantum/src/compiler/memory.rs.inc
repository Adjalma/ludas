// Compartilhado pela CLI e pelos executáveis gerados. Não há consulta a
// /proc nem processo auxiliar quando o usuário não configurou um teto.
mod sentinela_memory {
    pub const PRLIMIT: &str = "/usr/bin/prlimit";

    fn current() -> Result<(u64, u64), String> {
        let limits = std::fs::read_to_string("/proc/self/limits")
            .map_err(|e| format!("Falha ao consultar /proc/self/limits: {e}"))?;
        let mut fields = limits.lines()
            .find_map(|line| line.strip_prefix("Max address space "))
            .ok_or("Limite de espaço virtual ausente")?
            .split_ascii_whitespace();
        let mut next = || match fields.next() {
            Some("unlimited") => Ok(u64::MAX),
            Some(value) => value.parse().map_err(|_| "Limite de espaço virtual inválido"),
            None => Err("Limite de espaço virtual incompleto"),
        };
        Ok((next()?, next()?))
    }

    pub fn plan() -> Result<Option<u64>, String> {
        let mut requested = u64::MAX;
        for key in ["LUDAS_MEMORY_MIB", "SENTINELA_MEMORY_MIB"] {
            if let Some(value) = std::env::var_os(key) {
                let mib = value.to_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|n| (16..=1048576).contains(n))
                    .ok_or_else(|| format!("{key} requer de 16 a 1048576 MiB"))?;
                requested = requested.min(mib * 1048576);
            }
        }
        if requested == u64::MAX {
            return Ok(None);
        }
        if !cfg!(target_os = "linux") {
            return Err("LUDAS_MEMORY_MIB requer Linux".into());
        }
        let (soft, hard) = current()?;
        let target = requested.min(soft).min(hard);
        Ok((soft != target || hard != target).then_some(target))
    }

    fn apply() -> Result<(), String> {
        let Some(bytes) = plan()? else { return Ok(()) };
        let status = std::process::Command::new(PRLIMIT)
            .env_clear()
            .args(["--pid", &std::process::id().to_string(), &format!("--as={bytes}")])
            .status()
            .map_err(|e| format!("{PRLIMIT}: {e}"))?;
        if !status.success() || current()? != (bytes, bytes) {
            return Err("Não foi possível confirmar o limite de espaço virtual".into());
        }
        Ok(())
    }

    pub fn start() {
        if let Err(error) = apply() {
            eprintln!("LUDAS: {error}");
            std::process::exit(1);
        }
    }
}
