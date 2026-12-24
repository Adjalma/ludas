//! Compilador e simulador local de circuitos Sentinela.
pub mod compiler;
pub mod core;
pub mod demo;
pub mod playground;
mod simulator;
#[cfg(test)]
mod tests;
pub mod types {
    pub use num_complex::Complex64;
    pub struct ClassicalRegister(Vec<bool>);
    impl ClassicalRegister {
        pub fn new(size: usize) -> Self {
            Self(vec![false; size])
        }
        pub fn size(&self) -> usize {
            self.0.len()
        }
    }
}
pub mod prelude {
    pub use crate::{compiler::QuantumCompiler, core::*, types::*};
}

pub fn init() -> Result<(), Box<dyn std::error::Error>> {
    let _ = rand::thread_rng();
    Ok(())
}
/// Informações sobre a versão da biblioteca
pub fn version_info() -> VersionInfo {
    VersionInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        git_hash: option_env!("GIT_HASH").unwrap_or("unknown").to_string(),
        build_date: option_env!("BUILD_DATE").unwrap_or("unknown").to_string(),
        features: get_enabled_features(),
    }
}

/// Informações sobre a versão
#[derive(Debug, Clone)]
pub struct VersionInfo {
    /// Versão da biblioteca
    pub version: String,
    /// Hash do commit Git
    pub git_hash: String,
    /// Data de compilação
    pub build_date: String,
    /// Features habilitadas
    pub features: Vec<String>,
}

fn get_enabled_features() -> Vec<String> {
    vec!["local-simulator".into()]
}
// Testes de integração
#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::prelude::*;

    #[test]
    fn test_library_initialization() {
        assert!(init().is_ok());
    }

    #[test]
    fn test_version_info() {
        let version = version_info();
        assert!(!version.version.is_empty());
        assert!(!version.features.is_empty());
    }

    #[test]
    fn test_basic_circuit_creation() {
        let circuit = QuantumCircuit::new(2);
        assert_eq!(circuit.num_qubits(), 2);
        assert_eq!(circuit.num_gates(), 0);
    }

    #[test]
    fn test_bell_state_circuit() {
        let mut circuit = QuantumCircuit::new(2);
        circuit.h(0).unwrap();
        circuit.cnot(0, 1).unwrap();

        assert_eq!(circuit.num_gates(), 2);
    }
}
