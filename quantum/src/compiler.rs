//! Análise e geração de circuitos para o subconjunto local de Sentinela.
pub mod native;
use crate::core::*;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct CompileError {
    pub message: String,
    pub line: usize,
    pub column: usize,
}
type Checked<T> = Result<T, CompileError>;

pub struct QuantumCompiler {
    source: String,
}
impl QuantumCompiler {
    pub fn new(source: &str) -> Self {
        Self {
            source: source.into(),
        }
    }
    pub fn compile(&self) -> Result<QuantumCircuit, Vec<CompileError>> {
        self.program().map(|p| p.circuit).map_err(|e| vec![e])
    }
    pub fn program(&self) -> Checked<Program> {
        Parser {
            source: &self.source,
            offset: 0,
            emit_positions: true,
        }
        .parse()
    }
}

pub struct Program {
    pub circuit: QuantumCircuit,
    outputs: Vec<Vec<Part>>,
}
enum Part {
    Text(String),
    Bit(usize),
    Equal(usize, usize),
}
impl Program {
    pub fn render(&self, basis: &str) -> Checked<Vec<String>> {
        if basis.len() != self.circuit.qubits || !basis.bytes().all(|b| matches!(b, b'0' | b'1')) {
            return Err(CompileError {
                message: "Estado inválido".into(),
                line: 0,
                column: 0,
            });
        }
        let bits = basis.as_bytes();
        Ok(self
            .outputs
            .iter()
            .map(|line| {
                line.iter()
                    .map(|part| match part {
                        Part::Text(s) => s.clone(),
                        Part::Bit(k) => char::from(bits[*k]).to_string(),
                        Part::Equal(a, b) => (bits[*a] == bits[*b]).to_string(),
                    })
                    .collect()
            })
            .collect())
    }
}

struct Parser<'a> {
    source: &'a str,
    offset: usize,
    emit_positions: bool,
}
impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.offset..]
    }
    fn error(&self, message: impl Into<String>) -> CompileError {
        let prefix = &self.source[..self.offset];
        CompileError {
            message: message.into(),
            line: 1 + prefix.matches('\n').count(),
            column: 1 + prefix.rsplit('\n').next().unwrap_or("").chars().count(),
        }
    }
    fn skip(&mut self) {
        loop {
            self.offset = self.source.len() - self.rest().trim_start().len();
            if !self.rest().starts_with("//") {
                break;
            }
            self.offset += self.rest().find('\n').unwrap_or(self.rest().len());
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        self.skip();
        if !self.rest().starts_with(s) {
            return false;
        }
        if s.as_bytes()[0].is_ascii_alphabetic()
            && self.rest()[s.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
        {
            return false;
        }
        self.offset += s.len();
        true
    }
    fn expect(&mut self, s: &str) -> Checked<()> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(self.error(format!("Esperado '{s}'")))
        }
    }
    fn name(&mut self) -> Checked<&'a str> {
        self.skip();
        let r = self.rest();
        if !r.starts_with(|c: char| c == '_' || c.is_alphabetic()) {
            return Err(self.error("Esperado identificador"));
        }
        let len = r
            .find(|c: char| c != '_' && !c.is_alphanumeric())
            .unwrap_or(r.len());
        self.offset += len;
        Ok(&r[..len])
    }
    fn template(&mut self, bits: &HashMap<&str, usize>) -> Checked<Vec<Part>> {
        self.expect("(")?;
        self.expect("f")?;
        self.expect("\"")?;
        let mut line = Vec::new();
        loop {
            let r = self.rest();
            let len = r
                .find(['{', '}', '"', '\n'])
                .ok_or_else(|| self.error("Texto sem fechamento"))?;
            line.push(Part::Text(r[..len].into()));
            self.offset += len;
            if self.eat("\"") {
                break;
            }
            self.expect("{")?;
            let bit = |p: &mut Self| {
                let id = p.name()?;
                bits.get(id)
                    .copied()
                    .ok_or_else(|| p.error(format!("Bit desconhecido: {id}")))
            };
            let a = bit(self)?;
            line.push(if self.eat("==") {
                Part::Equal(a, bit(self)?)
            } else {
                Part::Bit(a)
            });
            self.expect("}")?;
        }
        self.expect(")")?;
        Ok(line)
    }
    fn parse(mut self) -> Checked<Program> {
        if self.eat("import") {
            self.expect("quantum.core")?;
            self.expect(";")?
        }
        let wrapped = self.eat("func");
        if wrapped {
            for s in ["main", "(", ")", "{"] {
                self.expect(s)?
            }
        }
        let mut qubits = HashMap::new();
        let mut bits = HashMap::new();
        let mut outputs = Vec::new();
        let mut circuit = QuantumCircuit::new(0);
        let mut measuring = false;
        loop {
            self.skip();
            if wrapped && self.eat("}") {
                break;
            }
            if !wrapped && self.rest().is_empty() {
                break;
            }
            if self.eat("qubit") {
                if measuring {
                    return Err(self.error("Declaração após medição"));
                }
                loop {
                    let id = self.name()?;
                    if qubits.insert(id, circuit.qubits).is_some() {
                        return Err(self.error(format!("Qubit duplicado: {id}")));
                    }
                    circuit.qubits += 1;
                    if !self.eat(",") {
                        break;
                    }
                }
            } else if self.eat("print") {
                outputs.push(self.template(&bits)?);
            } else {
                let dest = if self.eat("bit") {
                    let id = self.name()?;
                    self.expect("=")?;
                    Some(id)
                } else {
                    None
                };
                let op = self.name()?;
                self.expect("(")?;
                let mut args = Vec::new();
                loop {
                    let id = self.name()?;
                    args.push(
                        *qubits
                            .get(id)
                            .ok_or_else(|| self.error(format!("Qubit desconhecido: {id}")))?,
                    );
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(")")?;
                if op == "measure" {
                    if args.len() != 1 {
                        return Err(self.error("measure requer um qubit"));
                    }
                    measuring = true;
                    if let Some(id) = dest {
                        if qubits.contains_key(id) || bits.insert(id, args[0]).is_some() {
                            return Err(self.error(format!("Nome duplicado: {id}")));
                        }
                    }
                } else {
                    if dest.is_some() || measuring {
                        return Err(self.error("Apenas medições finais são permitidas"));
                    }
                    use GateType::*;
                    let gate = match op {
                        "H" => H,
                        "X" => X,
                        "Y" => Y,
                        "Z" => Z,
                        "S" => S,
                        "T" => T,
                        "CNOT" => CNOT,
                        "CZ" => CZ,
                        "SWAP" => Swap,
                        "Toffoli" => Toffoli,
                        "Fredkin" => Fredkin,
                        _ => return Err(self.error(format!("Operação desconhecida: {op}"))),
                    };
                    circuit
                        .add_gate(Gate::new(gate, args))
                        .map_err(|msg| self.error(msg))?;
                }
            }
            self.expect(";")?;
        }
        self.skip();
        if !self.rest().is_empty() {
            return Err(self.error("Texto após main"));
        }
        if circuit.qubits == 0 {
            return Err(self.error("Declare ao menos um qubit"));
        }
        Ok(Program { circuit, outputs })
    }
}

/// Seleção pelo início do programa, sem procurar palavras em strings e comentários.
pub fn is_quantum(source: &str) -> bool {
    let mut p = Parser {
        source,
        offset: 0,
        emit_positions: true,
    };
    if p.eat("import") {
        return p.eat("quantum.core");
    }
    if p.eat("func") {
        for token in ["main", "(", ")", "{"] {
            if !p.eat(token) {
                return false;
            }
        }
    }
    p.eat("qubit")
}
