//! Simulação restrita a circuitos, sem compilar programas nativos.
use crate::prelude::*;
use serde_json::{json, Value};

pub const MAX_BYTES: usize = 4096;

pub fn simulate(source: &str, shots: usize) -> Result<Value, Value> {
    if source.len() > MAX_BYTES || !(1..=4096).contains(&shots) {
        return Err(json!({"error":"Use até 4096 bytes e de 1 a 4096 medições."}));
    }
    let program = QuantumCompiler::new(source)
        .program()
        .map_err(|e| json!({"error":e.message,"line":e.line,"column":e.column}))?;
    let c = &program.circuit;
    if c.qubits > 12 || c.num_gates() > 256 {
        return Err(json!({"error":"O editor aceita até 12 qubits e 256 portas."}));
    }
    let counts = StateVectorSimulator
        .run_shots(c, shots)
        .map_err(|e| json!({"error":e}))?;
    let mut rows: Vec<_> = counts.into_iter().collect();
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut results = Vec::new();
    for (basis, count) in rows.iter().take(12) {
        let lines = program
            .render(basis)
            .map_err(|e| json!({"error":e.message}))?;
        results.push(json!({"basis":basis,"count":count,"lines":lines}));
    }
    let other: usize = rows.iter().skip(12).map(|x| x.1).sum();
    Ok(
        json!({"qubits":c.qubits,"gates":c.num_gates(),"shots":shots,"results":results,"other":other}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_and_measurements() {
        let v = simulate("qubit a; X(a); bit x=measure(a); print(f\"{x}\");", 32).unwrap();
        assert_eq!(
            v["results"],
            json!([{"basis":"1","count":32,"lines":["1"]}])
        );
        let v = simulate("qubit a,b,c,d,e; H(a);H(b);H(c);H(d);H(e);", 4096).unwrap();
        let rows = v["results"].as_array().unwrap();
        assert_eq!(rows.len(), 12);
        assert_eq!(
            rows.iter()
                .map(|r| r["count"].as_u64().unwrap())
                .sum::<u64>()
                + v["other"].as_u64().unwrap(),
            4096
        );
    }
    #[test]
    fn editor_limits() {
        for bad in [
            "func main(){while true {}}",
            "import local; qubit a;",
            "qubit a,b,c,d,e,f,g,h,i,j,k,l,m;",
            &format!("qubit a;{}", "H(a);".repeat(257)),
            &" ".repeat(4097),
        ] {
            assert!(simulate(bad, 1).is_err());
        }
        for n in [0, 4097] {
            assert!(simulate("qubit a;", n).is_err());
        }
        assert_eq!(simulate("qubit a;\nH(b);", 1).unwrap_err()["line"], 2);
    }
}
