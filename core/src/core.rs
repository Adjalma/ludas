//! # Core Quantum Types and Operations
//!
//! Módulo central que define os tipos e operações fundamentais para programação quântica.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use thiserror::Error;

/// Qubit - unidade fundamental de informação quântica
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Qubit {
    /// ID único do qubit
    pub id: String,
    /// Estado do qubit (0, 1, ou superposição)
    pub state: QubitState,
    /// Metadados do qubit
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Estado de um qubit
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum QubitState {
    /// Estado |0⟩
    Zero,
    /// Estado |1⟩
    One,
    /// Superposição |ψ⟩ = α|0⟩ + β|1⟩
    Superposition {
        /// Amplitude do estado |0⟩
        alpha: num_complex::Complex64,
        /// Amplitude do estado |1⟩
        beta: num_complex::Complex64,
    },
}

/// Registro quântico - coleção de qubits
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QReg {
    /// ID único do registro
    pub id: String,
    /// Qubits no registro
    pub qubits: Vec<Qubit>,
    /// Tamanho do registro
    pub size: usize,
    /// Metadados do registro
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Tipos de portas quânticas
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GateType {
    /// Porta Hadamard
    H,
    /// Porta CNOT
    CNOT,
    /// Porta X (NOT)
    X,
    /// Porta Y
    Y,
    /// Porta Z
    Z,
    /// Rotação X
    Rx(f64),
    /// Rotação Y
    Ry(f64),
    /// Rotação Z
    Rz(f64),
    /// Porta de fase
    Phase(f64),
    /// Porta CZ
    CZ,
    /// Porta Swap
    Swap,
    /// Porta Toffoli
    Toffoli,
    /// Porta Fredkin
    Fredkin,
    /// Porta MultiControlX
    MultiControlX(Vec<usize>),
}

/// Porta quântica
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate {
    /// ID único da porta
    pub id: String,
    /// Tipo da porta
    pub gate_type: GateType,
    /// Qubits de controle
    pub control_qubits: Vec<usize>,
    /// Qubits alvo
    pub target_qubits: Vec<usize>,
    /// Parâmetros da porta
    pub parameters: HashMap<String, f64>,
    /// Metadados da porta
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Circuito quântico
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantumCircuit {
    /// ID único do circuito
    pub id: String,
    /// Nome do circuito
    pub name: String,
    /// Qubits do circuito
    pub qubits: Vec<Qubit>,
    /// Portas do circuito
    pub gates: Vec<Gate>,
    /// Tamanho do circuito
    pub size: usize,
    /// Metadados do circuito
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Estado quântico
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantumState {
    /// ID único do estado
    pub id: String,
    /// Amplitudes do estado
    pub amplitudes: Vec<num_complex::Complex64>,
    /// Número de qubits
    pub num_qubits: usize,
    /// Metadados do estado
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Trait para simuladores quânticos
pub trait QuantumSimulator: Send + Sync {
    /// Executa um circuito quântico
    fn execute_circuit(&self, circuit: &QuantumCircuit) -> Result<QuantumResult, QuantumError>;

    /// Simula um estado quântico
    fn simulate_state(&self, state: &QuantumState) -> Result<QuantumResult, QuantumError>;

    /// Mede um qubit
    fn measure_qubit(&self, qubit: &Qubit) -> Result<MeasurementResult, QuantumError>;

    /// Mede um registro quântico
    fn measure_register(&self, register: &QReg) -> Result<MeasurementResult, QuantumError>;
}

/// Simulador de vetor de estado
#[derive(Debug, Clone, Default)]
pub struct StateVectorSimulator {
    /// Configurações do simulador
    config: SimulatorConfig,
}

/// Configurações do simulador
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulatorConfig {
    /// Número máximo de qubits
    pub max_qubits: usize,
    /// Precisão numérica
    pub precision: f64,
    /// Habilitar otimizações
    pub enable_optimizations: bool,
    /// Habilitar paralelização
    pub enable_parallelization: bool,
    /// Número de threads
    pub num_threads: usize,
}

/// Trait para oráculos quânticos
pub trait QuantumOracle: Send + Sync {
    /// Aplica o oráculo a um estado
    fn apply(&self, state: &mut QuantumState) -> Result<(), QuantumError>;

    /// Verifica se o oráculo é aplicável
    fn is_applicable(&self, _state: &QuantumState) -> bool;
}

type OracleFn = dyn Fn(&mut QuantumState) -> Result<(), QuantumError> + Send + Sync;

/// Oráculo de estado
#[derive(Clone)]
pub struct StateOracle {
    /// Função do oráculo
    oracle_function: Arc<OracleFn>,
    /// Metadados do oráculo
    metadata: HashMap<String, serde_json::Value>,
}

/// Resultado de operação quântica
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum QuantumResult {
    /// Sucesso
    Success,
    /// Sucesso com resultado
    SuccessWithResult(serde_json::Value),
    /// Falha
    Failure(String),
    /// Falha com erro
    FailureWithError(QuantumError),
}

/// Resultado de medição
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasurementResult {
    /// Valor medido
    pub value: u64,
    /// Probabilidade
    pub probability: f64,
    /// Timestamp da medição
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp: time::OffsetDateTime,
    /// Metadados da medição
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Erro quântico
#[derive(Debug, Error, Clone, PartialEq, Serialize, Deserialize)]
pub enum QuantumError {
    /// Erro de validação
    #[error("Erro de validação: {0}")]
    Validation(String),

    /// Erro de simulação
    #[error("Erro de simulação: {0}")]
    Simulation(String),

    /// Erro de medição
    #[error("Erro de medição: {0}")]
    Measurement(String),

    /// Erro de circuito
    #[error("Erro de circuito: {0}")]
    Circuit(String),

    /// Erro de estado
    #[error("Erro de estado: {0}")]
    State(String),

    /// Erro de porta
    #[error("Erro de porta: {0}")]
    Gate(String),

    /// Erro interno
    #[error("Erro interno: {0}")]
    Internal(String),
}

/// Configurações quânticas
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct QuantumConfig {
    /// Configurações do simulador
    pub simulator: SimulatorConfig,
    /// Configurações de segurança
    pub security: SecurityConfig,
    /// Configurações de performance
    pub performance: PerformanceConfig,
    /// Configurações de logging
    pub logging: LoggingConfig,
}

/// Configurações de segurança
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecurityConfig {
    /// Habilitar validação de segurança
    pub enable_security_validation: bool,
    /// Habilitar criptografia
    pub enable_encryption: bool,
    /// Habilitar autenticação
    pub enable_authentication: bool,
    /// Habilitar autorização
    pub enable_authorization: bool,
    /// Habilitar auditoria
    pub enable_audit: bool,
}

/// Configurações de performance
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerformanceConfig {
    /// Habilitar cache
    pub enable_cache: bool,
    /// Habilitar paralelização
    pub enable_parallelization: bool,
    /// Número de threads
    pub num_threads: usize,
    /// Habilitar otimizações
    pub enable_optimizations: bool,
    /// Nível de otimização
    pub optimization_level: u8,
}

/// Configurações de logging
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Nível de log
    pub level: LogLevel,
    /// Habilitar logging de debug
    pub enable_debug: bool,
    /// Habilitar logging de performance
    pub enable_performance_logging: bool,
    /// Habilitar logging de segurança
    pub enable_security_logging: bool,
}

/// Níveis de log
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogLevel {
    /// Trace
    Trace,
    /// Debug
    Debug,
    /// Info
    Info,
    /// Warn
    Warn,
    /// Error
    Error,
}

/// Trait para algoritmos quânticos
pub trait QuantumAlgorithm: Send + Sync {
    /// Nome do algoritmo
    fn name(&self) -> &str;

    /// Executa o algoritmo
    fn execute(&self, input: &QuantumState) -> Result<QuantumResult, QuantumError>;

    /// Valida a entrada
    fn validate_input(&self, input: &QuantumState) -> Result<(), QuantumError>;

    /// Obtém a complexidade do algoritmo
    fn complexity(&self) -> AlgorithmComplexity;
}

/// Complexidade de algoritmo
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlgorithmComplexity {
    /// Complexidade temporal
    pub time_complexity: String,
    /// Complexidade espacial
    pub space_complexity: String,
    /// Complexidade de portas
    pub gate_complexity: String,
}

/// Trait para backends quânticos
pub trait QuantumBackend: Send + Sync {
    /// Nome do backend
    fn name(&self) -> &str;

    /// Executa um circuito
    fn execute_circuit(&self, circuit: &QuantumCircuit) -> Result<QuantumResult, QuantumError>;

    /// Obtém informações do backend
    fn get_info(&self) -> BackendInfo;

    /// Verifica se o backend está disponível
    fn is_available(&self) -> bool;
}

/// Informações do backend
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackendInfo {
    /// Nome do backend
    pub name: String,
    /// Versão
    pub version: String,
    /// Número máximo de qubits
    pub max_qubits: usize,
    /// Tipos de portas suportadas
    pub supported_gates: Vec<GateType>,
    /// Capacidades
    pub capabilities: Vec<String>,
}

impl Qubit {
    /// Cria um novo qubit
    pub fn new(id: String, state: QubitState) -> Self {
        Self {
            id,
            state,
            metadata: HashMap::new(),
        }
    }

    /// Cria um qubit no estado |0⟩
    pub fn zero(id: String) -> Self {
        Self::new(id, QubitState::Zero)
    }

    /// Cria um qubit no estado |1⟩
    pub fn one(id: String) -> Self {
        Self::new(id, QubitState::One)
    }

    /// Cria um qubit em superposição
    pub fn superposition(
        id: String,
        alpha: num_complex::Complex64,
        beta: num_complex::Complex64,
    ) -> Self {
        Self::new(id, QubitState::Superposition { alpha, beta })
    }
}

impl QReg {
    /// Cria um novo registro quântico
    pub fn new(id: String, size: usize) -> Self {
        let mut qubits = Vec::new();
        for i in 0..size {
            qubits.push(Qubit::zero(format!("{}_{}", id, i)));
        }

        Self {
            id,
            qubits,
            size,
            metadata: HashMap::new(),
        }
    }

    /// Adiciona um qubit ao registro
    pub fn add_qubit(&mut self, qubit: Qubit) {
        self.qubits.push(qubit);
        self.size = self.qubits.len();
    }

    /// Remove um qubit do registro
    pub fn remove_qubit(&mut self, index: usize) -> Option<Qubit> {
        if index < self.qubits.len() {
            let qubit = self.qubits.remove(index);
            self.size = self.qubits.len();
            Some(qubit)
        } else {
            None
        }
    }
}

impl QuantumCircuit {
    /// Cria um novo circuito quântico
    pub fn new(id: String, name: String, num_qubits: usize) -> Self {
        let mut qubits = Vec::new();
        for i in 0..num_qubits {
            qubits.push(Qubit::zero(format!("q{}", i)));
        }

        Self {
            id,
            name,
            qubits,
            gates: Vec::new(),
            size: num_qubits,
            metadata: HashMap::new(),
        }
    }

    /// Adiciona uma porta ao circuito
    pub fn add_gate(&mut self, gate: Gate) {
        self.gates.push(gate);
    }

    /// Remove uma porta do circuito
    pub fn remove_gate(&mut self, index: usize) -> Option<Gate> {
        if index < self.gates.len() {
            Some(self.gates.remove(index))
        } else {
            None
        }
    }
}

impl StateVectorSimulator {
    /// Cria um novo simulador
    pub fn new(config: SimulatorConfig) -> Self {
        Self { config }
    }
}

impl QuantumSimulator for StateVectorSimulator {
    fn execute_circuit(&self, circuit: &QuantumCircuit) -> Result<QuantumResult, QuantumError> {
        Err(QuantumError::Simulation(format!(
            "Use sentinela_quantum para executar {}",
            circuit.name
        )))
    }
    fn simulate_state(&self, _state: &QuantumState) -> Result<QuantumResult, QuantumError> {
        Err(QuantumError::Simulation(
            "Simulação de estado inicial arbitrário indisponível".into(),
        ))
    }
    fn measure_qubit(&self, qubit: &Qubit) -> Result<MeasurementResult, QuantumError> {
        let p = match qubit.state {
            QubitState::Zero => 0.,
            QubitState::One => 1.,
            QubitState::Superposition { alpha, beta } => {
                let norm = alpha.norm_sqr() + beta.norm_sqr();
                if !norm.is_finite() || norm == 0. || (norm - 1.).abs() > self.config.precision {
                    return Err(QuantumError::State("Amplitudes sem normalização".into()));
                }
                beta.norm_sqr() / norm
            }
        };
        let value = u64::from(rand::random::<f64>() < p);
        Ok(MeasurementResult {
            value,
            probability: if value == 1 { p } else { 1. - p },
            timestamp: time::OffsetDateTime::now_utc(),
            metadata: HashMap::new(),
        })
    }

    fn measure_register(&self, register: &QReg) -> Result<MeasurementResult, QuantumError> {
        // Implementação simplificada
        // Em produção, implementar medição real
        if register.qubits.len() > 64 {
            return Err(QuantumError::Measurement(
                "Registro maior que 64 bits".into(),
            ));
        }
        let mut probability = 1.;
        let mut value = 0u64;
        for (i, qubit) in register.qubits.iter().enumerate() {
            let measurement = self.measure_qubit(qubit)?;
            probability *= measurement.probability;
            value |= measurement.value << i;
        }

        Ok(MeasurementResult {
            value,
            probability,
            timestamp: time::OffsetDateTime::now_utc(),
            metadata: HashMap::new(),
        })
    }
}

impl StateOracle {
    /// Cria um novo oráculo
    pub fn new<F>(oracle_function: F) -> Self
    where
        F: Fn(&mut QuantumState) -> Result<(), QuantumError> + Send + Sync + 'static,
    {
        Self {
            oracle_function: Arc::new(oracle_function),
            metadata: HashMap::new(),
        }
    }
}

impl QuantumOracle for StateOracle {
    fn apply(&self, state: &mut QuantumState) -> Result<(), QuantumError> {
        (self.oracle_function)(state)
    }

    fn is_applicable(&self, _state: &QuantumState) -> bool {
        // Implementação simplificada
        // Em produção, implementar verificação real
        true
    }
}

impl Default for SimulatorConfig {
    fn default() -> Self {
        Self {
            max_qubits: 32,
            precision: 1e-10,
            enable_optimizations: true,
            enable_parallelization: true,
            num_threads: num_cpus::get(),
        }
    }
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            enable_security_validation: true,
            enable_encryption: true,
            enable_authentication: true,
            enable_authorization: true,
            enable_audit: true,
        }
    }
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            enable_cache: true,
            enable_parallelization: true,
            num_threads: num_cpus::get(),
            enable_optimizations: true,
            optimization_level: 2,
        }
    }
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            enable_debug: false,
            enable_performance_logging: true,
            enable_security_logging: true,
        }
    }
}

impl std::fmt::Debug for StateOracle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateOracle")
            .field("metadata", &self.metadata)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_reads_rc1_timestamp() {
        let old = r#"{"value":1,"probability":0.5,"timestamp":"2026-12-17T13:22:13.123456789Z","metadata":{}}"#;
        let measurement: MeasurementResult = serde_json::from_str(old).unwrap();
        assert_eq!(measurement.timestamp.nanosecond(), 123456789);
        assert_eq!(serde_json::to_string(&measurement).unwrap(), old);
    }

    #[test]
    fn test_qubit_creation() {
        let qubit = Qubit::zero("q0".to_string());
        assert_eq!(qubit.id, "q0");
        assert_eq!(qubit.state, QubitState::Zero);
    }

    #[test]
    fn test_qubit_superposition() {
        let alpha = num_complex::Complex64::new(0.707, 0.0);
        let beta = num_complex::Complex64::new(0.0, 0.707);
        let qubit = Qubit::superposition("q0".to_string(), alpha, beta);
        assert_eq!(qubit.id, "q0");
        match qubit.state {
            QubitState::Superposition { alpha: a, beta: b } => {
                assert_eq!(a, alpha);
                assert_eq!(b, beta);
            }
            _ => panic!("Expected superposition state"),
        }
    }

    #[test]
    fn test_register_creation() {
        let register = QReg::new("reg0".to_string(), 3);
        assert_eq!(register.id, "reg0");
        assert_eq!(register.size, 3);
        assert_eq!(register.qubits.len(), 3);
    }

    #[test]
    fn test_circuit_creation() {
        let circuit = QuantumCircuit::new("circ0".to_string(), "Test Circuit".to_string(), 2);
        assert_eq!(circuit.id, "circ0");
        assert_eq!(circuit.name, "Test Circuit");
        assert_eq!(circuit.size, 2);
        assert_eq!(circuit.qubits.len(), 2);
        assert_eq!(circuit.gates.len(), 0);
    }

    #[test]
    fn test_simulator_config_default() {
        let config = SimulatorConfig::default();
        assert_eq!(config.max_qubits, 32);
        assert_eq!(config.precision, 1e-10);
        assert!(config.enable_optimizations);
        assert!(config.enable_parallelization);
        assert_eq!(config.num_threads, num_cpus::get());
    }

    #[test]
    fn test_quantum_config_default() {
        let config = QuantumConfig::default();
        assert_eq!(config.simulator.max_qubits, 32);
        assert!(config.security.enable_security_validation);
        assert!(config.performance.enable_cache);
        assert_eq!(config.logging.level, LogLevel::Info);
    }
}
