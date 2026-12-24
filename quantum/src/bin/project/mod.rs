//! Convenções de diretório para projetos nativos.
use std::{fs, io::Write, path::Path};

pub mod format;
pub mod packages;
const ENTRY: &str = "src/main.ludas";
const LEGACY: &str = "src/main.sntl";

pub fn entry() -> Result<&'static str, String> {
    let exists = |p: &str| Path::new(p).try_exists().map_err(|e| e.to_string());
    match (exists(ENTRY)?, exists(LEGACY)?) {
        (true, true) => Err("Entradas ambíguas: indique src/main.ludas ou src/main.sntl".into()),
        (_, true) => Ok(LEGACY),
        _ => Ok(ENTRY),
    }
}

fn is_ludas() -> bool {
    std::env::args_os()
        .next()
        .and_then(|p| Path::new(&p).file_stem().map(|s| s.to_owned()))
        .is_some_and(|s| s == "ludas")
}

pub fn create(folder: &str, api: bool) -> Result<(), String> {
    let root = Path::new(folder);
    fs::create_dir(root).map_err(|e| format!("Não foi possível criar {folder}: {e}"))?;
    fs::create_dir(root.join("src")).map_err(|e| e.to_string())?;
    let files = if api {
        [
            (
                ENTRY,
                include_str!("../../../../projetos/api/src/main.sntl"),
            ),
            (
                "src/rotas.sntl",
                include_str!("../../../../projetos/api/src/rotas.sntl"),
            ),
            (
                "src/rotas_test.sntl",
                include_str!("../../../../projetos/api/src/rotas_test.sntl"),
            ),
            (".gitignore", "/app\n"),
        ]
    } else {
        [
            (ENTRY, include_str!("main.sntl")),
            ("src/calculo.sntl", include_str!("calculo.sntl")),
            ("src/calculo_test.sntl", include_str!("calculo_test.sntl")),
            (".gitignore", "/app\n"),
        ]
    };
    for (name, body) in files {
        let name = if is_ludas() {
            name.replace(".sntl", ".ludas")
        } else {
            name.replace(".ludas", ".sntl")
        };
        fs::File::create_new(root.join(&name))
            .and_then(|mut f| f.write_all(body.as_bytes()))
            .map_err(|e| format!("{name}: {e}"))?;
    }
    println!(
        "Projeto criado em {folder}. Na pasta do projeto, use ludas check, ludas test e ludas run."
    );
    Ok(())
}

pub fn test() -> Result<(), String> {
    let mut tests = Vec::new();
    for entry in fs::read_dir("src").map_err(|e| format!("Pasta src: {e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().map_err(|e| e.to_string())?.is_file()
            && ["_test.ludas", "_test.sntl"]
                .iter()
                .any(|ext| entry.file_name().to_string_lossy().ends_with(ext))
        {
            tests.push(entry.path());
        }
    }
    if tests.is_empty() {
        return Err("Nenhum teste em src/*_test.ludas ou src/*_test.sntl".into());
    }
    tests.sort();
    let mut failed = 0;
    for file in &tests {
        let path = file.to_str().ok_or("Nome de teste inválido")?;
        let result = fs::read_to_string(file)
            .map_err(|e| e.to_string())
            .and_then(|src| super::native(path, src, None, false, false, false, &[]));
        match result {
            Ok(()) => println!("OK  {path}"),
            Err(e) => {
                failed += 1;
                eprintln!("FALHA  {path}\n{e}");
            }
        }
    }
    println!(
        "{} de {} arquivos de teste aprovados",
        tests.len() - failed,
        tests.len()
    );
    if failed > 0 {
        return Err("Há testes com falha".into());
    }
    Ok(())
}

pub fn link_runtime(compiler: &mut std::process::Command, component: &str) -> Result<(), String> {
    link_components(compiler, component, None)
}

// Uma única resolução do Cargo compartilha Tokio entre HTTP e PostgreSQL.
pub fn link_web_pg(compiler: &mut std::process::Command) -> Result<(), String> {
    link_components(compiler, "web", Some("sentinela-pg"))
}

fn link_components(
    compiler: &mut std::process::Command,
    component: &str,
    feature: Option<&str>,
) -> Result<(), String> {
    // Installed distributions keep their own runtime sources beside the CLI.
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let sdk = executable.parent().ok_or("Missing CLI directory")?.join("sdk");
    let root = if sdk.join("SHA256SUMS").is_file() {
        sdk.join(component)
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(component)
    };
    let name = format!("sentinela_{component}");
    let mut dir = root.join("target");
    let mut cargo = std::process::Command::new("cargo");
    let mut libraries = vec![(name.clone(), None)];
    cargo.current_dir(&root).arg("build");
    if let Some(dep) = feature {
        // O Cargo publica a biblioteca raiz com nome fixo. Isole as variantes
        // para que uma compilação HTTP concorrente não substitua a de HTTP+PG.
        dir.push(dep);
        cargo.args(["--features", dep]);
        libraries.push((dep.replace('-', "_"), None));
    }
    let status = cargo
        .args([
            "--lib",
            "--message-format=json-render-diagnostics",
            "--quiet",
            "--release",
            "--locked",
            "--target-dir",
        ])
        .arg(&dir)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("Biblioteca {component} em {}: {e}", root.display()))?;
    if !status.status.success() {
        return Err(format!("Falha ao construir {name}"));
    }

    let mut dirs = std::collections::BTreeSet::new();

    for line in status
        .stdout
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
    {
        let event: serde_json::Value = serde_json::from_slice(line).map_err(|e| e.to_string())?;
        if event["reason"] != "compiler-artifact" {
            continue;
        }
        for file in event["filenames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            // As macros procedurais podem ter diretórios próprios na saída do Cargo.
            let proc_macro = event["target"]["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "proc-macro"));
            if !file.ends_with(".rlib") && !proc_macro {
                continue;
            }
            if let Some((_, library)) = libraries
                .iter_mut()
                .find(|(n, _)| event["target"]["name"].as_str() == Some(n.as_str()))
            {
                *library = Some(file.to_owned());
            }
            if let Some(dir) = Path::new(file).parent() {
                dirs.insert(dir.to_owned());
            }
        }
    }
    for (name, library) in libraries {
        compiler.arg("--extern").arg(format!(
            "{name}={}",
            library.ok_or_else(|| format!("Biblioteca {name} ausente"))?
        ));
    }
    for dir in dirs {
        compiler
            .arg("-L")
            .arg(format!("dependency={}", dir.display()));
    }
    Ok(())
}

pub fn link_cuda(
    compiler: &mut std::process::Command,
    tmp: &std::path::Path,
) -> Result<(), String> {
    let source = tmp.join("cuda.rs");
    let library = tmp.join("libsentinela_cuda.rlib");
    std::fs::write(&source, include_str!("../../compiler/cuda.rs")).map_err(|e| e.to_string())?;
    let status = std::process::Command::new("rustc")
        .args([
            "--edition=2021",
            "--crate-name=sentinela_cuda",
            "--crate-type=rlib",
            "-O",
        ])
        .arg(source)
        .arg("-o")
        .arg(&library)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("Falha ao compilar suporte opcional a CUDA".into());
    }
    compiler
        .args(["--cfg", "sentinela_cuda", "--extern"])
        .arg(format!("sentinela_cuda={}", library.display()));
    Ok(())
}
