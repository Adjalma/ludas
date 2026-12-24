//! Bernstein–Vazirani com oráculo de fase. O simulador recebe o circuito compilado.
use crate::prelude::*;
use std::fmt::Write;

pub fn source(bits: &str) -> Result<String, String> {
    if bits.len() != 8 || !bits.bytes().all(|b| matches!(b, b'0' | b'1')) {
        return Err("Escolha 8 bits, por exemplo 10110101".into());
    }
    let mut code = String::from("qubit a,b,c,d,e,f,g,h;\n");
    let layer = "H(a); H(b); H(c); H(d); H(e); H(f); H(g); H(h);\n";
    code.push_str(layer);
    code.push_str("// Oráculo de fase\n");
    for (name, bit) in ('a'..='h').zip(bits.bytes()) {
        if bit == b'1' {
            writeln!(code, "Z({name});").unwrap();
        }
    }
    code.push_str(layer);
    Ok(code)
}

pub fn simulate(bits: &str) -> Result<serde_json::Value, String> {
    let code = source(bits)?;
    let circuit = QuantumCompiler::new(&code)
        .program()
        .map_err(|e| e.message)?
        .circuit;
    let samples = StateVectorSimulator.run_shots(&circuit, 1)?;
    let found = samples.into_keys().next().ok_or("Nenhuma amostra")?;
    Ok(serde_json::json!({"result":found,"source":code,"gates":circuit.num_gates()}))
}
