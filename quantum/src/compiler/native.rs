//! Front-end numérico. Só nomes prefixados, literais validados e operações
//! conhecidas chegam ao Rust. O backend verifica tipos e gera código nativo.
use super::{Checked, CompileError, Parser};
mod format;
pub use format::format_source;
mod frames;
mod http;
pub mod project;
mod stdlib;
mod values;

#[derive(Clone)]
struct Member {
    signature: String,
    definition: Option<String>,
    public: bool,
}

#[derive(Clone, Default)]
struct Class {
    fields: std::collections::BTreeMap<String, String>,
    methods: std::collections::BTreeMap<String, Member>,
    generic: bool,
}

struct Unit {
    main_body: Option<usize>,
    interfaces: Vec<String>,
    imports: Vec<(String, CompileError)>,
    code: String,
}

fn unit(source: &str, entry: bool) -> Checked<Unit> {
    let mut unit = parse_unit(source, Some(entry))?;
    if let Some(offset) = unit.main_body {
        unit.code.insert_str(offset, "sentinela_memory::start();");
        unit.code.push_str(include_str!("memory.rs.inc"));
    }
    Ok(unit)
}

// Na formatação, aceita tanto o arquivo de entrada quanto um módulo.
// Omite apenas as posições geradas para comparar as duas traduções.
fn parse_unit(source: &str, entry: Option<bool>) -> Checked<Unit> {
    let mut p = Parser {
        source,
        offset: 0,
        emit_positions: entry.is_some(),
    };
    let mut imports = Vec::new();
    while p.eat("import") {
        p.skip();
        let location = p.error("Importação inválida");
        let id = p.name()?.to_owned();
        p.expect(";")?;
        if imports.iter().any(|(name, _)| name == &id) {
            return Err(CompileError {
                message: format!("Módulo duplicado: {id}"),
                ..location
            });
        }
        imports.push((id, location));
    }
    let mut interfaces = Vec::new();
    let mut main_body = None;
    Ok(Unit {
        imports,
        code: p.declarations(entry, &mut interfaces, &mut main_body)?,
        main_body,
        interfaces,
    })
}

pub fn translate(source: &str) -> Checked<String> {
    let mut unit = unit(source, true)?;
    if let Some((_, location)) = unit.imports.into_iter().next() {
        return Err(CompileError {
            message: "Use a compilação por arquivo para carregar módulos".into(),
            ..location
        });
    }
    if unit.code.contains("crate::sentinela_parallel_") {
        unit.code.push_str(include_str!("parallel.rs.inc"));
    }
    Ok(unit.code)
}

impl Parser<'_> {
    // O marcador identifica o início do comando no fonte UTF-8.
    fn marker(&self) -> String {
        if !self.emit_positions {
            return String::new();
        }
        format!("\n/*@{}*/", self.offset)
    }

    fn declarations(
        &mut self,
        entry: Option<bool>,
        interfaces: &mut Vec<String>,
        main_body: &mut Option<usize>,
    ) -> Checked<String> {
        let p = self;
        let mut code = String::new();
        let mut main = false;
        let mut classes = std::collections::HashMap::new();
        let mut expansion = 0usize;
        loop {
            p.skip();
            if p.rest().is_empty() {
                break;
            }
            code.push_str(&p.marker());
            let public = p.eat("pub");

            if p.eat("struct") {
                code.push_str(&p.record(false, public, false, &mut classes, &mut expansion)?);
            } else if p.eat("abstract") {
                p.expect("class")?;
                code.push_str(&p.record(true, public, true, &mut classes, &mut expansion)?);
            } else if p.eat("class") {
                code.push_str(&p.record(true, public, false, &mut classes, &mut expansion)?);
            } else if p.eat("interface") {
                if public {
                    code.push_str("pub ")
                }
                let name = p.name()?;
                if public {
                    interfaces.push(name.to_owned());
                }
                code.push_str(&format!("trait SentinelaTrait{name} {{"));
                code.push_str(&p.methods(true)?);
                code.push('}');
            } else if p.eat("impl") {
                if public {
                    return Err(p.error("impl não aceita pub"));
                }
                let params = p.generics()?.0;
                let contract = p.contract_path()?;
                p.expect("for")?;
                let target = p.name()?;
                let arguments = p.type_arguments(0)?;
                code.push_str(&format!(
                    "impl{params} {contract} for SentinelaType{target}{arguments} {{"
                ));
                code.push_str(&p.methods(false)?);
                code.push('}');
            } else {
                p.expect("func")?;
                let name = p.name()?;
                if name == "main" {
                    if entry == Some(false) || public {
                        return Err(
                            p.error("main deve pertencer ao arquivo principal e não aceita pub")
                        );
                    }
                    if main {
                        return Err(p.error("main duplicada"));
                    }
                    main = true;
                    p.expect("(")?;
                    p.expect(")")?;
                    if p.eat("->") {
                        p.expect("result")?;
                        p.expect("<")?;
                        p.expect("unit")?;
                        p.expect(">")?;
                        code.push_str("fn main() -> Result<(),String>");
                    } else {
                        code.push_str("fn main()");
                    }
                } else {
                    if public {
                        code.push_str("pub ")
                    }
                    code.push_str(&p.signature(name, None)?);
                }
                let block = p.block(0)?;
                if name == "main" {
                    // A abertura do bloco é sempre uma chave ASCII.
                    *main_body = Some(code.len() + 1);
                }
                code.push_str(&block);
            }
        }
        if entry == Some(true) && !main {
            return Err(p.error("Falta func main()"));
        }
        if code.contains("sentinela_data::") {
            code.push_str(include_str!("data.rs.inc"));
        }
        if code.contains("sentinela_sci_") {
            code.push_str(include_str!("science.rs.inc"));
        }
        Ok(code)
    }
    fn ty(&mut self) -> Checked<String> {
        self.nested_ty(0)
    }

    fn nested_ty(&mut self, depth: usize) -> Checked<String> {
        if depth > 32 {
            return Err(self.error("Tipo aninhado demais"));
        }
        let mut wrappers = Vec::new();
        loop {
            let wrapper = if self.eat("list") {
                "Vec"
            } else if self.eat("map") {
                "sentinela_stdlib::Map"
            } else if self.eat("result") {
                "Result"
            } else if self.eat("option") {
                "Option"
            } else {
                break;
            };
            self.expect("<")?;
            wrappers.push(wrapper);
            if depth + wrappers.len() > 32 {
                return Err(self.error("Tipo aninhado demais"));
            }
        }
        let base = self.name()?;
        let mut ty = if base == "dyn" && self.eat("<") {
            let contract = self.contract_path()?;
            self.expect(">")?;
            format!("Box<dyn {contract}>")
        } else if self.eat("::") {
            format!("m_{base}::SentinelaType{}", self.name()?)
        } else {
            match base {
                "int" | "i64" => "i64".to_owned(),
                "float" | "f64" => "f64".to_owned(),
                "bool" => "bool".to_owned(),
                "unit" => "()".to_owned(),
                "pg_database" => "sentinela_pg::Database".to_owned(),
                "deadline" => "std::time::Instant".to_owned(),
                "bytes" => "sentinela_stdlib::Bytes".to_owned(),
                "document" => "sentinela_stdlib::Document".to_owned(),
                "stats_group" => "sentinela_frames::StatsGroup".to_owned(),
                "stats_task" => "sentinela_frames::StatsTask".to_owned(),
                "dataframe" => "sentinela_frames::Frame".to_owned(),
                "database" => "sentinela_sqlite::Connection".to_owned(),
                "sql_value" => "sentinela_sqlite::Value".to_owned(),
                "request" => "sentinela_web::Request".to_owned(),
                "response" => "sentinela_web::Response".to_owned(),
                "text" => "String".to_owned(),
                "string" => "&'static str".to_owned(),
                id => format!("SentinelaType{id}"),
            }
        };
        if ty.starts_with("SentinelaType") || ty.starts_with("m_") {
            ty.push_str(&self.type_arguments(depth + wrappers.len())?);
        }
        for wrapper in wrappers.into_iter().rev() {
            self.expect(">")?;
            ty = if wrapper == "Result" {
                format!("Result<{ty},String>")
            } else {
                format!("{wrapper}<{ty}>")
            };
        }
        Ok(ty)
    }

    fn type_arguments(&mut self, depth: usize) -> Checked<String> {
        if !self.eat("<") {
            return Ok(String::new());
        }
        let mut args = Vec::new();
        loop {
            args.push(self.nested_ty(depth + 1)?);
            if self.eat(">") {
                break;
            }
            self.expect(",")?;
        }
        Ok(format!("<{}>", args.join(",")))
    }

    fn contract_path(&mut self) -> Checked<String> {
        let id = self.name()?;
        if self.eat("::") {
            Ok(format!("m_{id}::SentinelaTrait{}", self.name()?))
        } else {
            Ok(format!("SentinelaTrait{id}"))
        }
    }

    fn generics(&mut self) -> Checked<(String, String)> {
        if !self.eat("<") {
            return Ok(Default::default());
        }
        let mut names = Vec::new();
        let mut params = Vec::new();
        loop {
            let id = self.type_name()?;
            let mut param = format!("SentinelaType{id}");
            names.push(param.clone());
            if self.eat(":") {
                let bound = self.name()?;
                if self.eat("::") {
                    param.push_str(&format!(":m_{bound}::SentinelaTrait{}", self.name()?))
                } else {
                    param.push_str(&format!(":SentinelaTrait{bound}"));
                }
            }
            params.push(param);
            if self.eat(">") {
                break;
            }
            self.expect(",")?;
        }
        Ok((
            format!("<{}>", params.join(",")),
            format!("<{}>", names.join(",")),
        ))
    }

    // None identifica uma função livre. Nos métodos, o receptor é emprestado.
    fn signature(&mut self, name: &str, receiver: Option<bool>) -> Checked<String> {
        Ok(self.signature_parts(name, receiver, false)?.0)
    }

    fn signature_parts(
        &mut self,
        name: &str,
        receiver: Option<bool>,
        compare: bool,
    ) -> Checked<(String, String)> {
        let params = self.generics()?.0;
        let mut types = Vec::new();
        self.expect("(")?;
        let mut args = Vec::new();
        if let Some(mutable) = receiver {
            args.push(if mutable { "&mut self" } else { "&self" }.to_owned());
        }
        if !self.eat(")") {
            loop {
                let arg = self.name()?;
                if arg == "self" {
                    return Err(self.error("O receptor self é implícito"));
                }
                self.expect(":")?;
                let ty = self.ty()?;
                args.push(format!("s_{arg}:{ty}"));
                if compare {
                    types.push(ty);
                }
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        let mut code = format!("fn s_{name}{params}({})", args.join(","));
        let ret = if self.eat("->") {
            let ret = self.ty()?;
            code.push_str("->");
            code.push_str(&ret);
            ret
        } else {
            "()".into()
        };
        Ok((
            code,
            if compare {
                format!("{receiver:?}{params}{types:?}{ret}")
            } else {
                String::new()
            },
        ))
    }

    fn method(&mut self, contract: bool) -> Checked<String> {
        let mutable = self.eat("mut");
        self.expect("func")?;
        let name = self.name()?;
        let mut code = self.signature(name, Some(mutable))?;
        if contract {
            self.expect(";")?;
            code.push(';')
        } else {
            code.push_str(&self.block(0)?)
        }
        Ok(code)
    }

    fn methods(&mut self, contract: bool) -> Checked<String> {
        self.expect("{")?;
        let mut code = String::new();
        while !self.eat("}") {
            code.push_str(&self.marker());
            code.push_str(&self.method(contract)?)
        }
        if code.is_empty() {
            return Err(self.error("Declare ao menos um método"));
        }
        Ok(code)
    }

    fn type_name(&mut self) -> Checked<&str> {
        let name = self.name()?;
        if matches!(
            name,
            "list"
                | "result"
                | "option"
                | "unit"
                | "pg_database"
                | "dataframe"
                | "database"
                | "sql_value"
                | "float"
                | "int"
                | "f64"
                | "i64"
                | "bool"
                | "string"
                | "text"
                | "request"
                | "response"
        ) {
            return Err(self.error("Nome de tipo reservado"));
        }
        Ok(name)
    }

    fn record(
        &mut self,
        class: bool,
        public: bool,
        abstract_: bool,
        classes: &mut std::collections::HashMap<String, Class>,
        expansion: &mut usize,
    ) -> Checked<String> {
        let name = self.type_name()?.to_owned();
        let (params, args) = if class {
            self.generics()?
        } else {
            Default::default()
        };
        if classes.contains_key(&name) {
            return Err(self.error("Classe duplicada"));
        }
        // Herança local por especialização. Limitar a expansão antes de copiar a base.
        let mut def = if class && self.eat("extends") {
            let parent = self.name()?;
            let base = classes
                .get(parent)
                .ok_or_else(|| self.error("Declare a classe base antes da derivada"))?;
            if base.generic {
                return Err(self.error("Base genérica não suportada"));
            }
            *expansion += base.fields.values().map(|f| f.len()).sum::<usize>()
                + base
                    .methods
                    .values()
                    .map(|m| m.signature.len() + m.definition.as_ref().map_or(0, String::len))
                    .sum::<usize>();
            if *expansion > 4 * 1024 * 1024 {
                return Err(self.error("Limite de expansão de classes excedido"));
            }
            base.clone()
        } else {
            Class::default()
        };
        def.generic = !params.is_empty();
        self.expect("{")?;
        let mut declared = std::collections::HashSet::new();
        while !self.eat("}") {
            let mark = self.marker();
            let visible = self.eat("pub");
            let vis = if visible { "pub " } else { "" };
            let checkpoint = self.offset;
            let required = class && self.eat("abstract");
            let replace = class && self.eat("override");
            let mutable = class && self.eat("mut");
            if class && self.eat("func") {
                let id = self.name()?;
                if !declared.insert(id) {
                    return Err(self.error("Método duplicado"));
                }
                let (signature, key) = self.signature_parts(id, Some(mutable), true)?;
                if let Some(old) = def.methods.get(id) {
                    if !replace || old.signature != key || (old.public && !visible) {
                        return Err(self.error(format!("Sobrescrita de {id} exige override, assinatura compatível e visibilidade preservada")));
                    }
                } else if replace {
                    return Err(self.error("override sem método herdado"));
                }
                let definition = if required {
                    if !abstract_ {
                        return Err(self.error("Método abstrato exige classe abstrata"));
                    }
                    self.expect(";")?;
                    None
                } else {
                    Some(format!("{mark}{vis}{signature}{}", self.block(0)?))
                };
                def.methods.insert(
                    id.into(),
                    Member {
                        signature: key,
                        definition,
                        public: visible,
                    },
                );
                continue;
            }
            if required || replace || mutable {
                self.offset = checkpoint;
            }
            let field = self.name()?;
            self.expect(":")?;
            let ty = self.ty()?;
            if def
                .fields
                .insert(field.into(), format!("{mark}{vis}s_{field}:{ty}"))
                .is_some()
            {
                return Err(self.error(format!("Campo duplicado ou herdado: {field}")));
            }
            if class {
                self.expect(";")?
            } else if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        if abstract_ {
            if def.generic || public {
                return Err(self.error("Classe abstrata exige modelo local sem parâmetros de tipo"));
            }
            classes.insert(name, def);
            return Ok(String::new());
        }
        if def.fields.is_empty() && !class {
            return Err(self.error("Estrutura sem campos"));
        }
        let mut methods = String::new();
        for (id, m) in &def.methods {
            methods.push_str(
                m.definition
                    .as_ref()
                    .ok_or_else(|| self.error(format!("Implemente o método abstrato {id}")))?,
            );
        }
        let vis = if public { "pub " } else { "" };
        let fields = def
            .fields
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let mut code=format!("#[derive(Debug,Clone,PartialEq)] {vis}struct SentinelaType{name}{params} {{ {fields} }}\n");
        if !methods.is_empty() {
            code.push_str(&format!(
                "impl{params} SentinelaType{name}{args} {{ {methods} }}"
            ))
        }
        if class {
            classes.insert(name, def);
        }
        Ok(code)
    }

    fn construct(&mut self, depth: usize) -> Checked<String> {
        let id = self.name()?;
        if id == "dyn" && self.eat("<") {
            let contract = self.contract_path()?;
            self.expect(">")?;
            self.expect("(")?;
            let value = self.expr(0, depth + 1)?;
            self.expect(")")?;
            return Ok(format!("(Box::new({value}) as Box<dyn {contract}>)"));
        }
        let mut name = if self.eat("::") {
            format!("m_{id}::SentinelaType{}", self.name()?)
        } else {
            format!("SentinelaType{id}")
        };
        let arguments = self.type_arguments(0)?;
        if !arguments.is_empty() {
            name.push_str("::");
            name.push_str(&arguments);
        }
        self.expect("{")?;
        let mut fields = Vec::new();
        while !self.eat("}") {
            let field = self.name()?;
            self.expect(":")?;
            let value = self.expr(0, depth + 1)?;
            fields.push(format!("s_{field}:{value}"));
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Ok(format!("({name} {{ {} }})", fields.join(",")))
    }

    fn block(&mut self, depth: usize) -> Checked<String> {
        if depth > 64 {
            return Err(self.error("Blocos aninhados demais"));
        }
        self.expect("{")?;
        let mut out = String::from("{\n");
        while !self.eat("}") {
            out.push_str(&self.marker());
            if self.eat("if") {
                let condition = self.condition()?;
                out.push_str(&format!("if {condition} {}", self.block(depth + 1)?));
                if self.eat("else") {
                    out.push_str("else ");
                    out.push_str(&self.block(depth + 1)?)
                }
                continue;
            }
            if self.eat("while") {
                let condition = self.condition()?;
                out.push_str(&format!("while {condition} {}", self.block(depth + 1)?));
                continue;
            }
            if self.eat("for") {
                let id = self.name()?;
                self.expect("in")?;
                let start = self.expr(0, 0)?;
                self.expect("..")?;
                let end = self.expr(0, 0)?;
                out.push_str(&format!(
                    "for s_{id} in {start}..{end} {}",
                    self.block(depth + 1)?
                ));
                continue;
            }
            let eq = self.eat("assert_eq");
            if eq || self.eat("assert") {
                let line = if self.emit_positions {
                    self.error("").line
                } else {
                    0
                };
                self.expect("(")?;
                let args = self.args(")", 0)?;
                let arity = if eq { 2 } else { 1 };
                if args.len() != arity {
                    return Err(self.error(format!("Esperados {arity} argumentos na asserção")));
                }
                let test = if eq { "assert_eq" } else { "assert" };
                out.push_str(&format!(
                    "{test}!({}, \"Falha na linha {} do fonte Sentinela\")",
                    args.join(","),
                    line
                ));
            } else if self.eat("print") {
                self.expect("(")?;
                let arg = self.expr(0, 0)?;
                self.expect(")")?;
                out.push_str(&format!("println!(\"{{}}\", {arg})"))
            } else if self.eat("return") {
                out.push_str("return ");
                out.push_str(&self.expr(0, 0)?)
            } else {
                let var = self.eat("var");
                if var || self.eat("let") {
                    let id = self.name()?;
                    out.push_str(if var { "let mut " } else { "let " });
                    out.push_str(&format!("s_{id}"));
                    if self.eat(":") {
                        out.push(':');
                        out.push_str(&self.ty()?)
                    }
                    self.expect("=")?;
                    out.push('=');
                    out.push_str(&self.expr(0, 0)?);
                } else {
                    out.push_str(&self.expr(0, 0)?);
                    if self.eat("=") {
                        out.push('=');
                        out.push_str(&self.expr(0, 0)?)
                    }
                }
            }
            self.expect(";")?;
            out.push_str(";\n");
        }
        out.push_str("}\n");
        Ok(out)
    }

    fn args(&mut self, end: &str, depth: usize) -> Checked<Vec<String>> {
        let mut v = Vec::new();
        if !self.eat(end) {
            loop {
                v.push(self.expr(0, depth + 1)?);
                if self.eat(end) {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(v)
    }

    // Circuito literal avaliado uma única vez na compilação.
    fn probability(&mut self) -> Checked<String> {
        use crate::prelude::*;
        self.expect("(")?;
        self.expect("\"")?;
        let len = self
            .rest()
            .find('"')
            .ok_or_else(|| self.error("Circuito sem fechamento"))?;
        let circuit = QuantumCompiler::new(&self.rest()[..len])
            .program()
            .map_err(|e| self.error(e.message))?
            .circuit;
        self.offset += len + 1;
        self.expect(",")?;
        self.expect("\"")?;
        let len = self
            .rest()
            .find('"')
            .ok_or_else(|| self.error("Base sem fechamento"))?;
        let basis = &self.rest()[..len];
        if len != circuit.qubits || !basis.bytes().all(|b| matches!(b, b'0' | b'1')) {
            return Err(self.error("Base inválida"));
        }
        self.offset += len + 1;
        self.expect(")")?;
        let probability = StateVectorSimulator
            .probability_of(&circuit, basis)
            .map_err(|e| self.error(e))?;
        Ok(format!("{probability:?}f64"))
    }

    // Precedência crescente, associatividade à esquerda.
    fn expr(&mut self, min: u8, depth: usize) -> Checked<String> {
        if depth > 64 {
            return Err(self.error("Expressão profunda demais"));
        }
        self.skip();
        let mut lhs = if self.eat("new") {
            self.construct(depth)?
        } else if self.eat("(") {
            let inner = self.expr(0, depth + 1)?;
            self.expect(")")?;
            format!("({inner})")
        } else if self.eat("[") {
            format!("[{}]", self.args("]", depth)?.join(","))
        } else if self.eat("-") {
            format!("(-{})", self.expr(7, depth + 1)?)
        } else if self.eat("!") {
            format!("(!{})", self.expr(7, depth + 1)?)
        } else if self.rest().starts_with("e\"") {
            // Mantém literais antigos intactos. Apenas o prefixo e ativa escapes JSON.
            let mut stream =
                serde_json::Deserializer::from_str(&self.rest()[1..]).into_iter::<String>();
            let value = stream
                .next()
                .and_then(Result::ok)
                .ok_or_else(|| self.error("Texto com escapes inválido"))?;
            self.offset += 1 + stream.byte_offset();
            format!("{value:?}")
        } else if self.eat("\"") {
            let r = self.rest();
            let end = r
                .find(['"', '\n'])
                .ok_or_else(|| self.error("Texto sem fechamento"))?;
            if r.as_bytes()[end] != b'"' {
                return Err(self.error("Quebra de linha em texto"));
            }
            self.offset += end + 1;
            format!("{:?}", &r[..end])
        } else if self
            .rest()
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit)
        {
            let start = self.offset;
            while self
                .rest()
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_digit)
            {
                self.offset += 1
            }
            let decimal = self.rest().starts_with('.') && !self.rest().starts_with("..");
            if decimal {
                self.offset += 1;
                let before = self.offset;
                while self
                    .rest()
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_digit)
                {
                    self.offset += 1
                }
                if self.offset == before {
                    return Err(self.error("Esperados dígitos após o ponto"));
                }
            }
            format!(
                "{}{}",
                &self.source[start..self.offset],
                if decimal { "f64" } else { "i64" }
            )
        } else {
            let name = self.name()?;
            if self.eat("::") {
                let function = self.name()?;
                let mut path = format!("m_{name}::s_{function}");
                if self.eat("(") {
                    path.push_str(&format!("({})", self.args(")", depth)?.join(",")))
                }
                path
            } else if name == "self" {
                "self".to_owned()
            } else if name == "probability" {
                self.probability()?
            } else if name == "true" || name == "false" {
                name.to_owned()
            } else if self.eat("(") {
                let args = self.args(")", depth)?;
                if let Some(frame) = self.frame_call(name, &args)? {
                    frame
                } else if let Some(call) = self.stdlib_call(name, &args)? {
                    call
                } else if let Some(value) = self.value_call(name, &args)? {
                    value
                } else if let Some(web) = self.http_call(name, &args)? {
                    web
                } else {
                    // Uma chamada unária pode reutilizar a expressão já traduzida.
                    let list = if args.len() == 1 {
                        std::borrow::Cow::Borrowed(args[0].as_str())
                    } else {
                        std::borrow::Cow::Owned(args.join(","))
                    };
                    match name {
                        "csv_sum_by" => {
                            if args.len() != 4 {
                                return Err(
                                    self.error("csv_sum_by requer arquivo, grupo, valor e mínimo")
                                );
                            }
                            format!("sentinela_data::sum_by({list})")
                        }
                        "cuda_available" => {
                            if !args.is_empty() {
                                return Err(self.error("cuda_available não recebe argumentos"));
                            }
                            "sentinela_sci_cuda_available()".to_owned()
                        }
                        "matmul_checked" => {
                            if args.len() != 3 {
                                return Err(self.error(
                                    "matmul_checked requer duas matrizes e o limite de células",
                                ));
                            }
                            format!(
                                "sentinela_sci_matmul_checked(&({}), &({}), {})",
                                args[0], args[1], args[2]
                            )
                        }
                        "dot" | "transpose" | "matmul" | "arg_float" => {
                            let arity = if name == "transpose" { 1 } else { 2 };
                            if args.len() != arity {
                                return Err(
                                    self.error(format!("{name} requer {arity} argumento(s)"))
                                );
                            }
                            let params = if name == "arg_float" {
                                list.into_owned()
                            } else {
                                args.iter()
                                    .map(|x| format!("&({x})"))
                                    .collect::<Vec<_>>()
                                    .join(",")
                            };
                            format!("sentinela_sci_{name}({params})")
                        }
                        "parallel_range_sum_timeout" => {
                            if args.len() != 4 {
                                return Err(self.error("parallel_range_sum_timeout requer início, fim, função e prazo em ms"));
                            }
                            format!("crate::sentinela_parallel_range_sum_timeout({list})")
                        }
                        "parallel_map_sum_timeout" => {
                            if args.len() != 3 {
                                return Err(self.error(
                                    "parallel_map_sum_timeout requer lista, função e prazo em ms",
                                ));
                            }
                            format!(
                                "crate::sentinela_parallel_map_sum_timeout(&({}),{},{})",
                                args[0], args[1], args[2]
                            )
                        }
                        "parallel_range_sum" if args.len() == 3 => {
                            format!("crate::sentinela_parallel_range_sum({list})")
                        }
                        "parallel_range_sum" => {
                            return Err(self.error("parallel_range_sum requer início, fim e função"))
                        }
                        "parallel_map_sum" if args.len() == 2 => {
                            format!(
                                "crate::sentinela_parallel_map_sum(&({}),{})",
                                args[0], args[1]
                            )
                        }
                        "parallel_map_sum" => {
                            return Err(self.error("parallel_map_sum requer uma lista e uma função"))
                        }
                        "parallel_map" if args.len() == 2 => {
                            format!("crate::sentinela_parallel_map({list})")
                        }
                        "parallel_map" => {
                            return Err(self.error("parallel_map requer uma lista e uma função"))
                        }
                        "list" => format!("vec![{list}]"),
                        "push" if args.len() == 2 => format!("({}).push({})", args[0], args[1]),
                        "push" => return Err(self.error("push requer uma lista e um elemento")),
                        "clone" if args.len() == 1 => format!("({list}).clone()"),
                        "int" | "float" | "sqrt" | "len" | "clone" if args.len() != 1 => {
                            return Err(self.error("Esperado um argumento"))
                        }
                        "int" => format!("({list} as i64)"),
                        "float" => format!("({list} as f64)"),
                        "sqrt" => format!("({list}).sqrt()"),
                        "len" => format!("(({list}).len() as i64)"),
                        _ => format!("s_{name}({list})"),
                    }
                }
            } else {
                format!("s_{name}")
            }
        };
        loop {
            if self.eat("?") {
                lhs.push('?');
            } else if self.eat("[") {
                let index = self.expr(0, depth + 1)?;
                self.expect("]")?;
                lhs = format!("{lhs}[{{let index:i64={index};index as usize}}]")
            } else if !self.rest().starts_with("..") && self.eat(".") {
                let field = self.name()?;
                lhs.push_str(&format!(".s_{field}"));
                if self.eat("(") {
                    let args = self.args(")", depth)?;
                    lhs.push_str(&format!("({})", args.join(",")));
                }
            } else {
                break;
            }
        }
        let operators = [
            ("||", 1),
            ("&&", 2),
            ("==", 3),
            ("!=", 3),
            ("<=", 4),
            (">=", 4),
            ("<", 4),
            (">", 4),
            ("+", 5),
            ("-", 5),
            ("*", 6),
            ("/", 6),
            ("%", 6),
        ];
        loop {
            self.skip();
            let Some(&(op, prec)) = operators.iter().find(|(op, _)| self.rest().starts_with(op))
            else {
                break;
            };
            if prec < min {
                break;
            }
            self.offset += op.len();
            let rhs = self.expr(prec + 1, depth + 1)?;
            lhs = format!("({lhs} {op} {rhs})")
        }
        Ok(lhs)
    }
}
