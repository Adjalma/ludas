// Sentinela Quântica - Módulo Core
// Implementação do núcleo da biblioteca quântica para a linguagem Sentinela

use std::collections::HashMap;

/// Representa um qubit individual no sistema quântico
#[derive(Debug, Clone)]
pub struct Qubit {
    pub id: usize,
    pub name: Option<String>,
}

impl Qubit {
    pub fn new(id: usize) -> Self {
        Qubit { id, name: None }
    }

    pub fn with_name(id: usize, name: String) -> Self {
        Qubit {
            id,
            name: Some(name),
        }
    }
}

/// Representa um registro de múltiplos qubits
#[derive(Debug, Clone)]
pub struct QReg {
    pub qubits: Vec<Qubit>,
}

impl QReg {
    pub fn new(size: usize) -> Self {
        let qubits = (0..size).map(Qubit::new).collect();
        QReg { qubits }
    }

    pub fn size(&self) -> usize {
        self.qubits.len()
    }

    pub fn get(&self, index: usize) -> Option<&Qubit> {
        self.qubits.get(index)
    }
}

/// Tipos de portas quânticas suportadas
#[derive(Debug, Clone, PartialEq)]
pub enum GateType {
    // Portas de um qubit
    X,
    Y,
    Z,
    H,
    S,
    T,
    Rx(f64),
    Ry(f64),
    Rz(f64),
    Phase(f64),

    // Portas de dois qubits
    CNOT,
    CZ,
    Swap,
    CPhase(f64),

    // Portas de três ou mais qubits
    Toffoli,
    Fredkin,
    MultiControlX(usize), // Número de controles

    // Portas customizadas
    Custom(String),
}

/// Representa uma operação quântica (porta) aplicada a um ou mais qubits
#[derive(Debug, Clone)]
pub struct Gate {
    pub gate_type: GateType,
    pub qubits: Vec<usize>, // IDs dos qubits afetados
    pub params: Vec<f64>,   // Parâmetros adicionais
}

impl Gate {
    pub fn new(gate_type: GateType, qubits: Vec<usize>) -> Self {
        Gate {
            gate_type,
            qubits,
            params: Vec::new(),
        }
    }

    pub fn with_params(gate_type: GateType, qubits: Vec<usize>, params: Vec<f64>) -> Self {
        Gate {
            gate_type,
            qubits,
            params,
        }
    }

    pub fn is_parameterized(&self) -> bool {
        matches!(
            self.gate_type,
            GateType::Rx(_)
                | GateType::Ry(_)
                | GateType::Rz(_)
                | GateType::Phase(_)
                | GateType::CPhase(_)
        )
    }
}

/// Representa um circuito quântico completo
#[derive(Debug, Clone)]
pub struct QuantumCircuit {
    pub qubits: usize,    // Número total de qubits
    pub gates: Vec<Gate>, // Sequência de portas
    pub name: Option<String>,
}

impl QuantumCircuit {
    pub fn try_new(n: usize) -> Result<Self, String> {
        if n == 0 {
            Err("Circuito sem qubits".into())
        } else {
            Ok(Self::new(n))
        }
    }
    pub fn num_qubits(&self) -> usize {
        self.qubits
    }
    pub fn num_gates(&self) -> usize {
        self.gates.len()
    }
    pub fn is_valid(&self) -> bool {
        self.qubits > 0 && self.gates.iter().all(|g| self.validate_gate(g).is_ok())
    }
    pub fn h(&mut self, q: usize) -> Result<(), String> {
        self.add_gate(Gate::new(GateType::H, vec![q]))
    }
    pub fn cnot(&mut self, a: usize, b: usize) -> Result<(), String> {
        self.add_gate(Gate::new(GateType::CNOT, vec![a, b]))
    }

    pub fn new(qubits: usize) -> Self {
        QuantumCircuit {
            qubits,
            gates: Vec::new(),
            name: None,
        }
    }

    pub fn with_name(qubits: usize, name: String) -> Self {
        QuantumCircuit {
            qubits,
            gates: Vec::new(),
            name: Some(name),
        }
    }

    pub fn add_gate(&mut self, gate: Gate) -> Result<(), String> {
        self.validate_gate(&gate)?;
        self.gates.push(gate);
        Ok(())
    }
    pub(crate) fn validate_gate(&self, gate: &Gate) -> Result<(), String> {
        for (i, q) in gate.qubits.iter().enumerate() {
            if gate.qubits[..i].contains(q) {
                return Err(format!("Qubit repetido: {q}"));
            }
        }
        // Validar se os qubits referenciados existem
        for &qubit_id in &gate.qubits {
            if qubit_id >= self.qubits {
                return Err(format!("Qubit com ID {} não existe no circuito", qubit_id));
            }
        }

        // Validar número de qubits para o tipo de porta
        let required_qubits = match gate.gate_type {
            GateType::X
            | GateType::Y
            | GateType::Z
            | GateType::H
            | GateType::S
            | GateType::T
            | GateType::Rx(_)
            | GateType::Ry(_)
            | GateType::Rz(_)
            | GateType::Phase(_) => 1,

            GateType::CNOT | GateType::CZ | GateType::Swap | GateType::CPhase(_) => 2,

            GateType::Toffoli | GateType::Fredkin => 3,

            GateType::MultiControlX(controls) => {
                controls.checked_add(1).ok_or("Controles demais")?
            }

            GateType::Custom(_) => 0, // Customizado pode ter qualquer número
        };

        if required_qubits > 0 && gate.qubits.len() != required_qubits {
            return Err(format!(
                "Porta {:?} requer {} qubits, mas {} foram fornecidos",
                gate.gate_type,
                required_qubits,
                gate.qubits.len()
            ));
        }

        Ok(())
    }

    pub fn depth(&self) -> usize {
        // Implementação simplificada da profundidade do circuito
        // Uma implementação mais precisa consideraria paralelismo
        self.gates.len()
    }

    pub fn to_qasm(&self) -> String {
        let mut qasm = String::from("OPENQASM 2.0;\ninclude \"qelib1.inc\";\n\n");

        // Declarar registros de qubits
        qasm.push_str(&format!("qreg q[{}];\n", self.qubits));

        // Adicionar portas
        for gate in &self.gates {
            match gate.gate_type {
                GateType::X => qasm.push_str(&format!("x q[{}];\n", gate.qubits[0])),
                GateType::Y => qasm.push_str(&format!("y q[{}];\n", gate.qubits[0])),
                GateType::Z => qasm.push_str(&format!("z q[{}];\n", gate.qubits[0])),
                GateType::H => qasm.push_str(&format!("h q[{}];\n", gate.qubits[0])),
                GateType::S => qasm.push_str(&format!("s q[{}];\n", gate.qubits[0])),
                GateType::T => qasm.push_str(&format!("t q[{}];\n", gate.qubits[0])),

                GateType::Rx(theta) => {
                    qasm.push_str(&format!("rx({}) q[{}];\n", theta, gate.qubits[0]))
                }
                GateType::Ry(theta) => {
                    qasm.push_str(&format!("ry({}) q[{}];\n", theta, gate.qubits[0]))
                }
                GateType::Rz(theta) => {
                    qasm.push_str(&format!("rz({}) q[{}];\n", theta, gate.qubits[0]))
                }
                GateType::Phase(phi) => {
                    qasm.push_str(&format!("p({}) q[{}];\n", phi, gate.qubits[0]))
                }

                GateType::CNOT => qasm.push_str(&format!(
                    "cx q[{}], q[{}];\n",
                    gate.qubits[0], gate.qubits[1]
                )),
                GateType::CZ => qasm.push_str(&format!(
                    "cz q[{}], q[{}];\n",
                    gate.qubits[0], gate.qubits[1]
                )),
                GateType::Swap => qasm.push_str(&format!(
                    "swap q[{}], q[{}];\n",
                    gate.qubits[0], gate.qubits[1]
                )),
                GateType::CPhase(phi) => qasm.push_str(&format!(
                    "cp({}) q[{}], q[{}];\n",
                    phi, gate.qubits[0], gate.qubits[1]
                )),

                GateType::Toffoli => qasm.push_str(&format!(
                    "ccx q[{}], q[{}], q[{}];\n",
                    gate.qubits[0], gate.qubits[1], gate.qubits[2]
                )),

                GateType::Fredkin => qasm.push_str(&format!(
                    "cswap q[{}], q[{}], q[{}];\n",
                    gate.qubits[0], gate.qubits[1], gate.qubits[2]
                )),

                // Casos mais complexos
                GateType::MultiControlX(_) => {
                    qasm.push_str(
                        "// Multi-controlled X gate (implementação personalizada necessária)\n",
                    );
                    // Implementação completa exigiria decomposição em portas básicas
                }

                GateType::Custom(ref name) => {
                    qasm.push_str(&format!("// Custom gate: {}\n", name));
                }
            }
        }

        qasm
    }
}

/// Representa um estado quântico (resultado de simulação)
#[derive(Debug, Clone)]
pub struct QuantumState {
    pub num_qubits: usize,
    pub amplitudes: Vec<(String, f64, f64)>, // (base state, real, imag)
}

impl QuantumState {
    pub fn num_qubits(&self) -> usize {
        self.num_qubits
    }
    pub fn new(num_qubits: usize) -> Self {
        // Estado inicial |0...0⟩
        let mut amplitudes = Vec::new();
        amplitudes.push((format!("{:0width$b}", 0, width = num_qubits), 1.0, 0.0));

        QuantumState {
            num_qubits,
            amplitudes,
        }
    }

    pub fn probability(&self, state: &str) -> f64 {
        for (basis, real, imag) in &self.amplitudes {
            if basis == state {
                return real * real + imag * imag;
            }
        }
        0.0
    }

    pub fn most_probable_state(&self) -> String {
        self.amplitudes
            .iter()
            .max_by(|(_, r1, i1), (_, r2, i2)| {
                let p1 = r1 * r1 + i1 * i1;
                let p2 = r2 * r2 + i2 * i2;
                p1.partial_cmp(&p2).unwrap()
            })
            .map(|(state, _, _)| state.clone())
            .unwrap_or_else(|| "0".repeat(self.num_qubits))
    }
}

/// Interface para simuladores quânticos
pub trait QuantumSimulator {
    fn run(&self, circuit: &QuantumCircuit) -> Result<QuantumState, String>;
    fn run_shots(
        &self,
        circuit: &QuantumCircuit,
        shots: usize,
    ) -> Result<HashMap<String, usize>, String>;
}

/// Simulador de vetor de estado básico
pub struct StateVectorSimulator;

/// Oráculo quântico para algoritmo de Grover
pub trait QuantumOracle {
    fn apply(&self, circuit: &mut QuantumCircuit, target_qubits: &[usize]);
    fn target_state(&self) -> Option<String>;
}

/// Oráculo simples que marca um estado específico
pub struct StateOracle {
    pub target: String,
}

impl QuantumOracle for StateOracle {
    fn apply(&self, circuit: &mut QuantumCircuit, target_qubits: &[usize]) {
        // Implementação simplificada para demonstração
        // Uma implementação real construiria o circuito para o oráculo

        // Adicionar comentário no circuito
        let custom_gate = Gate::new(
            GateType::Custom(format!("Oracle marking state |{}⟩", self.target)),
            target_qubits.to_vec(),
        );

        let _ = circuit.add_gate(custom_gate);
    }

    fn target_state(&self) -> Option<String> {
        Some(self.target.clone())
    }
}

/// Resultado de algoritmos quânticos
#[derive(Debug)]
pub struct QuantumResult {
    pub success: bool,
    pub result_state: Option<String>,
    pub probability: Option<f64>,
    pub measurements: Option<HashMap<String, usize>>,
    pub circuit: Option<QuantumCircuit>,
    pub error: Option<String>,
}

impl QuantumResult {
    pub fn success(state: String, probability: f64) -> Self {
        QuantumResult {
            success: true,
            result_state: Some(state),
            probability: Some(probability),
            measurements: None,
            circuit: None,
            error: None,
        }
    }

    pub fn with_measurements(
        state: String,
        probability: f64,
        measurements: HashMap<String, usize>,
    ) -> Self {
        QuantumResult {
            success: true,
            result_state: Some(state),
            probability: Some(probability),
            measurements: Some(measurements),
            circuit: None,
            error: None,
        }
    }

    pub fn with_circuit(state: String, probability: f64, circuit: QuantumCircuit) -> Self {
        QuantumResult {
            success: true,
            result_state: Some(state),
            probability: Some(probability),
            measurements: None,
            circuit: Some(circuit),
            error: None,
        }
    }

    pub fn error(message: String) -> Self {
        QuantumResult {
            success: false,
            result_state: None,
            probability: None,
            measurements: None,
            circuit: None,
            error: Some(message),
        }
    }
}

// Configurações para algoritmos quânticos
#[derive(Debug, Clone)]
pub struct QuantumConfig {
    pub shots: usize,
    pub optimization_level: usize,
    pub error_mitigation: bool,
    pub backend: String,
    pub extra_params: HashMap<String, String>,
}

impl Default for QuantumConfig {
    fn default() -> Self {
        QuantumConfig {
            shots: 1024,
            optimization_level: 1,
            error_mitigation: false,
            backend: "simulator".to_string(),
            extra_params: HashMap::new(),
        }
    }
}

// Trait para algoritmos quânticos
pub trait QuantumAlgorithm {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn run(&self, config: &QuantumConfig) -> Result<QuantumResult, String>;
}
