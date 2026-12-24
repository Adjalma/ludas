//! Vetor denso. O qubit 0 é o primeiro bit à esquerda.
use crate::core::*;
use num_complex::Complex64 as C;
use rand::{
    distributions::{Distribution, WeightedIndex},
    thread_rng, Rng,
};
use std::{
    collections::HashMap,
    f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4},
};

pub const MAX_QUBITS: usize = 20;

impl QuantumSimulator for StateVectorSimulator {
    fn run(&self, circuit: &QuantumCircuit) -> Result<QuantumState, String> {
        let n = circuit.qubits;
        let state = evolve(circuit)?;
        let amplitudes = state
            .into_iter()
            .enumerate()
            .filter(|(_, z)| *z != C::ZERO)
            .map(|(idx, z)| (format!("{idx:0n$b}"), z.re, z.im))
            .collect();
        Ok(QuantumState {
            num_qubits: n,
            amplitudes,
        })
    }
    fn run_shots(
        &self,
        circuit: &QuantumCircuit,
        shots: usize,
    ) -> Result<HashMap<String, usize>, String> {
        if shots == 0 {
            return Err("Informe ao menos uma medição".into());
        }
        let n = circuit.qubits;
        if let Some(counts) = sample_uniform_prefix(circuit, shots)? {
            return Ok(counts);
        }
        let state = evolve(circuit)?;
        let dist = WeightedIndex::new(state.iter().map(C::norm_sqr)).map_err(|e| e.to_string())?;
        drop(state);
        let mut rng = thread_rng();
        // Índices binários durante a amostragem. Uma string por resultado distinto.
        let mut counts = vec![0usize; 1 << n];
        for _ in 0..shots {
            counts[dist.sample(&mut rng)] += 1;
        }
        Ok(counts
            .into_iter()
            .enumerate()
            .filter(|(_, count)| *count > 0)
            .map(|(idx, count)| (format!("{idx:0n$b}"), count))
            .collect())
    }
}

// Uma camada inicial de H gera bits independentes. X e CNOT apenas
// permutam os resultados, então basta aplicá-las uma vez por valor distinto.
fn sample_uniform_prefix(
    circuit: &QuantumCircuit,
    shots: usize,
) -> Result<Option<HashMap<String, usize>>, String> {
    let n = circuit.qubits;
    if !(1..=MAX_QUBITS).contains(&n) {
        return Ok(None);
    }
    let mut mask = 0usize;
    let mut suffix = Vec::new();
    let bit = |q: usize| 1usize << (n - 1 - q);
    for gate in &circuit.gates {
        circuit.validate_gate(gate)?;
        match gate.gate_type {
            GateType::H if suffix.is_empty() => mask ^= bit(gate.qubits[0]),
            GateType::X => suffix.push((0, bit(gate.qubits[0]))),
            GateType::CNOT => suffix.push((bit(gate.qubits[0]), bit(gate.qubits[1]))),
            _ => return Ok(None),
        }
    }
    let permute = |mut value: usize| {
        for &(control, target) in &suffix {
            if value & control == control {
                value ^= target;
            }
        }
        format!("{value:0n$b}")
    };
    if mask == 0 {
        return Ok(Some(HashMap::from([(permute(0), shots)])));
    }
    let mut rng = thread_rng();
    if mask.is_power_of_two() {
        let ones = (0..shots).filter(|_| rng.gen::<bool>()).count();
        let mut counts = HashMap::new();
        if ones > 0 {
            counts.insert(permute(mask), ones);
        }
        if shots > ones {
            counts.insert(permute(0), shots - ones);
        }
        return Ok(Some(counts));
    }
    let mut counts = HashMap::new();
    for _ in 0..shots {
        *counts.entry(rng.gen::<usize>() & mask).or_insert(0usize) += 1;
    }
    Ok(Some(
        counts
            .into_iter()
            .map(|(key, count)| (permute(key), count))
            .collect(),
    ))
}

impl StateVectorSimulator {
    /// Probabilidade de um único estado sem converter o vetor em texto.
    pub fn probability_of(&self, circuit: &QuantumCircuit, basis: &str) -> Result<f64, String> {
        if basis.len() != circuit.qubits || !basis.bytes().all(|b| matches!(b, b'0' | b'1')) {
            return Err("Base inválida".into());
        }
        let index = usize::from_str_radix(basis, 2).map_err(|_| "Base inválida")?;
        Ok(evolve(circuit)?[index].norm_sqr())
    }
}

fn evolve(circuit: &QuantumCircuit) -> Result<Vec<C>, String> {
    let n = circuit.qubits;
    if !(1..=MAX_QUBITS).contains(&n) {
        return Err(format!("Simulação local requer 1 a {MAX_QUBITS} qubits"));
    }
    let mut state = vec![C::default(); 1 << n];
    state[0] = C::ONE;
    // H² = I. Só atravessamos operações em qubits disjuntos.
    let mut pending = 0usize;
    for g in &circuit.gates {
        circuit.validate_gate(g)?;
        if g.gate_type == GateType::H {
            pending ^= 1 << (n - 1 - g.qubits[0]);
            continue;
        }
        for q in &g.qubits {
            let bit = 1 << (n - 1 - q);
            if pending & bit != 0 {
                hadamard(&mut state, bit);
                pending ^= bit;
            }
        }
        apply(&mut state, n, g)?;
    }
    while pending != 0 {
        hadamard(&mut state, 1 << pending.trailing_zeros());
        pending &= pending - 1;
    }
    Ok(state)
}

// Cada bloco contém duas metades contíguas, com o bit alvo em 0 e 1.
fn hadamard(v: &mut [C], target: usize) {
    for block in v.chunks_exact_mut(2 * target) {
        let (lo, hi) = block.split_at_mut(target);
        for (a, b) in lo.iter_mut().zip(hi) {
            let (x, y) = (*a, *b);
            *a = (x + y) * FRAC_1_SQRT_2;
            *b = (x - y) * FRAC_1_SQRT_2;
        }
    }
}

fn apply(v: &mut [C], n: usize, g: &Gate) -> Result<(), String> {
    use GateType::*;
    if matches!(g.gate_type, Custom(_)) {
        return Err("Porta personalizada sem matriz".into());
    }
    let (&last, controls) = g.qubits.split_last().ok_or("Falta alvo")?;
    let mask = |q: usize| 1usize << (n - 1 - q);
    let target = mask(last);
    let control_mask = controls.iter().fold(0, |bits, &q| bits | mask(q));
    if matches!(g.gate_type, Swap | Fredkin) {
        let other = mask(controls[controls.len() - 1]);
        for k in 0..v.len() {
            if k & target == 0 && k & control_mask == control_mask {
                v.swap(k, k ^ target ^ other)
            }
        }
        return Ok(());
    }
    if matches!(g.gate_type, X | CNOT | Toffoli | MultiControlX(_)) {
        for (j, block) in v.chunks_exact_mut(2 * target).enumerate() {
            let (lo, hi) = block.split_at_mut(target);
            let start = j * 2 * target;
            if control_mask & (target - 1) == 0 {
                if start & control_mask == control_mask {
                    lo.swap_with_slice(hi)
                }
            } else {
                for (offset, (a, b)) in lo.iter_mut().zip(hi).enumerate() {
                    if (start + offset) & control_mask == control_mask {
                        std::mem::swap(a, b)
                    }
                }
            }
        }
        return Ok(());
    }
    let (one, zero, i) = (C::ONE, C::ZERO, C::I);
    let phase = |t: f64| C::from_polar(1., t);
    let [a, b, c, d] = match g.gate_type {
        Y => [zero, -i, i, zero],
        Z | CZ => [one, zero, zero, -one],
        S => [one, zero, zero, i],
        T => [one, zero, zero, phase(FRAC_PI_4)],
        Phase(t) | CPhase(t) => [one, zero, zero, phase(t)],
        Rz(t) => [phase(-t / 2.), zero, zero, phase(t / 2.)],
        Rx(t) | Ry(t) => {
            let (s, c) = (t / 2.).sin_cos();
            let off = if matches!(g.gate_type, Rx(_)) {
                -i * s
            } else {
                one * s
            };
            [one * c, -off.conj(), off, one * c]
        }
        _ => return Err("Operação indisponível".into()),
    };
    if ![a, b, c, d].iter().all(|x| x.is_finite()) {
        return Err("Ângulo inválido".into());
    }
    // Cada par difere apenas no bit alvo. Os controles permanecem intactos.
    for k in 0..v.len() {
        if k & target == 0 && k & control_mask == control_mask {
            let (x, y) = (v[k], v[k | target]);
            v[k] = a * x + b * y;
            v[k | target] = c * x + d * y;
        }
    }
    Ok(())
}
