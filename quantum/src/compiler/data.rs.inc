mod sentinela_data {
    use std::borrow::Cow;
    use std::collections::HashMap;
    use std::io::{self, BufRead, BufReader};

    #[derive(Clone, Debug)]
    pub struct Group {
        pub s_key: String,
        pub s_count: i64,
        pub s_sum: i64,
    }

    // Um registro pode conter várias linhas físicas. As aspas duplicadas
    // mantêm a paridade e são decodificadas depois, só nos campos usados.
    fn record(input: &mut impl BufRead, buf: &mut String) -> Result<bool, String> {
        buf.clear();
        let mut quoted = false;
        const LIMIT: usize = 8 * 1024 * 1024;
        loop {
            let start = buf.len();
            let mut bounded = io::Read::take(&mut *input, (LIMIT + 1 - start) as u64);
            if bounded.read_line(buf).map_err(|e| e.to_string())? == 0 {
                return if quoted {
                    Err("aspas sem fechamento".into())
                } else {
                    Ok(false)
                };
            }
            if buf.len() > LIMIT {
                return Err("registro excede 8 MiB".into());
            }
            for byte in buf[start..].bytes() {
                if byte == b'"' {
                    quoted = !quoted;
                }
            }
            if !quoted {
                if buf.ends_with('\n') {
                    buf.pop();
                    if buf.ends_with('\r') {
                        buf.pop();
                    }
                }
                return Ok(true);
            }
        }
    }

    fn fields<'a>(line: &'a str, mut visit: impl FnMut(usize, &'a str)) -> Result<usize, String> {
        let bytes = line.as_bytes();
        let mut pos = 0;
        let mut count = 0;
        loop {
            if bytes.get(pos) == Some(&b'"') {
                pos += 1;
                let start = pos;
                loop {
                    pos += line[pos..].find('"').ok_or("aspas sem fechamento")?;
                    if bytes.get(pos + 1) != Some(&b'"') {
                        break;
                    }
                    pos += 2;
                }
                visit(count, &line[start..pos]);
                pos += 1;
            } else {
                let start = pos;
                while pos < bytes.len() && bytes[pos] != b',' {
                    if matches!(bytes[pos], b'"' | b'\r') {
                        return Err("campo CSV inválido".into());
                    }
                    pos += 1;
                }
                visit(count, &line[start..pos]);
            }
            count += 1;
            if pos == bytes.len() {
                return Ok(count);
            }
            if bytes[pos] != b',' {
                return Err("texto após aspas".into());
            }
            pos += 1;
        }
    }

    fn decode(s: &str) -> Cow<'_, str> {
        if s.contains('"') {
            Cow::Owned(s.replace("\"\"", "\""))
        } else {
            Cow::Borrowed(s)
        }
    }

    type Totals = HashMap<String, (i64, i64)>;

    fn scan<const SIMPLE: bool>(
        mut input: impl BufRead,
        key: &str,
        value: &str,
        min: i64,
    ) -> Result<Totals, String> {
        let mut buf = String::new();
        if !record(&mut input, &mut buf)? {
            return Err("CSV sem cabeçalho".into());
        }
        let mut indices = [None; 2];
        let mut duplicate = false;
        let width = fields(buf.trim_start_matches('\u{feff}'), |i, name| {
            let name = decode(name);
            for (slot, wanted) in indices.iter_mut().zip([key, value]) {
                if name == wanted && slot.replace(i).is_some() {
                    duplicate = true;
                }
            }
        })?;
        if duplicate {
            return Err("coluna ambígua no cabeçalho".into());
        }
        let [Some(ki), Some(vi)] = indices else {
            return Err("coluna ausente no cabeçalho".into());
        };
        let mut totals = HashMap::<String, (i64, i64)>::new();
        let mut add = |line: &str, row: u64| -> Result<(), String> {
            // Range já excluiu aspas. No caso de duas colunas, a conversão
            // inteira também rejeita vírgulas e CR no campo numérico.
            let (label, number) = if SIMPLE && width == 2 && ki != vi {
                let comma = line
                    .as_bytes()
                    .iter()
                    .position(|&b| b == b',')
                    .ok_or_else(|| format!("registro {row}: esperados 2 campos"))?;
                let left = &line[..comma];
                let right = &line[comma + 1..];
                let pair = if ki == 0 {
                    (left, right)
                } else {
                    (right, left)
                };
                if pair.0.as_bytes().iter().any(|&b| b == b'\r' || b == b',') {
                    return Err(format!("registro {row}: campo CSV inválido"));
                }
                pair
            } else {
                let err = |e| format!("registro {row}: {e}");
                let (mut label, mut number) = ("", "");
                let size = fields(line, |i, s| {
                    if i == ki {
                        label = s;
                    }
                    if i == vi {
                        number = s;
                    }
                })
                .map_err(err)?;
                if size != width {
                    return Err(format!("registro {row}: esperados {width} campos"));
                }
                (label, number)
            };
            let x = number
                .parse::<i64>()
                .map_err(|_| format!("registro {row}: inteiro inválido em {value}"))?;
            if x < min {
                return Ok(());
            }
            let label = if SIMPLE {
                Cow::Borrowed(label)
            } else {
                decode(label)
            };
            if let Some((count, sum)) = totals.get_mut(label.as_ref()) {
                *sum = sum
                    .checked_add(x)
                    .ok_or_else(|| format!("registro {row}: soma fora de i64"))?;
                *count = count.checked_add(1).ok_or("contagem fora de i64")?;
            } else {
                totals.insert(label.into_owned(), (1, x));
            }
            Ok(())
        };
        // Para registros simples, empresta a linha diretamente do buffer.
        // Aspas ou quebras de bloco exigem o leitor de registros completos.
        let mut row = 1u64;
        loop {
            row += 1;
            let block = input
                .fill_buf()
                .map_err(|e| format!("registro {row}: {e}"))?;
            if block.is_empty() {
                break;
            }
            // Range rejeita blocos com aspas. Valide UTF-8 uma vez por lote,
            // deixando o último registro incompleto para o leitor limitado.
            if SIMPLE {
                if let Some(end) = block.iter().rposition(|&b| b == b'\n') {
                    let batch = std::str::from_utf8(&block[..=end])
                        .map_err(|e| format!("registro {row}: {e}"))?;
                    for line in batch.lines() {
                        add(line, row)?;
                        row += 1;
                    }
                    row -= 1;
                    input.consume(end + 1);
                    continue;
                }
            }
            let limit = block.len().min(8 * 1024 * 1024);
            if let Some(end) = block[..limit].iter().position(|&b| b == b'\n' || b == b'"') {
                if block[end] == b'\n' {
                    let line = std::str::from_utf8(&block[..end])
                        .map_err(|e| format!("registro {row}: {e}"))?;
                    add(line.strip_suffix('\r').unwrap_or(line), row)?;
                    input.consume(end + 1);
                    continue;
                }
            }
            if !record(&mut input, &mut buf).map_err(|e| format!("registro {row}: {e}"))? {
                break;
            }
            add(&buf, row)?;
        }
        Ok(totals)
    }

    fn sorted(totals: Totals) -> Vec<Group> {
        let mut groups: Vec<_> = totals
            .into_iter()
            .map(|(s_key, (s_count, s_sum))| Group {
                s_key,
                s_count,
                s_sum,
            })
            .collect();
        groups.sort_unstable_by(|a, b| a.s_key.cmp(&b.s_key));
        groups
    }

    pub fn aggregate(
        input: impl BufRead,
        key: &str,
        value: &str,
        min: i64,
    ) -> Result<Vec<Group>, String> {
        scan::<false>(input, key, value, min).map(sorted)
    }

    // Cada leitor tem seu próprio deslocamento no mesmo arquivo aberto.
    #[cfg(unix)]
    pub(crate) mod chunks {
        use super::*;
        use std::{fs::File, io::Read, os::unix::fs::FileExt};

        struct Range<'a> {
            file: &'a File,
            pos: u64,
            end: u64,
        }
        impl Read for Range<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let len = (self.end - self.pos).min(buf.len() as u64) as usize;
                if len == 0 {
                    return Ok(0);
                }
                let n = self.file.read_at(&mut buf[..len], self.pos)?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                // Uma quebra física pode estar dentro de um campo citado.
                if buf[..n].contains(&b'"') {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                self.pos += n as u64;
                Ok(n)
            }
        }

        pub fn parallel(
            file: &File,
            key: &str,
            value: &str,
            min: i64,
            workers: usize,
        ) -> Option<Totals> {
            let meta = file.metadata().ok()?;
            let end = meta.len();
            // Com parcelas negativas a ordem das adições afeta o estouro.
            if workers < 2 || min < 0 || !meta.is_file() || end < 1024 * 1024 {
                return None;
            }
            let mut first = [0u8; 8192];
            file.read_exact_at(&mut first, 0).ok()?;
            let start = first.iter().position(|&b| b == b'\n')? + 1;
            let header = &first[..start];
            if header.contains(&b'"') {
                return None;
            }
            let workers = workers.min((end / (512 * 1024)) as usize);
            let mut cuts = vec![start as u64];
            for i in 1..workers {
                let pos = end / workers as u64 * i as u64;
                let mut block = [0; 8192];
                file.read_exact_at(&mut block, pos).ok()?;
                cuts.push(pos + block.iter().position(|&b| b == b'\n')? as u64 + 1);
            }
            cuts.push(end);
            std::thread::scope(|scope| {
                let mut jobs = Vec::new();
                for pair in cuts.windows(2) {
                    let part = Range {
                        file,
                        pos: pair[0],
                        end: pair[1],
                    };
                    jobs.push(
                        std::thread::Builder::new()
                            .spawn_scoped(scope, move || {
                                let input =
                                    header.chain(BufReader::with_capacity(128 * 1024, part));
                                scan::<true>(input, key, value, min)
                            })
                            .ok()?,
                    );
                }
                let mut totals = Totals::new();
                for job in jobs {
                    for (label, (count, sum)) in job.join().ok()?.ok()? {
                        let entry = totals.entry(label).or_default();
                        entry.0 = entry.0.checked_add(count)?;
                        entry.1 = entry.1.checked_add(sum)?;
                    }
                }
                Some(totals)
            })
        }
    }

    pub struct Reader<R> {
        input: BufReader<R>,
        buf: String,
        row: i64,
        width: usize,
        failed: bool,
    }

    impl Reader<std::fs::File> {
        pub fn open(path: &str, headers: &[&str]) -> Result<Self, String> {
            if headers.is_empty() {
                return Err("Informe o cabeçalho esperado".into());
            }
            let file = std::fs::File::open(path).map_err(|e| format!("CSV {path}: {e}"))?;
            Self::from_input(file, headers)
        }
    }

    impl<R: io::Read> Reader<R> {
        pub fn from_input(file: R, headers: &[&str]) -> Result<Self, String> {
            if headers.is_empty() {
                return Err("Informe o cabeçalho esperado".into());
            }
            let mut reader = Self {
                input: BufReader::with_capacity(128 * 1024, file),
                buf: String::new(),
                row: 0,
                width: headers.len(),
                failed: false,
            };
            let names = reader.next_record()?.ok_or("CSV sem cabeçalho")?;
            if names != headers {
                return Err(format!(
                    "registro 1: cabeçalho esperado {}",
                    headers.join(",")
                ));
            }
            Ok(reader)
        }

        pub fn record_number(&self) -> i64 {
            self.row
        }

        pub fn next_record(&mut self) -> Result<Option<Vec<String>>, String> {
            if self.failed {
                return Err("Leitor CSV inválido após erro".into());
            }
            self.failed = true;
            let n = self
                .row
                .checked_add(1)
                .ok_or("Número de registro excedido")?;
            if !record(&mut self.input, &mut self.buf).map_err(|e| format!("registro {n}: {e}"))? {
                self.failed = false;
                return Ok(None);
            }
            self.row = n;
            let line = if n == 1 {
                self.buf.trim_start_matches('\u{feff}')
            } else {
                &self.buf
            };
            let mut row = Vec::with_capacity(self.width);
            let count = fields(line, |i, s| {
                if i < self.width {
                    row.push(decode(s).into_owned())
                }
            })
            .map_err(|e| format!("registro {n}: {e}"))?;
            if count != self.width {
                return Err(format!("registro {n}: esperados {} campos", self.width));
            }
            self.failed = false;
            Ok(Some(row))
        }
    }
    pub fn sum_by(path: &str, key: &str, value: &str, min: i64) -> Vec<Group> {
        try_sum_by(path, key, value, min).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn try_sum_by(path: &str, key: &str, value: &str, min: i64) -> Result<Vec<Group>, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("CSV {path}: {e}"))?;
        #[cfg(unix)]
        if let Ok(setting) = std::env::var("SENTINELA_CSV_THREADS") {
            let workers = setting
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=16).contains(n))
                .ok_or("SENTINELA_CSV_THREADS deve estar entre 1 e 16")?;
            if let Some(totals) = chunks::parallel(&file, key, value, min, workers) {
                return Ok(sorted(totals));
            }
        }
        aggregate(BufReader::with_capacity(128 * 1024, file), key, value, min)
            .map_err(|e| format!("CSV {path}: {e}"))
    }
}
