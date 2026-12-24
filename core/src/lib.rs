//! # Sentinela Core
//!
//! Núcleo da biblioteca quântica para a linguagem Sentinela.
//!
//! Este crate fornece as funcionalidades fundamentais para programação quântica,
//! incluindo tipos básicos, algoritmos, simulação e otimizações de performance.

#![warn(rustdoc::missing_crate_level_docs)]

pub mod algorithms;
pub mod backends;
pub mod core;
pub mod performance;
pub mod security;
pub mod simulation;
pub mod types;

// Re-exportações comuns para facilitar o uso
pub mod prelude {
    pub use super::algorithms::*;
    pub use super::backends::*;
    pub use super::core::*;
    pub use super::security::{
        QuantumSecurityManager, SecurityAction, SecurityConfig as PolicyConfig, SecurityError,
        SecurityPolicy, SecurityRule, SecuritySeverity,
    };
    pub use super::simulation::*;
    pub use super::types::*;
}
pub use core::*;
