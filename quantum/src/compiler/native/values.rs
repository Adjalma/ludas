use super::{Checked, Parser};
impl Parser<'_> {
    pub(super) fn condition(&mut self) -> Checked<String> {
        if !self.eat("let") {
            return self.expr(0, 0);
        }
        let variant = match self.name()? {
            "ok" => "Ok",
            "err" => "Err",
            "some" => "Some",
            _ => return Err(self.error("Esperado ok, err ou some")),
        };
        self.expect("(")?;
        let id = self.name()?;
        self.expect(")")?;
        self.expect("=")?;
        Ok(format!("let {variant}(s_{id}) = {}", self.expr(0, 0)?))
    }

    pub(super) fn value_call(&self, name: &str, args: &[String]) -> Checked<Option<String>> {
        let arity = match name {
            "ok" if args.is_empty() => return Ok(Some("Ok::<(),String>(())".into())),
            "deadline_ms" | "deadline_expired" | "deadline_remaining_ms" => 1,
            "text_trim" | "text_upper" | "text_lower" | "text_chars" | "text_bytes"
            | "parse_float" => 1,
            "text_contains" | "text_split" => 2,
            "none" => 0,
            "pg_pool" | "pg_local" | "pg_text" | "pg_number" | "ok" | "err" | "some"
            | "parse_int" | "sqlite_open" | "sqlite_readonly" | "sql_text" | "sql_int"
            | "csv_next" | "csv_record" => 1,
            "sqlite_readonly_for"
            | "concat"
            | "csv_open"
            | "csv_open_interruptible"
            | "arg_text" => 2,
            "pg_exec" | "pg_int" | "sqlite_exec" | "sqlite_int" | "sqlite_int_row" | "pg_texts"
            | "sqlite_texts" => 3,
            "csv_try_sum_by" => 4,
            _ => return Ok(None),
        };
        if args.len() != arity {
            return Err(self.error(format!("{name} requer {arity} argumento(s)")));
        }
        if name == "none" {
            return Ok(Some("None".into()));
        }
        let a = &args[0];
        Ok(Some(match name {
            "ok"=>format!("Ok::<_,String>({a})"),
            "err"=>format!("Err::<_,String>(String::from({a}))"),
            "some"=>format!("Some({a})"),
            "deadline_ms" => format!(r#"{{
                let ms:i64 = {a};
                if ms < 0 {{
                    Err(String::from("Prazo negativo"))
                }} else {{
                    std::time::Instant::now().checked_add(std::time::Duration::from_millis(ms as u64))
                        .ok_or_else(|| String::from("Prazo fora do intervalo"))
                }}
            }}"#),
            "deadline_expired" => format!("{{let end:std::time::Instant={a};std::time::Instant::now() >= end}}"),
            "deadline_remaining_ms" => format!("{{let end:std::time::Instant={a};end.saturating_duration_since(std::time::Instant::now()).as_millis() as i64}}"),
            "text_upper"=>format!("({a}).to_uppercase()"),
            "text_lower"=>format!("({a}).to_lowercase()"),
            "text_trim"=>format!("({a}).trim().to_owned()"),
            "text_chars"=>format!("({a}).chars().count() as i64"),
            "text_bytes"=>format!("({a}).len() as i64"),
            "text_split"=>format!("({a}).split(&*({})).map(str::to_owned).collect::<Vec<String>>()", args[1]),
            "text_contains"=>format!("({a}).contains(&*({}))", args[1]),
            "parse_float"=>format!("({a}).parse::<f64>().ok().filter(|x|x.is_finite()).ok_or_else(||String::from(\"Real inválido\"))"),
            "parse_int"=>format!("({a}).parse::<i64>().map_err(|_|String::from(\"Inteiro inválido\"))"),
            "arg_text"=>format!("{{let i:i64={a};usize::try_from(i).ok().and_then(|n|std::env::args().skip(1).nth(n)).unwrap_or_else(||String::from({}))}}",args[1]),
            "csv_open"=>format!("sentinela_data::Reader::open(&({a}),&({}))",args[1]),
            "csv_open_interruptible"=>format!("sentinela_stdlib::interruptible_file(&({a})).and_then(|file|sentinela_data::Reader::from_input(file,&({})))",args[1]),
            "csv_next"=>format!("({a}).next_record()"),
            "csv_record"=>format!("({a}).record_number()"),
            "csv_try_sum_by"=>format!("sentinela_data::try_sum_by(&({a}),&({}),&({}),{})",args[1],args[2],args[3]),
            "concat"=>format!("format!(\"{{}}{{}}\",{a},{})",args[1]),
            "sqlite_readonly_for"=>format!("sentinela_sqlite::readonly_for(&({a}),{})",args[1]),
            "sqlite_readonly"=>format!("sentinela_sqlite::readonly(&({a}))"),
            "pg_pool"=>format!("sentinela_pg::pooled(&({a}))"),
            "pg_local"=>format!("sentinela_pg::local(&({a}))"),
            "pg_text"=>format!("sentinela_pg::Param::Text(({a}).to_string())"),
            "pg_number"=>format!("sentinela_pg::Param::Int({a})"),
            "pg_exec"|"pg_int"|"pg_texts"=>{
                let op=if name=="pg_exec" {"exec"} else if name=="pg_texts" {"texts"} else {"scalar"};
                format!("sentinela_pg::{op}(&mut ({a}),&({}),&({}))",args[1],args[2])
            }
            "sqlite_open"=>format!("sentinela_sqlite::open(&({a}))"),
            "sql_int"=>format!("sentinela_sqlite::Value::Integer({a})"),
            "sql_text"=>format!("sentinela_sqlite::Value::Text(({a}).to_string())"),
            "sqlite_exec"|"sqlite_int"|"sqlite_int_row"|"sqlite_texts"=>{
                let op=if name=="sqlite_int_row" {"int_row"} else if name=="sqlite_exec" {"exec"} else if name=="sqlite_texts" {"texts"} else {"scalar"};
                format!("sentinela_sqlite::{op}(&({a}),&({}),&({}))",args[1],args[2])
            }
            _=>unreachable!(),
        }))
    }
}
