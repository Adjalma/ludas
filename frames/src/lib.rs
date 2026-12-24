//! DataFrames Arrow materializados, com esquema explícito e erros recuperáveis.
mod arithmetic;
pub use arithmetic::*;
mod budget;
pub use budget::df_reserved_bytes;
use budget::Reservation;
mod stats;
use arrow_array::{
    Array, ArrayRef, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray, UInt32Array,
};
use arrow_schema::{DataType, Field, Schema, SchemaRef, SortOptions};
use arrow_select::{concat::concat_batches, filter::filter_record_batch, take::take_record_batch};
use parquet::arrow::{arrow_reader::ParquetRecordBatchReaderBuilder, ArrowWriter};
pub use stats::*;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Seek,
    path::Path,
    sync::Arc,
};

type Result<T> = std::result::Result<T, String>;
const MAX_ROWS: usize = 10_000_000;
const MAX_INPUT: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Frame(RecordBatch, Arc<Reservation>);

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn check_schema(schema: &Schema) -> Result<()> {
    let mut names = HashSet::new();
    if schema.fields().is_empty() {
        return Err("Tabela sem colunas".into());
    }
    for field in schema.fields() {
        if field.name().is_empty() || !names.insert(field.name()) {
            return Err("Coluna sem nome ou repetida".into());
        }
        if !matches!(
            field.data_type(),
            DataType::Utf8 | DataType::Int64 | DataType::Float64 | DataType::Boolean
        ) {
            return Err(format!(
                "Tipo não suportado em {}: {}",
                field.name(),
                field.data_type()
            ));
        }
    }
    Ok(())
}

#[derive(Default)]
struct ReadLimit {
    rows: usize,
    bytes: usize,
}

impl ReadLimit {
    fn account(&mut self, batch: &RecordBatch) -> Result<usize> {
        let bytes = batch.get_array_memory_size();
        self.rows = self.rows.saturating_add(batch.num_rows());
        self.bytes = self.bytes.saturating_add(bytes);
        if self.rows > MAX_ROWS || self.bytes > MAX_INPUT {
            return Err("Limite de leitura do DataFrame excedido".into());
        }
        Ok(bytes)
    }
}

fn load(
    schema: SchemaRef,
    reader: impl Iterator<Item = std::result::Result<RecordBatch, arrow_schema::ArrowError>>,
) -> Result<Frame> {
    check_schema(&schema)?;
    let mut batches = Vec::new();
    let mut reserved = Reservation::default();
    let mut limit = ReadLimit::default();
    for batch in reader {
        let batch = batch.map_err(error)?;
        reserved.add(limit.account(&batch)?)?;
        batches.push(batch);
    }
    if batches.len() == 1 {
        return Ok(Frame(batches.pop().unwrap(), Arc::new(reserved)));
    }
    // Durante a concatenação a saída coexiste com todos os lotes de entrada.
    let mut output = Reservation::default();
    output.add(limit.bytes)?;
    output.finish(concat_batches(&schema, &batches).map_err(error)?)
}

pub fn df_csv(path: &str, spec: &[&str]) -> Result<Frame> {
    let (schema, reader) = csv_reader(path, spec)?;
    load(schema, reader)
}

fn csv_reader(path: &str, spec: &[&str]) -> Result<(SchemaRef, arrow_csv::Reader<File>)> {
    let mut file = regular_file(path, "CSV")?;
    let (header, _) = arrow_csv::reader::Format::default()
        .with_header(true)
        .infer_schema(&mut file, Some(0))
        .map_err(error)?;
    file.rewind().map_err(error)?;
    if header.fields().len() != spec.len() {
        return Err("Número de colunas incompatível".into());
    }
    let mut fields = Vec::new();
    for (def, field) in spec.iter().zip(header.fields()) {
        let (name, kind) = def.rsplit_once(':').ok_or("Use nome:tipo")?;
        if name != field.name() {
            return Err(format!(
                "Esperada coluna {name}, encontrada {}",
                field.name()
            ));
        }
        let ty = match kind {
            "text" => DataType::Utf8,
            "int" => DataType::Int64,
            "float" => DataType::Float64,
            "bool" => DataType::Boolean,
            _ => return Err(format!("Tipo desconhecido: {kind}")),
        };
        fields.push(Field::new(name, ty, true));
    }
    let schema = Arc::new(Schema::new(fields));
    check_schema(&schema)?;
    let reader = arrow_csv::ReaderBuilder::new(schema.clone())
        .with_header(true)
        .with_batch_size(8192)
        .build(file)
        .map_err(error)?;
    Ok((schema, reader))
}

// CSV volta ao cabeçalho e Parquet precisa de acesso aleatório. Abrir uma FIFO no modo normal
// poderia reter uma vaga para sempre, antes mesmo da validação.
fn parquet_file(path: &str) -> Result<File> {
    regular_file(path, "Parquet")
}

fn regular_file(path: &str, format: &str) -> Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(
            (rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::NOFOLLOW).bits() as i32,
        );
    }
    let file = options.open(path).map_err(error)?;
    if !file.metadata().map_err(error)?.is_file() {
        return Err(format!("{format} exige arquivo regular"));
    }
    Ok(file)
}

pub fn df_parquet(path: &str) -> Result<Frame> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(parquet_file(path)?).map_err(error)?;
    let schema = builder.schema().clone();
    load(
        schema,
        builder.with_batch_size(8192).build().map_err(error)?,
    )
}

/// ProjectionMask preserva a ordem física. Reordenamos só as referências no fim.
pub fn df_parquet_select(path: &str, names: &[&str]) -> Result<Frame> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(parquet_file(path)?).map_err(error)?;
    let mut indices = names
        .iter()
        .map(|s| builder.schema().index_of(s).map_err(error))
        .collect::<Result<Vec<_>>>()?;
    indices.sort_unstable();
    let schema = Arc::new(builder.schema().project(&indices).map_err(error)?);
    check_schema(&schema)?;
    let mask = parquet::arrow::ProjectionMask::roots(builder.parquet_schema(), indices);
    let reader = builder
        .with_projection(mask)
        .with_batch_size(8192)
        .build()
        .map_err(error)?;
    df_select(&load(schema, reader)?, names)
}

mod output;
#[cfg(test)]
use output::save;
pub use output::{df_write_csv, df_write_pair, df_write_parquet};

impl Frame {
    fn index(&self, name: &str) -> Result<usize> {
        self.0.schema().index_of(name).map_err(error)
    }
    fn col<T: 'static>(&self, name: &str) -> Result<&T> {
        self.0
            .column(self.index(name)?)
            .as_any()
            .downcast_ref()
            .ok_or_else(|| format!("Tipo incompatível na coluna {name}"))
    }
}
pub fn df_rows(df: &Frame) -> i64 {
    df.0.num_rows() as i64
}

/// Janela Arrow sem copiar os buffers. Mantém a reserva do lote original.
pub fn df_slice(df: &Frame, start: i64, count: i64) -> Result<Frame> {
    if start < 0 || count < 0 || start > df_rows(df) || count > df_rows(df) - start {
        return Err("Intervalo fora da tabela".into());
    }
    Ok(Frame(
        df.0.slice(start as usize, count as usize),
        df.1.clone(),
    ))
}

#[test]
fn slice_shares_budget_and_checks_bounds() {
    let col: ArrayRef = Arc::new(Int64Array::from(vec![1, 2, 3]));
    let batch = RecordBatch::try_from_iter([("id", col)]).unwrap();
    let df = Reservation::default().finish(batch).unwrap();
    let view = df_slice(&df, 1, 2).unwrap();
    assert!(Arc::ptr_eq(&view.1, &df.1));
    assert_eq!(df_rows(&df_slice(&df, 3, 0).unwrap()), 0);
    for (i, n) in [(-1, 1), (3, 1), (1, i64::MAX), (0, -1)] {
        assert!(df_slice(&df, i, n).is_err());
    }
    drop(df);
    assert_eq!(df_int(&view, "id", 0).unwrap(), Some(2));
}

macro_rules! getter {
    ($name:ident,$array:ty,$ty:ty) => {
        pub fn $name(df: &Frame, name: &str, row: i64) -> Result<Option<$ty>> {
            if row < 0 || row >= df_rows(df) {
                return Err("Linha fora da tabela".into());
            }
            let a = df.col::<$array>(name)?;
            let i = row as usize;
            Ok(a.is_valid(i).then(|| a.value(i).to_owned()))
        }
    };
}
getter!(df_int, Int64Array, i64);
getter!(df_text, StringArray, String);
getter!(df_float, Float64Array, f64);
getter!(df_bool, BooleanArray, bool);

pub fn df_select(df: &Frame, names: &[&str]) -> Result<Frame> {
    let indices = names
        .iter()
        .map(|s| df.index(s))
        .collect::<Result<Vec<_>>>()?;
    let batch = df.0.project(&indices).map_err(error)?;
    check_schema(&batch.schema())?;
    Ok(Frame(batch, df.1.clone()))
}

fn filter(df: &Frame, values: impl Iterator<Item = Option<bool>>) -> Result<Frame> {
    let mut scratch = Reservation::default();
    // Um bitmap para valores e outro para validade.
    scratch.add(df.0.num_rows().div_ceil(8) * 2)?;
    let mask = BooleanArray::from_iter(values);
    scratch.ensure(mask.get_array_memory_size())?;
    let mut output = Reservation::default();
    if budget::limited()? {
        let rows = mask.true_count();
        scratch.add(rows * size_of::<usize>())?;
        for column in df.0.columns() {
            let estimate = if let Some(text) = column.as_any().downcast_ref::<StringArray>() {
                let offsets = text.value_offsets();
                let bytes = mask
                    .iter()
                    .enumerate()
                    .filter(|(_, pass)| *pass == Some(true))
                    .map(|(i, _)| (offsets[i + 1] - offsets[i]) as usize)
                    .sum::<usize>();
                bytes + (rows + 1) * size_of::<i32>()
            } else if column.data_type() == &DataType::Boolean {
                rows.div_ceil(8)
            } else {
                rows * 8
            };
            output.add(estimate + rows.div_ceil(8))?;
        }
    }
    output.finish(filter_record_batch(&df.0, &mask).map_err(error)?)
}

pub fn df_eq(df: &Frame, name: &str, want: &str) -> Result<Frame> {
    let a = df.col::<StringArray>(name)?;
    filter(df, a.iter().map(|v| v.map(|x| x == want)))
}
pub fn df_ge(df: &Frame, name: &str, min: i64) -> Result<Frame> {
    let a = df.col::<Int64Array>(name)?;
    filter(df, a.iter().map(|v| v.map(|x| x >= min)))
}
pub fn df_sort(df: &Frame, name: &str, descending: bool) -> Result<Frame> {
    let col = df.0.column(df.index(name)?);
    let mut indices = Reservation::default();
    indices.add(col.len() * size_of::<u32>())?;
    let order = arrow_ord::sort::sort_to_indices(
        col.as_ref(),
        Some(SortOptions {
            descending,
            nulls_first: false,
        }),
        None,
    )
    .map_err(error)?;
    indices.ensure(order.get_array_memory_size())?;
    let mut output = Reservation::default();
    output.add(df.0.get_array_memory_size())?;
    output.finish(take_record_batch(&df.0, &order).map_err(error)?)
}

type Aggregate = (i64, i128);
type Group<'a> = (Option<&'a str>, Aggregate);

fn accumulate(item: &mut Aggregate, value: Option<i64>) {
    if let Some(x) = value {
        item.0 += 1;
        item.1 += i128::from(x);
    }
}

fn deadline(ms: i64) -> Result<impl Fn() -> Result<()>> {
    let budget = std::time::Duration::from_millis(
        u64::try_from(ms).map_err(|_| "Prazo negativo na consulta")?,
    );
    let start = std::time::Instant::now();
    Ok(move || {
        if start.elapsed() >= budget {
            Err("Prazo excedido na consulta".into())
        } else {
            Ok(())
        }
    })
}

/// Mantém apenas um lote CSV e as chaves distintas até montar a saída.
pub fn df_csv_group(path: &str, spec: &[&str], by: &str, value: &str) -> Result<Frame> {
    csv_group(path, spec, by, value, || Ok(()))
}

pub fn df_csv_group_timeout(
    path: &str,
    spec: &[&str],
    by: &str,
    value: &str,
    ms: i64,
) -> Result<Frame> {
    csv_group(path, spec, by, value, deadline(ms)?)
}

fn csv_group(
    path: &str,
    spec: &[&str],
    by: &str,
    value: &str,
    check: impl Fn() -> Result<()>,
) -> Result<Frame> {
    check()?;
    let (schema, mut reader) = csv_reader(path, spec)?;
    let column = |name: &str, ty: DataType| -> Result<usize> {
        let i = schema.index_of(name).map_err(error)?;
        if schema.field(i).data_type() != &ty {
            return Err(format!("Tipo incompatível na coluna {name}"));
        }
        Ok(i)
    };
    let key = column(by, DataType::Utf8)?;
    let amount = column(value, DataType::Int64)?;
    let mut limit = ReadLimit::default();
    let mut index = Reservation::default();
    let mut text = Reservation::default();
    let mut groups = HashMap::<String, Aggregate>::new();
    let mut missing = None;
    loop {
        check()?;
        let Some(batch) = reader.next() else { break };
        check()?;
        let batch = batch.map_err(error)?;
        let mut current = Reservation::default();
        current.add(limit.account(&batch)?)?;
        let keys = batch
            .column(key)
            .as_any()
            .downcast_ref::<StringArray>()
            .ok_or("Esperado texto")?;
        let amounts = batch
            .column(amount)
            .as_any()
            .downcast_ref::<Int64Array>()
            .ok_or("Esperado inteiro")?;
        for (name, n) in keys.iter().zip(amounts.iter()) {
            let Some(name) = name else {
                accumulate(missing.get_or_insert_default(), n);
                continue;
            };
            if let Some(item) = groups.get_mut(name) {
                accumulate(item, n);
                continue;
            }
            if groups.len() == groups.capacity() {
                let size = size_of::<(String, Aggregate)>();
                index.ensure((groups.len() * 2 + 3) * size)?;
                groups.try_reserve(1).map_err(error)?;
                index.ensure(groups.capacity() * size)?;
            }
            text.add(name.len())?;
            let mut item = Aggregate::default();
            accumulate(&mut item, n);
            groups.insert(name.to_owned(), item);
        }
    }
    check()?;
    let count = groups.len() + usize::from(missing.is_some());
    let mut scratch = Reservation::default();
    scratch.add(count * size_of::<Group>())?;
    let mut entries = Vec::with_capacity(count);
    entries.extend(groups.iter().map(|(k, &v)| (Some(k.as_str()), v)));
    entries.extend(missing.map(|v| (None, v)));
    check()?;
    let output = group_result(entries, scratch)?;
    check()?;
    Ok(output)
}

pub fn df_group(df: &Frame, by: &str, value: &str) -> Result<Frame> {
    let keys = df.col::<StringArray>(by)?;
    let amounts = df.col::<Int64Array>(value)?;
    // COUNT(valor) ignora nulos. Acumular em i128 evita estouro intermediário.
    let mut index = Reservation::default();
    let mut groups = HashMap::<Option<&str>, (i64, i128)>::new();
    for (key, val) in keys.iter().zip(amounts.iter()) {
        if groups.len() == groups.capacity() && !groups.contains_key(&key) {
            index.ensure((groups.len() * 2 + 3) * size_of::<Group>())?;
            groups.try_reserve(1).map_err(error)?;
            index.ensure(groups.capacity() * size_of::<Group>())?;
        }
        accumulate(groups.entry(key).or_default(), val);
    }
    let mut scratch = Reservation::default();
    scratch.add(groups.len() * size_of::<Group>())?;
    let groups = groups.into_iter().collect::<Vec<_>>();
    drop(index);
    group_result(groups, scratch)
}

fn group_result(mut groups: Vec<Group<'_>>, _scratch: Reservation) -> Result<Frame> {
    use arrow_array::builder::{Float64Builder, Int64Builder, StringBuilder};

    groups.sort_unstable_by_key(|g| g.0);
    let mut output = Reservation::default();
    let text_bytes = groups
        .iter()
        .filter_map(|g| g.0)
        .map(str::len)
        .sum::<usize>();
    let len = groups.len();
    // Grave as quatro colunas diretamente nos buffers Arrow. A reserva de
    // trabalho continua viva até consumir a última chave emprestada.
    output.add(len * 32 + text_bytes)?;
    let mut keys = StringBuilder::with_capacity(len, text_bytes);
    let mut counts = Int64Builder::with_capacity(len);
    let mut sums = Int64Builder::with_capacity(len);
    let mut means = Float64Builder::with_capacity(len);
    for (key, (n, sum)) in groups {
        let total = i64::try_from(sum).map_err(|_| "Soma fora de i64")?;
        keys.append_option(key);
        counts.append_value(n);
        sums.append_option((n > 0).then_some(total));
        means.append_option((n > 0).then(|| total as f64 / n as f64));
    }
    RecordBatch::try_from_iter([
        ("key", Arc::new(keys.finish()) as ArrayRef),
        ("count", Arc::new(counts.finish()) as ArrayRef),
        ("sum", Arc::new(sums.finish()) as ArrayRef),
        ("mean", Arc::new(means.finish()) as ArrayRef),
    ])
    .map_err(error)
    .and_then(|batch| output.finish(batch))
}

/// Junção interna estável. Chaves nulas nunca casam.
pub fn df_join(left: &Frame, right: &Frame, key: &str) -> Result<Frame> {
    join_rows(left, right, key, false)
}

pub fn df_join_required(left: &Frame, right: &Frame, key: &str) -> Result<Frame> {
    join_rows(left, right, key, true)
}

fn join_rows(left: &Frame, right: &Frame, key: &str, required: bool) -> Result<Frame> {
    let a = left.col::<StringArray>(key)?;
    let b = right.col::<StringArray>(key)?;
    let mut names = left
        .0
        .schema()
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect::<Vec<_>>();
    for field in right.0.schema().fields() {
        if field.name() == key {
            continue;
        }
        if names.contains(field.name()) {
            return Err(format!("Coluna ambígua: {}", field.name()));
        }
        names.push(field.name().clone());
    }
    // Encadear duplicatas em ordem inversa mantém a ordem original em cada chave.
    // MAX_ROWS garante que o sentinela u32::MAX nunca é uma linha válida.
    let mut index_budget = Reservation::default();
    index_budget.add(b.len() * size_of::<u32>())?;
    let mut next = Vec::new();
    next.try_reserve_exact(b.len()).map_err(error)?;
    next.resize(b.len(), u32::MAX);
    let mut lookup = HashMap::<&str, (u32, usize)>::new();
    for (j, k) in b.iter().enumerate().rev() {
        if required && k.is_none_or(|v| v.trim().is_empty()) {
            return Err("Chave de cadastro vazia".into());
        }
        if let Some(k) = k {
            if required && lookup.contains_key(k) {
                return Err("Chave de cadastro duplicada".into());
            }
            if lookup.len() == lookup.capacity() && !lookup.contains_key(k) {
                lookup.try_reserve(1).map_err(error)?;
                index_budget.ensure(
                    b.len() * size_of::<u32>()
                        + lookup.capacity() * size_of::<(&str, (u32, usize))>(),
                )?;
            }
            let entry = lookup.entry(k).or_insert((u32::MAX, 0));
            next[j] = entry.0;
            entry.0 = j as u32;
            entry.1 += 1;
        }
    }
    let matches = || {
        a.iter()
            .enumerate()
            .filter_map(|(i, k)| lookup.get(k?).map(|&(head, count)| (i as u32, head, count)))
    };
    let mut rows = 0;
    for (_, _, count) in matches() {
        if count > MAX_ROWS - rows {
            return Err("Junção acima do limite de linhas".into());
        }
        rows += count;
    }
    if required && rows != a.len() {
        return Err("Chave sem cadastro".into());
    }
    let mut positions = Reservation::default();
    positions.add(rows * 2 * size_of::<u32>())?;
    let mut l = Vec::new();
    let mut r = Vec::new();
    l.try_reserve_exact(rows).map_err(error)?;
    r.try_reserve_exact(rows).map_err(error)?;
    for (i, mut j, count) in matches() {
        l.extend(std::iter::repeat_n(i, count));
        while j != u32::MAX {
            r.push(j);
            j = next[j as usize];
        }
    }
    drop(lookup);
    drop(next);
    drop(index_budget);
    let mut output = Reservation::default();
    let mut actual = 0usize;
    let mut bytes = 0usize;
    let mut cols = Vec::new();
    for (batch, indices, skip) in [(&left.0, l, None), (&right.0, r, Some(right.index(key)?))] {
        let indices = UInt32Array::from(indices);
        for (n, col) in batch.columns().iter().enumerate() {
            if skip == Some(n) {
                continue;
            }
            let previous = bytes;
            bytes = bytes.saturating_add(indices.len() * 9);
            if let Some(strings) = col.as_any().downcast_ref::<StringArray>() {
                for i in indices.values() {
                    bytes = bytes.saturating_add(strings.value(*i as usize).len());
                }
            }
            if bytes > MAX_INPUT {
                return Err("Junção acima do orçamento de dados".into());
            }
            output.ensure(actual.saturating_add(bytes - previous))?;
            let column = arrow_select::take::take(col, &indices, None).map_err(error)?;
            actual = actual.saturating_add(column.get_array_memory_size());
            output.ensure(actual)?;
            cols.push(column);
        }
    }
    let batch = RecordBatch::try_from_iter(names.into_iter().zip(cols)).map_err(error)?;
    output.shrink_to(actual);
    Ok(Frame(batch, Arc::new(output)))
}

#[cfg(test)]
mod tests;
