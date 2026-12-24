use super::{Checked, Parser};

impl Parser<'_> {
    pub(super) fn stdlib_call(&self, name: &str, args: &[String]) -> Checked<Option<String>> {
        // r = referência durante a chamada, m = referência mutável, v = valor.
        let signature = match name {
            "watch_shutdown" | "shutdown_requested" | "monotonic_ms" | "utc_now_ms" | "map_new" => {
                ""
            }
            "map_put" | "map_add" => "mrv",
            "map_remove" => "mr",
            "map_clear" => "m",
            "map_get" | "map_has" => "rr",
            "map_keys"
            | "map_len"
            | "float_sum"
            | "float_mean"
            | "float_variance"
            | "float_stddev"
            | "float_norm"
            | "float_median"
            | "float_rms"
            | "float_sample_variance"
            | "float_sample_stddev" => "r",
            "float_quantile" => "rv",
            "float_quantiles" | "float_dot" | "float_cosine" | "float_pearson" => "rr",
            "utc_format_ms" | "utc_date" => "v",
            "utf8_encode" | "utf8_decode" | "bytes_len" | "base64_encode" | "base64_decode"
            | "sha256" | "path_name" | "path_extension" | "utc_parse_ms" | "json_parse"
            | "json_stringify" | "text_lines" | "parse_bool" | "int_sum" | "int_min"
            | "int_max" | "int_sorted" | "int_argmin" | "int_argmax" | "int_is_sorted" => "r",
            "text_count_lines_starting"
            | "json_has"
            | "json_kind"
            | "json_keys"
            | "json_child"
            | "json_ints"
            | "json_floats"
            | "json_texts"
            | "json_bools"
            | "json_text"
            | "json_int"
            | "json_float"
            | "json_bool"
            | "json_array_len"
            | "path_join"
            | "text_starts"
            | "text_ends"
            | "text_join" => "rr",
            "write_bytes" | "write_text" => "rrv",
            "read_bytes" | "read_text" => "rv",
            "bytes_slice" => "rvv",
            "int_unique_sorted"
            | "int_cumsum"
            | "int_diff"
            | "int_product"
            | "float_min"
            | "float_max"
            | "float_range"
            | "float_iqr"
            | "float_mad"
            | "text_reverse"
            | "text_normalize_spaces"
            | "hex_encode"
            | "hex_decode" => "r",
            "int_lower_bound" | "int_upper_bound" => "rv",
            "float_mae" | "float_rmse" | "text_count" | "text_before" | "text_after"
            | "json_get" | "json_is_null" => "rr",
            "text_slice" => "rvv",
            "utc_start_day_ms" | "utc_weekday" => "v",
            "utc_add_days" => "vv",
            _ => return Ok(None),
        };
        if args.len() != signature.len() {
            return Err(self.error(format!("{name} requer {} argumento(s)", signature.len())));
        }
        let params = args
            .iter()
            .zip(signature.bytes())
            .map(|(arg, kind)| {
                if kind == b'm' {
                    format!("&mut ({arg})")
                } else if kind == b'r' {
                    format!("&({arg})")
                } else {
                    arg.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        Ok(Some(format!("sentinela_stdlib::{name}({params})")))
    }
}
