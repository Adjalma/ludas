#[allow(dead_code)]
mod memory {
    include!("../compiler/memory.rs.inc");
    pub(super) use sentinela_memory::{plan, PRLIMIT};
}
mod project;
use sentinela_quantum::prelude::*;
use std::{collections::BTreeMap, env, fs, process::ExitCode};
fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let usage =
        "Projeto: ludas new PASTA [--api] | check | fmt [--check] [arquivo.ludas] | test | run [-- argumentos...] | build -o app | debug -o app [--sources] | pkg add arquivo.ludas | pkg check [--offline] | pkg plan DIRETÓRIO | pkg resolve DIRETÓRIO | pkg lock | pkg restore [--dry-run] | pkg list\nUso: ludas simulate N < circuito.ludas, ludas demo [10110101] [--json], ludas check arquivo.ludas, ludas run arquivo.ludas [--shots N | -- argumentos...] ou ludas build arquivo.ludas -o executável";
    let action = args.next();
    match action.as_deref() {
        Some("fmt") => return project::format::run(args.collect()).map_err(|e| e.to_string()),
        Some("pkg") => return project::packages::run(args.collect()),
        Some("new") => {
            let folder = args.next().ok_or(usage)?;
            let api = match args.next().as_deref() {
                None => false,
                Some("--api") => true,
                _ => return Err(usage.into()),
            };
            if args.next().is_some() {
                return Err(usage.into());
            }
            return project::create(&folder, api);
        }
        Some("test") if args.len() == 0 => return project::test(),
        Some("simulate") => {
            use sentinela_quantum::playground;
            use std::io::Read;
            let shots = args
                .next()
                .and_then(|v| v.parse::<usize>().ok())
                .ok_or(usage)?;
            if args.next().is_some() {
                return Err(usage.into());
            }
            let mut source = String::new();
            std::io::stdin()
                .take((playground::MAX_BYTES + 1) as u64)
                .read_to_string(&mut source)
                .map_err(|_| "Entrada inválida ou longa demais")?;
            match playground::simulate(&source, shots) {
                Ok(value) => println!("{value}"),
                Err(error) => return Err(error.to_string()),
            }
            return Ok(());
        }
        Some("demo") => {
            let bits = args.next().unwrap_or_else(|| "10110101".into());
            let json = match args.next().as_deref() {
                None => false,
                Some("--json") => true,
                _ => return Err(usage.into()),
            };
            if args.next().is_some() {
                return Err(usage.into());
            }
            let demo = sentinela_quantum::demo::simulate(&bits)?;
            if json {
                println!("{demo}");
            } else {
                println!("LUDAS  ·  Do bit ao qubit. Uma só linguagem.");
                println!("Bernstein–Vazirani  |  Simulação local em CPU");
                println!("8 qubits  ·  256 possibilidades  ·  1 consulta ao oráculo de fase");
                println!("Máscara configurada  {bits}");
                println!(
                    "Resultado medido     {}",
                    demo["result"].as_str().unwrap_or_default()
                );
            }
            return Ok(());
        }
        Some("--version") => {
            println!("LUDAS {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help") => {
            println!("{usage}");
            return Ok(());
        }
        Some("run" | "debug" | "build" | "check") => (),
        _ => return Err(usage.into()),
    }
    let mut args = args.peekable();
    let path = match args.peek().map(String::as_str) {
        None | Some("--" | "-o" | "--shots") => project::entry()?.to_owned(),
        _ => args.next().ok_or(usage)?,
    };
    let source = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let check = action.as_deref() == Some("check");
    let debug = action.as_deref() == Some("debug");
    let build = debug || action.as_deref() == Some("build");
    if !sentinela_quantum::compiler::is_quantum(&source) {
        if !build && !check && args.peek().map(String::as_str) == Some("--") {
            return native(
                &path,
                source,
                None,
                false,
                false,
                false,
                &args.skip(1).collect::<Vec<_>>(),
            );
        }
        let (output, sources) = match (
            build,
            args.next().as_deref(),
            args.next(),
            args.next().as_deref(),
        ) {
            (true, Some("-o"), Some(name), None) => (Some(name), false),
            (true, Some("-o"), Some(name), Some("--sources")) if debug && args.next().is_none() => {
                (Some(name), true)
            }
            (false, None, None, None) => (None, false),
            _ => return Err(usage.into()),
        };
        return native(&path, source, output.as_deref(), check, debug, sources, &[]);
    }
    if build {
        return Err("Use run para circuitos quânticos".into());
    }
    if check && args.len() != 0 {
        return Err(usage.into());
    }
    let shots = match args.next().as_deref() {
        None => 1,
        Some("--shots") => args
            .next()
            .and_then(|s| s.parse().ok())
            .filter(|n| (1..=1_000_000).contains(n))
            .ok_or("Use de 1 a 1000000 medições")?,
        _ => return Err(usage.into()),
    };
    if args.next().is_some() {
        return Err(usage.into());
    }
    let program = QuantumCompiler::new(&source)
        .program()
        .map_err(|e| format!("{path}:{}:{}: {}", e.line, e.column, e.message))?;
    if check {
        println!("Verificação concluída");
        return Ok(());
    }
    let counts = StateVectorSimulator.run_shots(&program.circuit, shots)?;
    for (basis, count) in BTreeMap::from_iter(counts) {
        let lines = program.render(&basis).map_err(|e| e.message)?;
        if shots > 1 || lines.is_empty() {
            println!("{basis}: {count}")
        }
        for line in lines {
            println!("{line}")
        }
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn native(
    path: &str,
    source: String,
    output: Option<&str>,
    check: bool,
    debug: bool,
    sources: bool,
    arguments: &[String],
) -> Result<(), String> {
    use std::{path::Path, process::Command};
    let entry = Path::new(path).canonicalize().map_err(|e| e.to_string())?;
    if let Some(dir) = entry.parent().filter(|dir| dir.ends_with("src")) {
        project::packages::verify(dir, false).map_err(|e| format!("Dependências: {e}"))?;
    }
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let retained = if sources {
        let parent = Path::new(output.ok_or("Falta destino")?)
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut builder = tempfile::Builder::new();
        builder.prefix(".ludas-debug-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        Some(
            builder
                .tempdir_in(parent.canonicalize().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let generated = retained.as_ref().unwrap_or(&tmp).path();
    let src = generated.join("program.rs");
    let exe = tmp.path().join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let project = sentinela_quantum::compiler::native::project::Project::prepare(
        Path::new(path),
        source,
        generated,
    )?;
    if sources {
        let data = serde_json::to_vec_pretty(&project.debug_map()).map_err(|e| e.to_string())?;
        fs::write(generated.join("mapa.json"), data).map_err(|e| e.to_string())?;
    }
    let mut compiler = Command::new("rustc");
    match std::env::var_os("LUDAS_CPU") {
        None => {}
        Some(cpu) if cpu == "portable" => {}
        Some(cpu) if cpu == "native" => {
            compiler.args(["-C", "target-cpu=native"]);
        }
        _ => return Err("LUDAS_CPU requer portable ou native".into()),
    }
    if cfg!(target_os = "linux") && project.uses_matmul() {
        project::link_cuda(&mut compiler, tmp.path())?;
    }
    match (project.uses_http(), project.uses_pg()) {
        (true, true) => project::link_web_pg(&mut compiler)?,
        (true, false) => project::link_runtime(&mut compiler, "web")?,
        (false, true) => project::link_runtime(&mut compiler, "pg")?,
        (false, false) => {}
    }
    if project.uses_stdlib() {
        project::link_runtime(&mut compiler, "stdlib")?;
    }
    if project.uses_frames() {
        project::link_runtime(&mut compiler, "frames")?;
    }
    if project.uses_sqlite() {
        project::link_runtime(&mut compiler, "sqlite")?;
    }
    let status = compiler
        .args([
            "--edition=2021",
            "--error-format=json",
            if check {
                "--emit=metadata"
            } else {
                "--emit=link"
            },
            if debug { "-g" } else { "-O" },
            "-C",
            "overflow-checks=yes",
            "-A",
            "unused_parens",
            "--forbid",
            "unsafe_code",
        ])
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .map_err(|e| format!("rustc: {e}"))?;
    if !status.status.success() {
        return Err(project.diagnostics(&status.stderr));
    }
    if check {
        println!("Verificação concluída");
        return Ok(());
    }
    if let Some(dest) = output {
        let dest = Path::new(dest);
        let dir = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        fs::copy(&exe, file.path()).map_err(|e| e.to_string())?;
        file.persist_noclobber(dest)
            .map_err(|e| format!("{}: {e}", dest.display()))?;
        if let Some(dir) = retained {
            println!("{}", dir.keep().display());
        }
    } else {
        let mut run = match memory::plan()? {
            None => Command::new(exe),
            Some(bytes) => {
                let mut cmd = Command::new(memory::PRLIMIT);
                cmd.arg(format!("--as={bytes}")).arg("--").arg(exe);
                cmd
            }
        };
        let result = run.args(arguments).status().map_err(|e| e.to_string())?;
        if !result.success() {
            return Err(format!("Execução falhou ({result})"));
        }
    }
    Ok(())
}
