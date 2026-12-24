use super::*;
use arrow_array::builder::{Float64Builder, Int64Builder};

#[derive(Clone, Copy)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

fn derive(df: &Frame, left: &str, right: &str, name: &str, op: Op) -> Result<Frame> {
    let schema = df.0.schema();
    if name.is_empty() || schema.column_with_name(name).is_some() {
        return Err("Coluna de destino vazia ou repetida".into());
    }
    let a = df.0.column(df.index(left)?);
    let b = df.0.column(df.index(right)?);
    if a.data_type() != b.data_type()
        || !matches!(a.data_type(), DataType::Int64 | DataType::Float64)
    {
        return Err("A operação exige duas colunas int ou duas colunas float".into());
    }
    let mut output = Reservation::default();
    output.add(df.0.get_array_memory_size().saturating_add(a.len() * 9))?;
    let column: ArrayRef = match a.data_type() {
        DataType::Int64 => {
            let mut out = Int64Builder::with_capacity(a.len());
            let xs = df.col::<Int64Array>(left)?;
            let ys = df.col::<Int64Array>(right)?;
            for (i, pair) in xs.iter().zip(ys.iter()).enumerate() {
                if let (Some(x), Some(y)) = pair {
                    let v = match op {
                        Op::Add => x.checked_add(y),
                        Op::Sub => x.checked_sub(y),
                        Op::Mul => x.checked_mul(y),
                        Op::Div if y == 0 => return Err(format!("Divisão por zero na linha {i}")),
                        Op::Div => x.checked_div(y),
                    }
                    .ok_or_else(|| format!("Estouro inteiro na linha {i}"))?;
                    out.append_value(v);
                } else {
                    out.append_null();
                }
            }
            Arc::new(out.finish())
        }
        DataType::Float64 => {
            let mut out = Float64Builder::with_capacity(a.len());
            let xs = df.col::<Float64Array>(left)?;
            let ys = df.col::<Float64Array>(right)?;
            for (i, pair) in xs.iter().zip(ys.iter()).enumerate() {
                if let (Some(x), Some(y)) = pair {
                    let v = match op {
                        Op::Add => x + y,
                        Op::Sub => x - y,
                        Op::Mul => x * y,
                        Op::Div if y == 0.0 => {
                            return Err(format!("Divisão por zero na linha {i}"))
                        }
                        Op::Div => x / y,
                    };
                    if !x.is_finite() || !y.is_finite() || !v.is_finite() {
                        return Err(format!("Real não finito na linha {i}"));
                    }
                    out.append_value(v);
                } else {
                    out.append_null();
                }
            }
            Arc::new(out.finish())
        }
        _ => unreachable!(),
    };
    let mut fields = schema.fields().to_vec();
    fields.push(Arc::new(Field::new(name, column.data_type().clone(), true)));
    let mut columns = df.0.columns().to_vec();
    columns.push(column);
    let schema = Schema::new_with_metadata(fields, schema.metadata().clone());
    let batch = RecordBatch::try_new(Arc::new(schema), columns).map_err(error)?;
    output.finish(batch)
}

pub fn df_add(df: &Frame, a: &str, b: &str, name: &str) -> Result<Frame> {
    derive(df, a, b, name, Op::Add)
}
pub fn df_sub(df: &Frame, a: &str, b: &str, name: &str) -> Result<Frame> {
    derive(df, a, b, name, Op::Sub)
}
pub fn df_mul(df: &Frame, a: &str, b: &str, name: &str) -> Result<Frame> {
    derive(df, a, b, name, Op::Mul)
}
pub fn df_div(df: &Frame, a: &str, b: &str, name: &str) -> Result<Frame> {
    derive(df, a, b, name, Op::Div)
}
