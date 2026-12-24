//! Instalação local de módulos de arquivo único. Nenhum script de instalação.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn module(path: &Path) -> io::Result<&str> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if path.extension().is_none_or(|x| x != "sntl" && x != "ludas")
        || !stem.starts_with(|c: char| c.is_ascii_alphabetic())
        || !stem.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || stem == "main"
        || stem.ends_with("_test")
    {
        return Err(io::Error::other("Nome de módulo inválido"));
    }
    Ok(stem)
}

fn version(source: &str) -> io::Result<&str> {
    let v = source
        .lines()
        .next()
        .and_then(|s| s.strip_prefix("// version: "))
        .unwrap_or("");
    if v.split('.').count() != 3
        || v.split('.')
            .any(|s| s.parse::<u64>().map_or(true, |n| n.to_string() != s))
    {
        return Err(io::Error::other(
            "Use // version: X.Y.Z na primeira linha do módulo",
        ));
    }
    Ok(v)
}

fn install(path: &Path, pin: Option<&str>) -> io::Result<()> {
    directory("src")?;
    if config_hash(Path::new("."))?.is_some() {
        return Err(io::Error::other(
            "Declare a dependência no manifesto e use pkg resolve",
        ));
    }
    let name = module(path)?;
    let ext = local_ext(Path::new("src"), name, layout(Path::new("."))?.ext)?;
    let data = regular_text(path)?;
    if let Some(v) = pin {
        if version(&data)? != v {
            return Err(io::Error::other("Versão diferente da solicitada"));
        }
    }
    let hash = digest(data.as_bytes());
    let mut source = tempfile::NamedTempFile::new_in("src")?;
    source.write_all(data.as_bytes())?;
    let mut lock = tempfile::NamedTempFile::new_in("src")?;
    writeln!(lock, "{hash}")?;
    if let Some(v) = pin {
        writeln!(lock, "{v}")?;
    }
    let lockpath = format!("src/{name}.{ext}.sha256");
    lock.persist_noclobber(&lockpath)?;
    if let Err(e) = source.persist_noclobber(format!("src/{name}.{ext}")) {
        fs::remove_file(lockpath)?;
        return Err(e.error);
    }
    println!("{name} {hash}");
    Ok(())
}

fn installed(dir: &Path) -> io::Result<BTreeMap<String, Pin>> {
    let mut entries = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if !is_record(&path) {
            continue;
        }
        let src = path.with_extension("");
        let name = module(&src)?;
        local_ext(dir, name, "ludas")?;
        if !src.symlink_metadata()?.is_file() || !path.symlink_metadata()?.is_file() {
            return Err(io::Error::other("Pacote ou registro inválido"));
        }
        let contents = regular_text(&src)?;
        let record = regular_text(&path)?;
        let mut lines = record.lines();
        let expected = lines.next().unwrap_or("");
        let pin = lines.next();
        if lines.next().is_some()
            || digest(contents.as_bytes()) != expected
            || pin.is_some_and(|v| version(&contents).ok() != Some(v))
        {
            return Err(io::Error::other(format!("Pacote alterado: {name}")));
        }
        entries.insert(
            name.to_owned(),
            Pin {
                version: pin.map(String::from),
                sha256: expected.into(),
            },
        );
    }
    Ok(entries)
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    match args.as_slice() {
        [op, file] if op == "add" => install(Path::new(file), None),
        [op, file, flag, v] if op == "add" && flag == "--version" => {
            install(Path::new(file), Some(v))
        }
        [op, root] if op == "resolve" || op == "plan" => resolve(Path::new(root), op == "plan"),
        [op] if op == "lock" => freeze(),
        [op] if op == "restore" => restore(false),
        [op, flag] if op == "restore" && flag == "--dry-run" => restore(true),
        [op] if op == "list" => list(),
        [op, flag] if op == "check" && flag == "--offline" => {
            verify(Path::new("src"), false).and_then(|_| restore(true))
        }
        [op] if op == "check" => verify(Path::new("src"), true),
        _ => {
            return Err(
                "Use ludas pkg add arquivo.ludas [--version X.Y.Z] ou ludas pkg check [--offline]|lock|restore [--dry-run]|list ou ludas pkg plan|resolve DIRETÓRIO"
                    .into(),
            )
        }
    }
    .map_err(|e| e.to_string())
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pin {
    version: Option<String>,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    manifest_sha256: Option<String>,
    #[serde(deserialize_with = "unique_map")]
    packages: BTreeMap<String, Pin>,
}
// Resolve o par inteiro para nunca ignorar um lock de outra geração.
struct Layout {
    config: PathBuf,
    lock: PathBuf,
    ext: &'static str,
}

fn exists(file: &Path) -> io::Result<bool> {
    match file.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn layout(dir: &Path) -> io::Result<Layout> {
    let files = |prefix: &str, ext| Layout {
        config: dir.join(format!("{prefix}.json")),
        lock: dir.join(format!("{prefix}.lock")),
        ext,
    };
    let current = files("ludas", "ludas");
    let old = files("sentinela", "sntl");
    let present = |l: &Layout| -> io::Result<bool> { Ok(exists(&l.config)? || exists(&l.lock)?) };
    match (present(&current)?, present(&old)?) {
        (true, true) => Err(io::Error::other(
            "Metadados ambíguos: não misture ludas.json/ludas.lock e sentinela.json/sentinela.lock",
        )),
        (true, false) => Ok(current),
        (false, true) => Ok(old),
        _ if super::is_ludas() => Ok(current),
        _ => Ok(old),
    }
}

fn is_record(path: &Path) -> bool {
    let name = path.to_string_lossy();
    name.ends_with(".ludas.sha256") || name.ends_with(".sntl.sha256")
}

// Um módulo só pode ter uma extensão, mesmo durante uma restauração parcial.
fn local_ext(dir: &Path, name: &str, default: &'static str) -> io::Result<&'static str> {
    let present = |ext: &str| -> io::Result<bool> {
        Ok(exists(&dir.join(format!("{name}.{ext}")))?
            || exists(&dir.join(format!("{name}.{ext}.sha256")))?)
    };
    match (present("ludas")?, present("sntl")?) {
        (true, true) => Err(io::Error::other(format!("Módulo ambíguo: {name}"))),
        (true, false) => Ok("ludas"),
        (false, true) => Ok("sntl"),
        _ => Ok(default),
    }
}

const CACHE: &str = "vendor";

fn regular(path: &Path) -> io::Result<Vec<u8>> {
    if !path.symlink_metadata()?.is_file() {
        return Err(io::Error::other(format!(
            "Arquivo inválido: {}",
            path.display()
        )));
    }
    // Também limita o que é lido se o arquivo crescer após a consulta.
    const LIMIT: u64 = 16 * 1024 * 1024;
    let f = fs::File::open(path)?;
    let too_big = || {
        io::Error::other(format!(
            "Arquivo de pacote acima de 16 MiB: {}",
            path.display()
        ))
    };
    if f.metadata()?.len() > LIMIT {
        return Err(too_big());
    }
    let mut data = Vec::new();
    f.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err(too_big());
    }
    Ok(data)
}

fn regular_text(path: &Path) -> io::Result<String> {
    String::from_utf8(regular(path)?).map_err(io::Error::other)
}

fn manifest(path: &Path) -> io::Result<Manifest> {
    let lock = read_lock(path)?;
    if config_hash(path.parent().unwrap_or(Path::new(".")))? != lock.manifest_sha256 {
        return Err(io::Error::other("Manifesto alterado. Execute pkg resolve"));
    }
    Ok(lock)
}

fn read_lock(path: &Path) -> io::Result<Manifest> {
    let data = regular(path)?;
    let lock: Manifest = serde_json::from_slice(&data)?;
    if lock.format != 1 {
        return Err(io::Error::other("Formato de manifesto incompatível"));
    }
    for (name, pin) in &lock.packages {
        if module(Path::new(&format!("{name}.sntl")))? != name
            || pin.sha256.len() != 64
            || !pin.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(io::Error::other("Entrada inválida no manifesto"));
        }
        if let Some(v) = &pin.version {
            if version(&format!("// version: {v}"))? != v {
                return Err(io::Error::other("Versão inválida no manifesto"));
            }
        }
    }
    Ok(lock)
}

pub fn verify(dir: &Path, verbose: bool) -> io::Result<()> {
    let entries = installed(dir)?;
    let path = layout(dir.parent().unwrap_or(Path::new(".")))?.lock;
    match path.symlink_metadata() {
        Ok(_) => {
            if manifest(&path)?.packages != entries {
                return Err(io::Error::other("Dependências divergem do lock"));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if config_hash(path.parent().unwrap_or(Path::new(".")))?.is_some() {
                return Err(io::Error::other("Falta o lock. Execute pkg resolve"));
            }
        }
        Err(e) => return Err(e),
    }
    if verbose {
        for (name, pin) in &entries {
            println!("OK {name} {}", pin.version.as_deref().unwrap_or("local"));
        }
        println!("{} pacote(s)", entries.len());
    }
    Ok(())
}

fn list() -> io::Result<()> {
    for (name, pin) in manifest(&layout(Path::new("."))?.lock)?.packages {
        println!(
            "{name} {} {}",
            pin.version.as_deref().unwrap_or("local"),
            pin.sha256
        );
    }
    Ok(())
}

fn directory(path: &str) -> io::Result<()> {
    if !Path::new(path).symlink_metadata()?.is_dir() {
        return Err(io::Error::other(format!("Diretório inválido: {path}")));
    }
    Ok(())
}

fn cache_file(pin: &Pin) -> std::path::PathBuf {
    Path::new(CACHE).join(format!("{}.sntl", pin.sha256))
}

fn freeze() -> io::Result<()> {
    directory("src")?;
    if config_hash(Path::new("."))?.is_some() {
        return Err(io::Error::other("Projeto com manifesto. Use pkg resolve"));
    }
    let packages = installed(Path::new("src"))?;
    save_lock(packages, None, |name, _| {
        catalog_source(Path::new("src"), name)
    })
}

fn save_lock(
    packages: BTreeMap<String, Pin>,
    manifest_sha256: Option<String>,
    source: impl Fn(&str, &Pin) -> io::Result<std::path::PathBuf>,
) -> io::Result<()> {
    let files = layout(Path::new("."))?;
    fs::create_dir_all(CACHE)?;
    directory(CACHE)?;
    for (name, pin) in &packages {
        let target = cache_file(pin);
        if target.try_exists()? {
            if digest(&regular(&target)?) != pin.sha256 {
                return Err(io::Error::other(format!("Cache alterado: {name}")));
            }
            continue;
        }
        let data = regular(&source(name, pin)?)?;
        if digest(&data) != pin.sha256 {
            return Err(io::Error::other("Pacote alterado durante leitura"));
        }
        let mut tmp = tempfile::NamedTempFile::new_in(CACHE)?;
        tmp.write_all(&data)?;
        tmp.persist_noclobber(target)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(".")?;
    serde_json::to_writer_pretty(
        &mut tmp,
        &Manifest {
            format: 1,
            manifest_sha256,
            packages,
        },
    )?;
    writeln!(tmp)?;
    tmp.persist(files.lock)?;
    list()
}

fn restore(preview: bool) -> io::Result<()> {
    let files = layout(Path::new("."))?;
    let lock = manifest(&files.lock)?;
    directory("src")?;
    directory(CACHE)?;
    let src = Path::new("src");
    for item in fs::read_dir(src)? {
        let path = item?.path();
        if !is_record(&path) {
            continue;
        }
        let source = path.with_extension("");
        let name = module(&source)?;
        if !lock.packages.contains_key(name) {
            return Err(io::Error::other(format!("Conflito local: {name}")));
        }
    }
    let mut pending = Vec::new();
    let mut missing = Vec::new();
    for (name, pin) in &lock.packages {
        let ext = local_ext(src, name, files.ext)?;
        let data = regular(&cache_file(pin))?;
        let contents = std::str::from_utf8(&data).map_err(io::Error::other)?;
        if digest(&data) != pin.sha256
            || pin
                .version
                .as_deref()
                .is_some_and(|v| version(contents).ok() != Some(v))
        {
            return Err(io::Error::other(format!("Cache inválido: {name}")));
        }
        let mut record = format!("{}\n", pin.sha256);
        if let Some(v) = &pin.version {
            record.push_str(&format!("{v}\n"));
        }
        for (suffix, bytes) in [
            (ext.to_owned(), data),
            (format!("{ext}.sha256"), record.into_bytes()),
        ] {
            let dest = src.join(format!("{name}.{suffix}"));
            if dest.is_symlink() || dest.try_exists()? {
                if regular(&dest)? != bytes {
                    return Err(io::Error::other(format!("Conflito local: {name}")));
                }
            } else if preview {
                missing.push(dest);
            } else {
                let mut tmp = tempfile::NamedTempFile::new_in(src)?;
                tmp.write_all(&bytes)?;
                pending.push((tmp, dest));
            }
        }
    }
    if preview {
        for dest in &missing {
            println!("+ {}", dest.display());
        }
        println!("{} arquivo(s) a restaurar", missing.len());
        return Ok(());
    }
    // Valida todos os arquivos antes da primeira publicação.
    for (tmp, dest) in pending {
        tmp.persist_noclobber(dest)?;
    }
    verify(src, true)
}

fn config_hash(dir: &Path) -> io::Result<Option<String>> {
    let path = layout(dir)?.config;
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Ok(Some(digest(&regular(&path)?))),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirements {
    format: u32,
    #[serde(deserialize_with = "unique_map")]
    dependencies: BTreeMap<String, String>,
}

fn read_requirements(bytes: &[u8]) -> io::Result<Requirements> {
    let req: Requirements = serde_json::from_slice(bytes)?;
    if req.format != 1 {
        return Err(io::Error::other("Formato de manifesto incompatível"));
    }
    for (name, v) in &req.dependencies {
        if module(Path::new(&format!("{name}.sntl")))? != name
            || version(&format!("// version: {v}"))? != v
        {
            return Err(io::Error::other("Dependência inválida"));
        }
    }
    Ok(req)
}

fn resolve(root: &Path, preview: bool) -> io::Result<()> {
    let files = layout(Path::new("."))?;
    let config = regular(&files.config)?;
    let req = read_requirements(&config)?;
    let mut packages = BTreeMap::new();
    walk(root, req, &mut Vec::new(), &mut packages)?;
    let path = &files.lock;
    let mut previous = match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
        _ => read_lock(path)?.packages,
    };
    for (name, pin) in &packages {
        let version = pin.version.as_deref().unwrap();
        match previous.remove(name) {
            Some(old) if old == *pin => {}
            Some(old) if old.version == pin.version => {
                return Err(io::Error::other(format!(
                    "Conteúdo alterado para {name} {version}. SHA-256 anterior {}, atual {}",
                    old.sha256, pin.sha256
                )));
            }
            Some(old) if preview => println!(
                "~ {name} {} -> {version} {}",
                old.version.as_deref().unwrap_or("local"),
                pin.sha256
            ),
            None if preview => println!("+ {name} {version} {}", pin.sha256),
            _ => {}
        }
    }
    if preview {
        for (name, old) in previous {
            println!("- {name} {}", old.version.as_deref().unwrap_or("local"));
        }
        return Ok(());
    }
    save_lock(packages, Some(digest(&config)), |name, pin| {
        catalog_source(&root.join(name).join(pin.version.as_deref().unwrap()), name)
    })
}

fn catalog_source(dir: &Path, name: &str) -> io::Result<std::path::PathBuf> {
    let current = dir.join(format!("{name}.ludas"));
    let legacy = dir.join(format!("{name}.sntl"));
    if current.is_symlink() || current.try_exists()? {
        if legacy.is_symlink() || legacy.try_exists()? {
            return Err(io::Error::other(format!("Pacote ambíguo: {name}")));
        }
        return Ok(current);
    }
    Ok(legacy)
}

fn walk(
    root: &Path,
    req: Requirements,
    stack: &mut Vec<String>,
    packages: &mut BTreeMap<String, Pin>,
) -> io::Result<()> {
    for (name, v) in req.dependencies {
        if stack.contains(&name) {
            return Err(io::Error::other(format!(
                "Ciclo de dependências em {name}: {} -> {name}",
                stack.join(" -> ")
            )));
        }
        if let Some(pin) = packages.get(&name) {
            if pin.version.as_deref() != Some(&v) {
                return Err(io::Error::other(format!(
                    "Versões incompatíveis de {name}: {} e {v} via {}",
                    pin.version.as_deref().unwrap_or("?"),
                    stack.join(" -> ")
                )));
            }
            continue;
        }
        if stack.len() >= 64 || packages.len() + stack.len() >= 1024 {
            return Err(io::Error::other("Limite de dependências excedido"));
        }
        let package = root.join(&name);
        let dir = package.join(&v);
        if !package.symlink_metadata()?.is_dir() || !dir.symlink_metadata()?.is_dir() {
            return Err(io::Error::other(format!("Diretório inválido: {name}")));
        }
        let file = catalog_source(&dir, &name)?;
        let data =
            regular(&file).map_err(|e| io::Error::other(format!("Pacote {name} {v}: {e}")))?;
        if version(std::str::from_utf8(&data).map_err(io::Error::other)?)? != v {
            return Err(io::Error::other(format!("Versão incorreta de {name}")));
        }
        let sha256 = digest(&data);
        drop(data);
        let child = layout(&dir)?.config;
        if child.is_symlink() || child.try_exists()? {
            stack.push(name.clone());
            walk(root, read_requirements(&regular(&child)?)?, stack, packages)?;
            stack.pop();
        }
        packages.insert(
            name,
            Pin {
                version: Some(v),
                sha256,
            },
        );
    }
    Ok(())
}

// Uma versão duplicada no JSON não deve substituir silenciosamente a anterior.
fn unique_map<'de, D, T>(input: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("objeto com nomes de módulos únicos")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, T>()? {
                if result.insert(name, value).is_some() {
                    return Err(serde::de::Error::custom("Módulo duplicado"));
                }
            }
            Ok(result)
        }
    }
    input.deserialize_map(Unique(std::marker::PhantomData))
}
