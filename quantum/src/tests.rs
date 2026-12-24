//! Testes de integração para a biblioteca Sentinela Quântica

use crate::core::*;
use crate::types::*;

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn test_basic_quantum_circuit() {
        // Teste básico de criação de circuito
        let circuit = QuantumCircuit::new(2);
        assert_eq!(circuit.num_qubits(), 2);
        assert_eq!(circuit.num_gates(), 0);
    }

    #[test]
    fn test_quantum_state_creation() {
        // Teste de criação de estado quântico
        let state = QuantumState::new(1);
        assert_eq!(state.num_qubits(), 1);
    }

    #[test]
    fn test_complex_number_operations() {
        // Teste de operações com números complexos
        let c1 = Complex64::new(1.0, 0.0);
        let c2 = Complex64::new(0.0, 1.0);
        let result = c1 + c2;

        assert_eq!(result.re, 1.0);
        assert_eq!(result.im, 1.0);
    }

    #[test]
    fn test_qubit_register() {
        // Teste de registro de qubits
        let qreg = QReg::new(3);
        assert_eq!(qreg.size(), 3);
    }

    #[test]
    fn test_classical_register() {
        // Teste de registro clássico
        let creg = ClassicalRegister::new(3);
        assert_eq!(creg.size(), 3);
    }
}

// Testes de performance básicos
#[cfg(test)]
mod performance_tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn test_circuit_creation_performance() {
        let start = Instant::now();

        for _ in 0..1000 {
            let _circuit = QuantumCircuit::new(10);
        }

        let duration = start.elapsed();
        println!("Criação de 1000 circuitos: {:?}", duration);

        // Deve ser rápido (menos de 1 segundo)
        assert!(duration.as_secs() < 1);
    }

    #[test]
    fn test_state_vector_performance() {
        let start = Instant::now();

        for _ in 0..100 {
            let _state = QuantumState::new(5); // 32 amplitudes
        }

        let duration = start.elapsed();
        println!("Criação de 100 estados de 5 qubits: {:?}", duration);

        // Deve ser rápido
        assert!(duration.as_millis() < 1000);
    }
}

// Testes de compatibilidade
#[cfg(test)]
mod compatibility_tests {
    use super::*;

    #[test]
    fn test_thread_safety() {
        use std::sync::Arc;
        use std::thread;

        let circuit = Arc::new(QuantumCircuit::new(2));
        let mut handles = vec![];

        for _ in 0..10 {
            let circuit_clone = Arc::clone(&circuit);
            let handle = thread::spawn(move || {
                // Operações thread-safe
                assert_eq!(circuit_clone.num_qubits(), 2);
            });
            handles.push(handle);
        }

        for handle in handles {
            handle.join().unwrap();
        }
    }

    #[test]
    fn test_serialization_compatibility() {
        // Teste básico de serialização (se implementado)
        let circuit = QuantumCircuit::new(3);

        // Por enquanto, apenas verificar que o circuito é válido
        assert!(circuit.is_valid());
    }
}

// Testes de regressão
#[cfg(test)]
mod regression_tests {
    use super::*;

    #[test]
    fn repeated_circuits_do_not_share_gates() {
        for _ in 0..1000 {
            let mut circuit = QuantumCircuit::new(5);
            assert_eq!(circuit.num_gates(), 0);
            circuit.h(1).unwrap();
            assert_eq!(circuit.num_gates(), 1);
        }
    }
    #[test]
    fn test_error_handling() {
        // Teste de tratamento de erros
        let result = QuantumCircuit::try_new(0); // Circuito inválido
        assert!(result.is_err());
    }
}
