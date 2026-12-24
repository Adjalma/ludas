use sentinela_quantum::compiler::native::format_source;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub fn run(args: Vec<String>) -> io::Result<()> {
    let mut check = false;
    let mut single = None;
    for arg in args {
        if arg == "--check" && !check {
            check = true;
        } else if (arg.ends_with(".ludas") || arg.ends_with(".sntl")) && single.is_none() {
            single = Some(PathBuf::from(arg));
        } else {
            return Err(io::Error::other("Use ludas fmt [--check] [arquivo.ludas]"));
        }
    }
    let project = single.is_none();
    let mut files = Vec::new();
    if let Some(path) = single {
        files.push(path);
    } else {
        let src = Path::new("src");
        if !src.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("Diretório src inválido"));
        }
        super::packages::verify(src, false)?;
        for entry in fs::read_dir(src)? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|s| s == "sntl" || s == "ludas")
            {
                files.push(path);
            }
        }
        files.sort();
    }
    let mut changes = Vec::new();
    for file in files {
        let mut record = file.as_os_str().to_owned();
        record.push(".sha256");
        let record = PathBuf::from(record);
        if record.is_symlink() || record.try_exists()? {
            if project {
                continue;
            }
            return Err(io::Error::other(
                "Dependência instalada não pode ser formatada",
            ));
        }
        let meta = file.symlink_metadata()?;
        if !meta.is_file() {
            return Err(io::Error::other(format!(
                "Arquivo inválido: {}",
                file.display()
            )));
        }
        let input = fs::read_to_string(&file)?;
        let output = format_source(&input).map_err(|e| {
            io::Error::other(format!(
                "{}:{}:{}: {}",
                file.display(),
                e.line,
                e.column,
                e.message
            ))
        })?;
        if input != output {
            changes.push((file, input, output, meta.permissions()));
        }
    }
    if check && !changes.is_empty() {
        for (path, ..) in changes {
            println!("{}", path.display());
        }
        return Err(io::Error::other("Há arquivos fora do padrão"));
    }
    for (path, old, new, permissions) in changes {
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        tmp.write_all(new.as_bytes())?;
        tmp.as_file().set_permissions(permissions)?;
        tmp.as_file().sync_all()?;
        if !path.symlink_metadata()?.is_file() || fs::read_to_string(&path)? != old {
            return Err(io::Error::other(format!(
                "Arquivo alterado: {}",
                path.display()
            )));
        }
        tmp.persist(&path)?;
        println!("{}", path.display());
    }
    Ok(())
}
