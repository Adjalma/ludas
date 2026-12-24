//! # Otimizações de Performance
//!
//! Módulo dedicado a otimizações de performance para operações quânticas,
//! incluindo cache, paralelização, otimização de circuitos e gerenciamento de memória.

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;
use tracing::info;

use crate::{QuantumBackend, QuantumCircuit, QuantumResult, QuantumState};

/// Gerenciador de performance
pub struct PerformanceManager {
    /// Configurações de performance
    config: PerformanceConfig,
    /// Pool de threads
    thread_pool: Arc<rayon::ThreadPool>,
    /// Métricas de performance
    metrics: Arc<DashMap<String, PerformanceMetric>>,
    /// Profiler
    profiler: Option<Arc<QuantumProfiler>>,
}

/// Configurações de performance
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceConfig {
    /// Habilitar cache de circuitos
    pub enable_circuit_cache: bool,
    /// TTL do cache de circuitos (em segundos)
    pub circuit_cache_ttl_seconds: u64,
    /// Tamanho máximo do cache de circuitos
    pub max_circuit_cache_size: usize,
    /// Habilitar cache de estados
    pub enable_state_cache: bool,
    /// TTL do cache de estados (em segundos)
    pub state_cache_ttl_seconds: u64,
    /// Tamanho máximo do cache de estados
    pub max_state_cache_size: usize,
    /// Número de threads para paralelização
    pub num_threads: usize,
    /// Habilitar paralelização automática
    pub enable_auto_parallelization: bool,
    /// Limite de paralelização (número de qubits)
    pub parallelization_threshold: usize,
    /// Habilitar otimização de circuitos
    pub enable_circuit_optimization: bool,
    /// Nível de otimização
    pub optimization_level: OptimizationLevel,
    /// Habilitar compressão de memória
    pub enable_memory_compression: bool,
    /// Algoritmo de compressão
    pub compression_algorithm: CompressionAlgorithm,
    /// Habilitar profiling
    pub enable_profiling: bool,
    /// Habilitar métricas detalhadas
    pub enable_detailed_metrics: bool,
    /// Intervalo de coleta de métricas (em segundos)
    pub metrics_collection_interval_seconds: u64,
}

/// Níveis de otimização
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OptimizationLevel {
    /// Sem otimização
    None,
    /// Otimização básica
    Basic,
    /// Otimização agressiva
    Aggressive,
    /// Otimização máxima
    Maximum,
}

/// Algoritmos de compressão
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompressionAlgorithm {
    /// Sem compressão
    None,
    /// LZ4
    Lz4,
    /// Gzip
    Gzip,
    /// Zstd
    Zstd,
    /// Brotli
    Brotli,
}

/// Circuito em cache
#[derive(Debug, Clone)]
pub struct CachedCircuit {
    /// Circuito
    pub circuit: QuantumCircuit,
    /// Timestamp de cache
    pub cached_at: Instant,
    /// TTL
    pub ttl: Duration,
    /// Tamanho em bytes
    pub size_bytes: usize,
    /// Número de acessos
    pub access_count: u64,
}

/// Estado em cache
#[derive(Debug, Clone)]
pub struct CachedState {
    /// Estado
    pub state: QuantumState,
    /// Timestamp de cache
    pub cached_at: Instant,
    /// TTL
    pub ttl: Duration,
    /// Tamanho em bytes
    pub size_bytes: usize,
    /// Número de acessos
    pub access_count: u64,
}

/// Métrica de performance
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceMetric {
    /// Nome da métrica
    pub name: String,
    /// Valor da métrica
    pub value: f64,
    /// Unidade
    pub unit: String,
    /// Timestamp
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp: time::OffsetDateTime,
    /// Tags
    pub tags: HashMap<String, String>,
}

/// Profiler quântico
pub struct QuantumProfiler {
    /// Configurações do profiler
    config: ProfilerConfig,
    /// Eventos de profiling
    events: Arc<DashMap<String, ProfilerEvent>>,
    /// Estatísticas
    statistics: Arc<DashMap<String, ProfilerStatistics>>,
}

/// Configurações do profiler
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfilerConfig {
    /// Habilitar profiling de circuitos
    pub enable_circuit_profiling: bool,
    /// Habilitar profiling de estados
    pub enable_state_profiling: bool,
    /// Habilitar profiling de operações
    pub enable_operation_profiling: bool,
    /// Habilitar profiling de memória
    pub enable_memory_profiling: bool,
    /// Habilitar profiling de CPU
    pub enable_cpu_profiling: bool,
    /// Intervalo de coleta (em milissegundos)
    pub collection_interval_ms: u64,
    /// Tamanho máximo do buffer de eventos
    pub max_event_buffer_size: usize,
}

/// Evento de profiling
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfilerEvent {
    /// ID do evento
    pub id: String,
    /// Tipo do evento
    pub event_type: ProfilerEventType,
    /// Nome do evento
    pub name: String,
    /// Timestamp de início
    #[serde(with = "time::serde::rfc3339")]
    pub start_time: time::OffsetDateTime,
    /// Timestamp de fim
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub end_time: Option<time::OffsetDateTime>,
    /// Duração
    pub duration: Option<Duration>,
    /// Dados do evento
    pub data: HashMap<String, serde_json::Value>,
    /// Thread ID
    pub thread_id: Option<u64>,
}

/// Tipos de eventos de profiling
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfilerEventType {
    /// Execução de circuito
    CircuitExecution,
    /// Aplicação de porta
    GateApplication,
    /// Medição
    Measurement,
    /// Simulação
    Simulation,
    /// Otimização
    Optimization,
    /// Cache hit
    CacheHit,
    /// Cache miss
    CacheMiss,
    /// Operação de memória
    MemoryOperation,
    /// Operação de CPU
    CpuOperation,
}

/// Estatísticas do profiler
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfilerStatistics {
    /// Nome da estatística
    pub name: String,
    /// Valor mínimo
    pub min_value: f64,
    /// Valor máximo
    pub max_value: f64,
    /// Valor médio
    pub avg_value: f64,
    /// Valor mediano
    pub median_value: f64,
    /// Desvio padrão
    pub std_deviation: f64,
    /// Número de amostras
    pub sample_count: u64,
    /// Percentis
    pub percentiles: HashMap<u8, f64>,
}

/// Otimizador de circuitos
pub struct CircuitOptimizer {
    /// Configurações de otimização
    config: OptimizationConfig,
    /// Regras de otimização
    optimization_rules: Vec<Box<dyn OptimizationRule>>,
}

/// Configurações de otimização
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationConfig {
    /// Habilitar otimização de portas
    pub enable_gate_optimization: bool,
    /// Habilitar otimização de qubits
    pub enable_qubit_optimization: bool,
    /// Habilitar otimização de medições
    pub enable_measurement_optimization: bool,
    /// Habilitar otimização de circuitos
    pub enable_circuit_optimization: bool,
    /// Nível de otimização
    pub optimization_level: OptimizationLevel,
    /// Limite de iterações
    pub max_iterations: u32,
    /// Tolerância de convergência
    pub convergence_tolerance: f64,
}

/// Trait para regras de otimização
pub trait OptimizationRule: Send + Sync {
    /// Nome da regra
    fn name(&self) -> &str;

    /// Aplica a regra de otimização
    fn apply(&self, circuit: &mut QuantumCircuit) -> Result<bool, PerformanceError>;

    /// Verifica se a regra é aplicável
    fn is_applicable(&self, circuit: &QuantumCircuit) -> bool;
}

/// Gerenciador de memória
pub struct MemoryManager {
    /// Configurações de memória
    config: MemoryConfig,
    /// Pool de memória
    memory_pool: Arc<MemoryPool>,
    /// Alocador de memória
    allocator: Arc<dyn MemoryAllocator>,
    /// Monitor de memória
    monitor: Arc<MemoryMonitor>,
}

/// Configurações de memória
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryConfig {
    /// Tamanho máximo da memória (em bytes)
    pub max_memory_bytes: usize,
    /// Tamanho do pool de memória (em bytes)
    pub pool_size_bytes: usize,
    /// Habilitar compressão de memória
    pub enable_memory_compression: bool,
    /// Algoritmo de compressão
    pub compression_algorithm: CompressionAlgorithm,
    /// Habilitar garbage collection
    pub enable_garbage_collection: bool,
    /// Intervalo de garbage collection (em segundos)
    pub gc_interval_seconds: u64,
    /// Habilitar monitoramento de memória
    pub enable_memory_monitoring: bool,
}

/// Pool de memória
pub struct MemoryPool {
    /// Blocos de memória
    blocks: Vec<MemoryBlock>,
    /// Blocos livres
    free_blocks: Vec<usize>,
    /// Blocos alocados
    allocated_blocks: HashMap<usize, MemoryBlockInfo>,
}

/// Bloco de memória
#[derive(Debug, Clone)]
pub struct MemoryBlock {
    /// ID do bloco
    pub id: usize,
    /// Dados do bloco
    pub data: Vec<u8>,
    /// Tamanho do bloco
    pub size: usize,
    /// Se está alocado
    pub allocated: bool,
}

/// Informações do bloco de memória
#[derive(Debug, Clone)]
pub struct MemoryBlockInfo {
    /// ID do bloco
    pub block_id: usize,
    /// Tamanho alocado
    pub allocated_size: usize,
    /// Timestamp de alocação
    pub allocated_at: time::OffsetDateTime,
    /// Referências
    pub references: u32,
}

/// Trait para alocador de memória
pub trait MemoryAllocator: Send + Sync {
    /// Aloca memória
    fn allocate(&self, size: usize) -> Result<MemoryBlock, PerformanceError>;

    /// Desaloca memória
    fn deallocate(&self, block_id: usize) -> Result<(), PerformanceError>;

    /// Reallococa memória
    fn reallocate(&self, block_id: usize, new_size: usize)
        -> Result<MemoryBlock, PerformanceError>;
}

/// Monitor de memória
pub struct MemoryMonitor {
    /// Configurações do monitor
    config: MemoryMonitorConfig,
    /// Estatísticas de memória
    statistics: Arc<DashMap<String, MemoryStatistics>>,
    /// Alertas de memória
    alerts: Vec<MemoryAlert>,
}

/// Configurações do monitor de memória
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryMonitorConfig {
    /// Habilitar monitoramento
    pub enable_monitoring: bool,
    /// Intervalo de coleta (em segundos)
    pub collection_interval_seconds: u64,
    /// Limite de uso de memória (em percentual)
    pub memory_usage_limit_percent: f64,
    /// Habilitar alertas
    pub enable_alerts: bool,
    /// Lista de emails para alertas
    pub alert_emails: Vec<String>,
}

/// Estatísticas de memória
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryStatistics {
    /// Uso total de memória (em bytes)
    pub total_memory_usage: usize,
    /// Uso de memória por categoria
    pub memory_usage_by_category: HashMap<String, usize>,
    /// Número de alocações
    pub allocation_count: u64,
    /// Número de desalocações
    pub deallocation_count: u64,
    /// Tamanho médio de alocação
    pub average_allocation_size: f64,
    /// Timestamp
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp: time::OffsetDateTime,
}

/// Alerta de memória
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryAlert {
    /// Tipo de alerta
    pub alert_type: MemoryAlertType,
    /// Mensagem do alerta
    pub message: String,
    /// Severidade
    pub severity: AlertSeverity,
    /// Timestamp
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp: time::OffsetDateTime,
    /// Dados do alerta
    pub data: HashMap<String, serde_json::Value>,
}

/// Tipos de alertas de memória
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryAlertType {
    /// Uso alto de memória
    HighMemoryUsage,
    /// Vazamento de memória
    MemoryLeak,
    /// Falha de alocação
    AllocationFailure,
    /// Fragmentação de memória
    MemoryFragmentation,
}

/// Severidade do alerta
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertSeverity {
    /// Informativo
    Info,
    /// Aviso
    Warning,
    /// Erro
    Error,
    /// Crítico
    Critical,
}

/// Erro de performance
#[derive(Debug, Error)]
pub enum PerformanceError {
    /// Erro de cache
    #[error("Erro de cache: {0}")]
    Cache(String),

    /// Erro de paralelização
    #[error("Erro de paralelização: {0}")]
    Parallelization(String),

    /// Erro de otimização
    #[error("Erro de otimização: {0}")]
    Optimization(String),

    /// Erro de memória
    #[error("Erro de memória: {0}")]
    Memory(String),

    /// Erro de profiling
    #[error("Erro de profiling: {0}")]
    Profiling(String),

    /// Erro interno
    #[error("Erro interno: {0}")]
    Internal(String),
}

impl QuantumProfiler {
    pub fn config(&self) -> &ProfilerConfig {
        &self.config
    }
    pub fn statistics(&self) -> &DashMap<String, ProfilerStatistics> {
        &self.statistics
    }
}
impl CircuitOptimizer {
    pub fn config(&self) -> &OptimizationConfig {
        &self.config
    }
    pub fn rules(&self) -> &[Box<dyn OptimizationRule>] {
        &self.optimization_rules
    }
}
impl MemoryManager {
    pub fn config(&self) -> &MemoryConfig {
        &self.config
    }
    pub fn pool(&self) -> &MemoryPool {
        &self.memory_pool
    }
    pub fn allocator(&self) -> &dyn MemoryAllocator {
        self.allocator.as_ref()
    }
    pub fn monitor(&self) -> &MemoryMonitor {
        &self.monitor
    }
}
impl MemoryPool {
    pub fn blocks(&self) -> &[MemoryBlock] {
        &self.blocks
    }
    pub fn free_count(&self) -> usize {
        self.free_blocks.len()
    }
    pub fn allocated_count(&self) -> usize {
        self.allocated_blocks.len()
    }
}
impl MemoryMonitor {
    pub fn config(&self) -> &MemoryMonitorConfig {
        &self.config
    }
    pub fn alerts(&self) -> &[MemoryAlert] {
        &self.alerts
    }
    pub fn statistics(&self) -> &DashMap<String, MemoryStatistics> {
        &self.statistics
    }
}
impl Default for PerformanceManager {
    fn default() -> Self {
        Self::new()
    }
}
impl PerformanceManager {
    /// Cria um novo gerenciador de performance
    pub fn new() -> Self {
        Self {
            config: PerformanceConfig::default(),
            thread_pool: Arc::new(rayon::ThreadPoolBuilder::new().build().unwrap()),
            metrics: Arc::new(DashMap::new()),
            profiler: None,
        }
    }

    /// Cria um novo gerenciador com configurações personalizadas
    pub fn with_config(config: PerformanceConfig) -> Self {
        let thread_pool = Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(config.num_threads)
                .build()
                .unwrap(),
        );

        Self {
            config,
            thread_pool,
            metrics: Arc::new(DashMap::new()),
            profiler: None,
        }
    }

    /// Inicializa o gerenciador
    pub fn initialize(&mut self) -> Result<(), PerformanceError> {
        // Inicializar profiler se habilitado
        if self.config.enable_profiling {
            let profiler_config = ProfilerConfig::default();
            self.profiler = Some(Arc::new(QuantumProfiler::new(profiler_config)));
        }

        // Inicializar coleta de métricas
        if self.config.enable_detailed_metrics {
            self.start_metrics_collection()?;
        }

        info!(
            "Performance manager initialized with {} threads",
            self.config.num_threads
        );
        Ok(())
    }

    /// Executa um circuito com otimizações
    pub fn execute_circuit(
        &self,
        circuit: &QuantumCircuit,
        backend: &dyn QuantumBackend,
    ) -> Result<QuantumResult, PerformanceError> {
        let start_time = Instant::now();

        // Uma execução pode incluir medições aleatórias. Nunca reutilizar seu resultado.
        // Otimizar circuito se habilitado
        let optimized_circuit = if self.config.enable_circuit_optimization {
            self.optimize_circuit(circuit)?
        } else {
            circuit.clone()
        };

        // Executar circuito
        let result = if self.should_parallelize(&optimized_circuit) {
            self.execute_circuit_parallel(&optimized_circuit, backend)?
        } else {
            self.execute_circuit_sequential(&optimized_circuit, backend)?
        };

        // Registrar métricas
        let duration = start_time.elapsed();
        self.record_metric("circuit_execution_time", duration.as_secs_f64(), "seconds");
        self.record_metric(
            "circuit_gates",
            optimized_circuit.gates.len() as f64,
            "count",
        );

        Ok(result)
    }

    /// Otimiza um circuito
    fn optimize_circuit(
        &self,
        circuit: &QuantumCircuit,
    ) -> Result<QuantumCircuit, PerformanceError> {
        let mut optimized_circuit = circuit.clone();

        // Aplicar regras de otimização baseadas no nível
        match self.config.optimization_level {
            OptimizationLevel::None => {}
            OptimizationLevel::Basic => {
                self.apply_basic_optimizations(&mut optimized_circuit)?;
            }
            OptimizationLevel::Aggressive => {
                self.apply_aggressive_optimizations(&mut optimized_circuit)?;
            }
            OptimizationLevel::Maximum => {
                self.apply_maximum_optimizations(&mut optimized_circuit)?;
            }
        }

        Ok(optimized_circuit)
    }

    /// Aplica otimizações básicas
    fn apply_basic_optimizations(
        &self,
        circuit: &mut QuantumCircuit,
    ) -> Result<(), PerformanceError> {
        // Remover portas redundantes
        self.remove_redundant_gates(circuit)?;

        // Combinar portas adjacentes
        self.combine_adjacent_gates(circuit)?;

        Ok(())
    }

    /// Aplica otimizações agressivas
    fn apply_aggressive_optimizations(
        &self,
        circuit: &mut QuantumCircuit,
    ) -> Result<(), PerformanceError> {
        // Aplicar otimizações básicas
        self.apply_basic_optimizations(circuit)?;

        // Otimizar ordem das portas
        self.optimize_gate_order(circuit)?;

        // Remover portas desnecessárias
        self.remove_unnecessary_gates(circuit)?;

        Ok(())
    }

    /// Aplica otimizações máximas
    fn apply_maximum_optimizations(
        &self,
        circuit: &mut QuantumCircuit,
    ) -> Result<(), PerformanceError> {
        // Aplicar otimizações agressivas
        self.apply_aggressive_optimizations(circuit)?;

        // Otimizar layout de qubits
        self.optimize_qubit_layout(circuit)?;

        // Aplicar otimizações específicas do backend
        self.apply_backend_specific_optimizations(circuit)?;

        Ok(())
    }

    /// Remove portas redundantes
    fn remove_redundant_gates(
        &self,
        _circuit: &mut QuantumCircuit,
    ) -> Result<(), PerformanceError> {
        // Implementação simplificada
        // Em produção, implementar lógica mais sofisticada
        Ok(())
    }

    /// Combina portas adjacentes
    fn combine_adjacent_gates(
        &self,
        _circuit: &mut QuantumCircuit,
    ) -> Result<(), PerformanceError> {
        // Implementação simplificada
        // Em produção, implementar lógica mais sofisticada
        Ok(())
    }

    /// Otimiza ordem das portas
    fn optimize_gate_order(&self, _circuit: &mut QuantumCircuit) -> Result<(), PerformanceError> {
        // Implementação simplificada
        // Em produção, implementar lógica mais sofisticada
        Ok(())
    }

    /// Remove portas desnecessárias
    fn remove_unnecessary_gates(
        &self,
        _circuit: &mut QuantumCircuit,
    ) -> Result<(), PerformanceError> {
        // Implementação simplificada
        // Em produção, implementar lógica mais sofisticada
        Ok(())
    }

    /// Otimiza layout de qubits
    fn optimize_qubit_layout(&self, _circuit: &mut QuantumCircuit) -> Result<(), PerformanceError> {
        // Implementação simplificada
        // Em produção, implementar lógica mais sofisticada
        Ok(())
    }

    /// Aplica otimizações específicas do backend
    fn apply_backend_specific_optimizations(
        &self,
        _circuit: &mut QuantumCircuit,
    ) -> Result<(), PerformanceError> {
        // Implementação simplificada
        // Em produção, implementar lógica mais sofisticada
        Ok(())
    }

    /// Verifica se deve paralelizar
    fn should_parallelize(&self, circuit: &QuantumCircuit) -> bool {
        self.config.enable_auto_parallelization
            && circuit.qubits.len() >= self.config.parallelization_threshold
    }

    /// Executa circuito em paralelo
    fn execute_circuit_parallel(
        &self,
        circuit: &QuantumCircuit,
        backend: &dyn QuantumBackend,
    ) -> Result<QuantumResult, PerformanceError> {
        self.thread_pool
            .install(|| self.execute_circuit_sequential(circuit, backend))
    }
    fn execute_circuit_sequential(
        &self,
        circuit: &QuantumCircuit,
        backend: &dyn QuantumBackend,
    ) -> Result<QuantumResult, PerformanceError> {
        backend
            .execute_circuit(circuit)
            .map_err(|e| PerformanceError::Internal(e.to_string()))
    }

    /// Registra métrica
    fn record_metric(&self, name: &str, value: f64, unit: &str) {
        let metric = PerformanceMetric {
            name: name.to_string(),
            value,
            unit: unit.to_string(),
            timestamp: time::OffsetDateTime::now_utc(),
            tags: HashMap::new(),
        };
        self.metrics.insert(name.to_string(), metric);
    }

    /// Inicia coleta de métricas
    fn start_metrics_collection(&self) -> Result<(), PerformanceError> {
        // Implementação simplificada
        // Em produção, implementar coleta periódica
        Ok(())
    }
}

impl QuantumProfiler {
    /// Cria um novo profiler
    pub fn new(config: ProfilerConfig) -> Self {
        Self {
            config,
            events: Arc::new(DashMap::new()),
            statistics: Arc::new(DashMap::new()),
        }
    }

    /// Inicia profiling de um evento
    pub fn start_event(&self, event_type: ProfilerEventType, name: String) -> String {
        let event_id = uuid::Uuid::new_v4().to_string();
        let event = ProfilerEvent {
            id: event_id.clone(),
            event_type,
            name,
            start_time: time::OffsetDateTime::now_utc(),
            end_time: None,
            duration: None,
            data: HashMap::new(),
            thread_id: Some({
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                thread::current().id().hash(&mut h);
                h.finish()
            }),
        };

        self.events.insert(event_id.clone(), event);
        event_id
    }

    /// Finaliza profiling de um evento
    pub fn end_event(&self, event_id: &str) -> Result<(), PerformanceError> {
        if let Some(mut event) = self.events.get_mut(event_id) {
            event.end_time = Some(time::OffsetDateTime::now_utc());
            if let Some(end_time) = event.end_time {
                event.duration =
                    Some(Duration::try_from(end_time - event.start_time).unwrap_or(Duration::ZERO));
            }
        }
        Ok(())
    }
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            enable_circuit_cache: true,
            circuit_cache_ttl_seconds: 300,
            max_circuit_cache_size: 1000,
            enable_state_cache: true,
            state_cache_ttl_seconds: 60,
            max_state_cache_size: 500,
            num_threads: num_cpus::get(),
            enable_auto_parallelization: true,
            parallelization_threshold: 10,
            enable_circuit_optimization: true,
            optimization_level: OptimizationLevel::Basic,
            enable_memory_compression: true,
            compression_algorithm: CompressionAlgorithm::Lz4,
            enable_profiling: false,
            enable_detailed_metrics: true,
            metrics_collection_interval_seconds: 60,
        }
    }
}

impl Default for ProfilerConfig {
    fn default() -> Self {
        Self {
            enable_circuit_profiling: true,
            enable_state_profiling: true,
            enable_operation_profiling: true,
            enable_memory_profiling: true,
            enable_cpu_profiling: true,
            collection_interval_ms: 100,
            max_event_buffer_size: 10000,
        }
    }
}

impl Default for OptimizationConfig {
    fn default() -> Self {
        Self {
            enable_gate_optimization: true,
            enable_qubit_optimization: true,
            enable_measurement_optimization: true,
            enable_circuit_optimization: true,
            optimization_level: OptimizationLevel::Basic,
            max_iterations: 100,
            convergence_tolerance: 1e-6,
        }
    }
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            max_memory_bytes: 1024 * 1024 * 1024, // 1GB
            pool_size_bytes: 512 * 1024 * 1024,   // 512MB
            enable_memory_compression: true,
            compression_algorithm: CompressionAlgorithm::Lz4,
            enable_garbage_collection: true,
            gc_interval_seconds: 300,
            enable_memory_monitoring: true,
        }
    }
}

impl Default for MemoryMonitorConfig {
    fn default() -> Self {
        Self {
            enable_monitoring: true,
            collection_interval_seconds: 60,
            memory_usage_limit_percent: 80.0,
            enable_alerts: true,
            alert_emails: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_performance_config_default() {
        let config = PerformanceConfig::default();
        assert!(config.enable_circuit_cache);
        assert_eq!(config.circuit_cache_ttl_seconds, 300);
        assert_eq!(config.max_circuit_cache_size, 1000);
        assert!(config.enable_state_cache);
        assert_eq!(config.state_cache_ttl_seconds, 60);
        assert_eq!(config.max_state_cache_size, 500);
        assert_eq!(config.num_threads, num_cpus::get());
        assert!(config.enable_auto_parallelization);
        assert_eq!(config.parallelization_threshold, 10);
        assert!(config.enable_circuit_optimization);
        assert_eq!(config.optimization_level, OptimizationLevel::Basic);
        assert!(config.enable_memory_compression);
        assert_eq!(config.compression_algorithm, CompressionAlgorithm::Lz4);
        assert!(!config.enable_profiling);
        assert!(config.enable_detailed_metrics);
        assert_eq!(config.metrics_collection_interval_seconds, 60);
    }

    #[test]
    fn test_profiler_config_default() {
        let config = ProfilerConfig::default();
        assert!(config.enable_circuit_profiling);
        assert!(config.enable_state_profiling);
        assert!(config.enable_operation_profiling);
        assert!(config.enable_memory_profiling);
        assert!(config.enable_cpu_profiling);
        assert_eq!(config.collection_interval_ms, 100);
        assert_eq!(config.max_event_buffer_size, 10000);
    }

    #[test]
    fn test_optimization_config_default() {
        let config = OptimizationConfig::default();
        assert!(config.enable_gate_optimization);
        assert!(config.enable_qubit_optimization);
        assert!(config.enable_measurement_optimization);
        assert!(config.enable_circuit_optimization);
        assert_eq!(config.optimization_level, OptimizationLevel::Basic);
        assert_eq!(config.max_iterations, 100);
        assert_eq!(config.convergence_tolerance, 1e-6);
    }

    #[test]
    fn test_memory_config_default() {
        let config = MemoryConfig::default();
        assert_eq!(config.max_memory_bytes, 1024 * 1024 * 1024);
        assert_eq!(config.pool_size_bytes, 512 * 1024 * 1024);
        assert!(config.enable_memory_compression);
        assert_eq!(config.compression_algorithm, CompressionAlgorithm::Lz4);
        assert!(config.enable_garbage_collection);
        assert_eq!(config.gc_interval_seconds, 300);
        assert!(config.enable_memory_monitoring);
    }

    #[test]
    fn test_memory_monitor_config_default() {
        let config = MemoryMonitorConfig::default();
        assert!(config.enable_monitoring);
        assert_eq!(config.collection_interval_seconds, 60);
        assert_eq!(config.memory_usage_limit_percent, 80.0);
        assert!(config.enable_alerts);
    }
}
