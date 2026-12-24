//! Compilação de um programa e seus módulos vizinhos, sem busca na rede.
use super::{unit, CompileError};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

struct Source {
    path: PathBuf,
    original: String,
    generated: String,
}

#[derive(Default)]
pub struct Project {
    files: HashMap<PathBuf, Source>,
    ids: HashMap<PathBuf, usize>,
    active: Vec<PathBuf>,
    interfaces: HashMap<usize, Vec<String>>,
}

fn diagnostic(path: &Path, e: &CompileError) -> String {
    format!("{}:{}:{}: {}", path.display(), e.line, e.column, e.message)
}

fn ludas_type(name: &str) -> Option<&str> {
    match name {
        "i64" => Some("int"),
        "f64" => Some("float"),
        "bool" => Some("bool"),
        "String" => Some("text"),
        "&str" | "&'static str" => Some("string"),
        "()" => Some("unit"),
        _ => None,
    }
}

// Somente sugestões do backend sobre o identificador exato do erro.
// Não exiba substituições de trechos de Rust como se fossem código LUDAS.
fn hint(code: &str, diagnostic: &Value, primary: &Value) -> Option<String> {
    if code == "E0308" {
        let (expected, found) = primary["label"]
            .as_str()?
            .strip_prefix("expected `")?
            .strip_suffix('`')?
            .split_once("`, found `")?;
        return Some(format!(
            "Esperado `{}`, recebido `{}`.",
            ludas_type(expected)?,
            ludas_type(found)?
        ));
    }
    if code != "E0425" {
        return None;
    }
    let mut hints = diagnostic["children"]
        .as_array()?
        .iter()
        .filter(|child| child["level"] == "help")
        .filter_map(|child| {
            let [span] = child["spans"].as_array()?.as_slice() else {
                return None;
            };
            if ["file_name", "byte_start", "byte_end"]
                .iter()
                .any(|key| span[*key] != primary[*key])
            {
                return None;
            }
            let name = span["suggested_replacement"].as_str()?.strip_prefix("s_")?;
            (name.starts_with(|c: char| c == '_' || c.is_alphabetic())
                && name.chars().all(|c| c == '_' || c.is_alphanumeric()))
            .then_some(name)
        });
    let name = hints.next()?;
    hints
        .next()
        .is_none()
        .then(|| format!("Você quis dizer `{name}`?"))
}

impl Project {
    pub fn uses_matmul(&self) -> bool {
        self.files.values().any(|file| {
            file.generated.contains("sentinela_sci_matmul(")
                || file.generated.contains("sentinela_sci_cuda_available(")
        })
    }

    pub fn uses_stdlib(&self) -> bool {
        self.files
            .values()
            .any(|file| file.generated.contains("sentinela_stdlib::"))
    }

    pub fn uses_frames(&self) -> bool {
        self.files
            .values()
            .any(|file| file.generated.contains("sentinela_frames::"))
    }

    pub fn uses_pg(&self) -> bool {
        self.files
            .values()
            .any(|file| file.generated.contains("sentinela_pg::"))
    }

    pub fn uses_sqlite(&self) -> bool {
        self.files
            .values()
            .any(|file| file.generated.contains("sentinela_sqlite::"))
    }

    pub fn uses_http(&self) -> bool {
        self.files
            .values()
            .any(|file| file.generated.contains("sentinela_web::"))
    }

    pub fn prepare(path: &Path, source: String, out: &Path) -> Result<Self, String> {
        let mut project = Self::default();
        let entry = path.canonicalize().map_err(|e| e.to_string())?;
        project.visit(entry, source, out)?;
        Ok(project)
    }

    fn visit(&mut self, path: PathBuf, source: String, out: &Path) -> Result<usize, String> {
        let id = self.ids.len();
        if self.active.len() >= 64 {
            return Err(format!(
                "{}: mais de 64 níveis de importação",
                path.display()
            ));
        }
        self.ids.insert(path.clone(), id);
        self.active.push(path.clone());
        let mut parsed = unit(&source, id == 0).map_err(|e| diagnostic(&path, &e))?;
        self.interfaces.insert(id, parsed.interfaces);
        let dir = path.parent().ok_or("Pasta de origem inválida")?;
        let mut code = String::new();
        for (name, mut loc) in parsed.imports {
            let old = dir.join(format!("{name}.sntl"));
            let new = dir.join(format!("{name}.ludas"));
            let present = |file: &Path| match file.symlink_metadata() {
                Ok(_) => Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(format!("{}: {e}", file.display())),
            };
            let file = match (present(&new)?, present(&old)?) {
                (true, true) => {
                    loc.message = format!("Módulo ambíguo: {name}.ludas e {name}.sntl");
                    return Err(diagnostic(&path, &loc));
                }
                (true, false) => new,
                (false, false) if path.extension().is_some_and(|e| e == "ludas") => new,
                _ => old,
            };
            let child = file.canonicalize().map_err(|err| {
                loc.message = format!(
                    "Não foi possível abrir {} ({err})",
                    file.file_name().unwrap().to_string_lossy()
                );
                diagnostic(&path, &loc)
            })?;
            if child.parent() != Some(dir) || !child.is_file() {
                loc.message = format!("O módulo {name} deve ser um arquivo na pasta do programa");
                return Err(diagnostic(&path, &loc));
            }
            if let Some(start) = self.active.iter().position(|p| p == &child) {
                let cycle = self.active[start..]
                    .iter()
                    .chain([&child])
                    .map(|p| p.file_name().unwrap_or_default().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" → ");
                loc.message = format!("Importação circular: {cycle}");
                return Err(diagnostic(&path, &loc));
            }
            let child_id = if let Some(&existing) = self.ids.get(&child) {
                existing
            } else {
                let content =
                    fs::read_to_string(&child).map_err(|e| format!("{}: {e}", child.display()))?;
                self.visit(child, content, out)?
            };
            code.push_str(&format!("use crate::unit{child_id} as m_{name};\n"));
            for interface in &self.interfaces[&child_id] {
                code.push_str(&format!(
                    "use crate::unit{child_id}::SentinelaTrait{interface} as _;\n"
                ));
            }
        }
        if id == 0 {
            for i in 1..self.ids.len() {
                code.push_str(&format!("mod unit{i};\n"));
            }
        }
        if let Some(offset) = parsed.main_body {
            parsed
                .code
                .insert_str(offset, "sentinela_install_locations();");
        }
        code.push_str(&parsed.code);
        if id == 0 {
            let mut tables = location_table("program.rs", &path, &source, &code);
            let mut modules: Vec<_> = self.files.iter().collect();
            modules.sort_by_key(|(file, _)| *file);
            for (file, module) in modules {
                tables.push_str(&location_table(
                    file.file_name().unwrap().to_str().unwrap(),
                    &module.path,
                    &module.original,
                    &module.generated,
                ));
            }
            code.push_str(&LOCATION_HOOK.replace("/*tables*/", &tables));
        }
        if id == 0
            && (code.contains("crate::sentinela_parallel_")
                || self
                    .files
                    .values()
                    .any(|s| s.generated.contains("crate::sentinela_parallel_")))
        {
            code.push_str(include_str!("../parallel.rs.inc"));
        }
        let file = if id == 0 {
            out.join("program.rs")
        } else {
            out.join(format!("unit{id}.rs"))
        };
        fs::write(&file, &code).map_err(|e| e.to_string())?;
        self.files.insert(
            file,
            Source {
                path,
                original: source,
                generated: code,
            },
        );
        self.active.pop();
        Ok(id)
    }

    pub fn debug_map(&self) -> Value {
        let mut files = std::collections::BTreeMap::new();
        for (generated, file) in &self.files {
            files.insert(
                generated.file_name().unwrap().to_string_lossy(),
                serde_json::json!({
                    "fonte": file.path.file_name().unwrap().to_string_lossy(),
                    "posicoes": source_positions(&file.original, &file.generated),
                }),
            );
        }
        serde_json::json!({"versao": 1, "arquivos": files})
    }

    /// Traduz erros usuais e recupera a posição inicial do comando Sentinela.
    pub fn diagnostics(&self, stderr: &[u8]) -> String {
        let raw = String::from_utf8_lossy(stderr);
        let mut errors = Vec::new();
        for line in raw.lines() {
            let Ok(d) = serde_json::from_str::<Value>(line) else {
                errors.push(line.to_owned());
                continue;
            };
            if d["level"] != "error" {
                continue;
            }
            let primary = d["spans"]
                .as_array()
                .and_then(|spans| spans.iter().find(|s| s["is_primary"] == true));
            let Some(span) = primary else { continue };
            let code = d["code"]["code"].as_str().unwrap_or("rustc");
            let message = match code {
                "E0308" => "Tipos incompatíveis",
                "E0425" | "E0412" => "Nome não encontrado. Confira a declaração e os imports",
                "E0433" | "E0432" => "Módulo ou tipo não encontrado. Confira o import",
                "E0603" | "E0616" | "E0624" | "E0451" => {
                    "Acesso privado. Use a interface pública do módulo"
                }
                "E0599" => "Método indisponível para este tipo",
                "E0609" | "E0560" => "Campo inexistente neste tipo",
                "E0594" | "E0596" | "E0384" => "Alteração inválida. Verifique var e mut func",
                "E0382" => "Valor já transferido. Use clone se o tipo permitir",
                "E0507" => "Não é possível mover um valor emprestado. Use clone se o tipo permitir",
                "E0499" | "E0502" | "E0505" => {
                    "Empréstimos incompatíveis. Separe a leitura da alteração"
                }
                "arithmetic_overflow" | "overflowing_literals" => {
                    "Valor fora do intervalo do tipo numérico"
                }
                "unconditional_panic" => "Operação inválida. Verifique o índice ou divisor",
                "E0277" => "O tipo não satisfaz a operação ou a interface exigida",
                "E0061" => "Quantidade incorreta de argumentos",
                "E0063" => "Faltam campos na construção do objeto",
                "E0046" => "Implementação incompleta da interface",
                "E0428" | "E0592" | "E0124" => "Declaração duplicada",
                _ => "Erro na compilação nativa",
            };
            let detail = d["message"].as_str().unwrap_or("");
            let mut report = format!("{message} [{code}]");
            if let Some(suggestion) = hint(code, &d, span) {
                report.push(' ');
                report.push_str(&suggestion);
            }
            if let Some(file) = self
                .files
                .get(Path::new(span["file_name"].as_str().unwrap_or("")))
            {
                let number = span["line_start"].as_u64().unwrap_or(1) as usize;
                let pos = file
                    .generated
                    .lines()
                    .take(number)
                    .filter_map(|l| {
                        l.strip_prefix("/*@")?
                            .split_once("*/")?
                            .0
                            .parse::<usize>()
                            .ok()
                    })
                    .last()
                    .unwrap_or(0);
                let prefix = &file.original[..pos];
                let row = prefix.matches('\n').count() + 1;
                let col = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                let statement = file.original.lines().nth(row - 1).unwrap_or("").trim();
                report = format!(
                    "{}:{row}:{col}: {report}\n  {statement}",
                    file.path.display()
                );
            }
            if !detail.is_empty() {
                report.push_str(&format!("\n  rustc: {detail}"))
            }
            errors.push(report);
        }
        if errors.is_empty() {
            raw.into_owned()
        } else {
            errors.join("\n")
        }
    }
}

// A tabela só carrega o nome do arquivo e posições. Nenhum trecho do fonte
// ou diretório do desenvolvedor é necessário para diagnosticar um binário.
fn location_table(file: &str, path: &Path, source: &str, generated: &str) -> String {
    use std::fmt::Write;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut table = format!("{file:?} => ({name:?}, &[");
    for (line, row, column) in source_positions(source, generated) {
        write!(table, "({line},{row},{column}),").unwrap();
    }
    table.push_str("]),\n");
    table
}

fn source_positions(source: &str, generated: &str) -> Vec<(usize, usize, usize)> {
    let mut markers = Vec::new();
    for (line, text) in generated.lines().enumerate() {
        let Some(position) = text
            .strip_prefix("/*@")
            .and_then(|s| s.split_once("*/"))
            .and_then(|(s, _)| s.parse::<usize>().ok())
        else {
            continue;
        };
        markers.push((position, line + 1));
    }
    // Os campos de uma classe saem antes dos métodos, mesmo se intercalados.
    markers.sort_unstable();
    let (mut offset, mut row, mut column) = (0, 1, 1);
    let mut entries = Vec::with_capacity(markers.len());
    for (position, line) in markers {
        let Some(fragment) = source.get(offset..position) else {
            continue;
        };
        for c in fragment.chars() {
            if c == '\n' {
                row += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        offset = position;
        entries.push((line, row, column));
    }
    entries.sort_unstable();
    entries
}

const LOCATION_HOOK: &str = r#"
fn sentinela_install_locations() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |error| {
        use std::io::Write;
        if let Some(loc) = error.location() {
            let file = std::path::Path::new(loc.file()).file_name().and_then(|s| s.to_str());
            let (name, table): (&str, &[(u32,u32,u32)]) = match file.unwrap_or("") {
                /*tables*/
                _ => ("", &[]),
            };
            if let Ok(i) = table.binary_search_by_key(&loc.line(), |entry| entry.0) {
                let (_, row, column) = table[i];
                let _ = writeln!(std::io::stderr().lock(), "{name}:{row}:{column}: Falha de execução em Sentinela");
            }
        }
        previous(error);
    }));
}
"#;
