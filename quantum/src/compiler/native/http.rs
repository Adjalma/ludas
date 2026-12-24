use super::{Checked, Parser};
impl Parser<'_> {
    pub(super) fn http_call(&self, name: &str, args: &[String]) -> Checked<Option<String>> {
        if name == "json" {
            if !args.len().is_multiple_of(2) {
                return Err(self.error("json requer pares de chave e valor"));
            }
            let fields = args
                .as_chunks::<2>()
                .0
                .iter()
                .map(|kv| format!("({}):({})", kv[0], kv[1]))
                .collect::<Vec<_>>()
                .join(",");
            return Ok(Some(format!("sentinela_web::object!({{{fields}}})")));
        }
        let arity = match name {
            "method" | "path" | "client_id" | "is_admin" | "status" => 1,
            "serve" | "serve_private" | "response" | "has_number" | "number" | "has_text"
            | "field_text" | "response_number" | "body_int" | "body_bool" | "body_text"
            | "body_ints" | "body_texts" | "body_bools" | "body_only" => 2,
            "mock_request" | "query_param" | "query_bool" => 3,
            "page_limit" => 4,
            "query_int" => 5,
            "path_param" => 2,
            _ => return Ok(None),
        };
        if args.len() != arity {
            return Err(self.error(format!("{name} requer {arity} argumento(s)")));
        }
        Ok(Some(match name {
            "method" | "path" | "client_id" | "is_admin" => {
                format!("sentinela_web::{name}(&({}))", args[0])
            }
            "query_param" => format!(
                "sentinela_web::query_param(&({}),&({}),&({}))",
                args[0], args[1], args[2]
            ),
            "query_bool" => format!(
                "sentinela_web::query_bool(&({}),&({}),{})",
                args[0], args[1], args[2]
            ),
            "query_int" => format!(
                "sentinela_web::query_int(&({}),&({}),{},{},{})",
                args[0], args[1], args[2], args[3], args[4]
            ),
            "page_limit" => format!(
                "sentinela_web::page_limit(&({}),&({}),{},{})",
                args[0], args[1], args[2], args[3]
            ),
            "status" => format!("sentinela_web::status(&({}))", args[0]),
            "serve" | "serve_private" | "response" | "mock_request" => {
                format!("sentinela_web::{name}({})", args.join(","))
            }
            _ => format!("sentinela_web::{name}(&({}),&({}))", args[0], args[1]),
        }))
    }
}
