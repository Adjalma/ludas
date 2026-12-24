//! # Tipos Quânticos
//!
//! Definições de tipos específicos para programação quântica.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Complexo quântico
pub type QuantumComplex = num_complex::Complex64;

/// Matriz quântica
pub type QuantumMatrix = nalgebra::DMatrix<QuantumComplex>;

/// Vetor quântico
pub type QuantumVector = nalgebra::DVector<QuantumComplex>;

/// Estado quântico puro
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PureState {
    /// Amplitudes do estado
    pub amplitudes: Vec<QuantumComplex>,
    /// Número de qubits
    pub num_qubits: usize,
}

/// Estado quântico misto (matriz de densidade)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixedState {
    /// Matriz de densidade
    pub density_matrix: QuantumMatrix,
    /// Número de qubits
    pub num_qubits: usize,
}

/// Porta quântica parametrizada
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParametricGate {
    /// Nome da porta
    pub name: String,
    /// Parâmetros
    pub parameters: Vec<f64>,
    /// Qubits de controle
    pub control_qubits: Vec<usize>,
    /// Qubits alvo
    pub target_qubits: Vec<usize>,
}

/// Erro de tipo quântico
#[derive(Debug, Error)]
pub enum QuantumTypeError {
    /// Dimensão inválida
    #[error("Dimensão inválida: {0}")]
    InvalidDimension(usize),

    /// Estado inválido
    #[error("Estado inválido: {0}")]
    InvalidState(String),

    /// Parâmetro inválido
    #[error("Parâmetro inválido: {0}")]
    InvalidParameter(String),
}

impl PureState {
    /// Cria um novo estado puro
    pub fn new(amplitudes: Vec<QuantumComplex>) -> Result<Self, QuantumTypeError> {
        if amplitudes.is_empty() {
            return Err(QuantumTypeError::InvalidState(
                "Amplitudes não podem estar vazias".to_string(),
            ));
        }

        let num_qubits = (amplitudes.len() as f64).log2() as usize;
        if 2usize.pow(num_qubits as u32) != amplitudes.len() {
            return Err(QuantumTypeError::InvalidDimension(amplitudes.len()));
        }

        Ok(Self {
            amplitudes,
            num_qubits,
        })
    }

    /// Normaliza o estado
    pub fn normalize(&mut self) {
        let norm = self
            .amplitudes
            .iter()
            .map(|a| a.norm_sqr())
            .sum::<f64>()
            .sqrt();

        if norm > 0.0 {
            for amplitude in &mut self.amplitudes {
                *amplitude /= norm;
            }
        }
    }
}

impl MixedState {
    /// Cria um novo estado misto
    pub fn new(density_matrix: QuantumMatrix) -> Result<Self, QuantumTypeError> {
        let num_qubits = (density_matrix.nrows() as f64).log2() as usize;
        if 2usize.pow(num_qubits as u32) != density_matrix.nrows() {
            return Err(QuantumTypeError::InvalidDimension(density_matrix.nrows()));
        }

        Ok(Self {
            density_matrix,
            num_qubits,
        })
    }
}
