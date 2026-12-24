use super::{Checked, Parser};
impl Parser<'_> {
    pub(super) fn frame_call(&self, name: &str, args: &[String]) -> Checked<Option<String>> {
        let arity = match name {
            "df_reserved_bytes" | "df_task_group" => 0,
            "df_cancel_group" | "df_ready" | "df_cancel" | "df_wait" | "df_parquet" | "df_rows" => {
                1
            }
            "df_poll" | "df_stats_many" | "df_wait_timeout" | "df_stats" | "df_stats_async"
            | "df_csv" | "df_parquet_select" | "df_select" | "df_write_csv"
            | "df_write_parquet" => 2,
            "df_slice" | "df_sum_ge" | "df_eq" | "df_ge" | "df_group" | "df_int" | "df_text"
            | "df_float" | "df_bool" | "df_sort" | "df_join" | "df_join_required"
            | "df_write_pair" | "df_stats_in" | "df_stats_many_in" => 3,
            "df_csv_group_timeout" => 5,
            "df_sum_ge_timeout" | "df_csv_group" | "df_add" | "df_sub" | "df_mul" | "df_div" => 4,
            _ => return Ok(None),
        };
        if args.len() != arity {
            return Err(self.error(format!("{name} requer {arity} argumento(s)")));
        }
        let params = args
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let by_value = i == 2
                    && matches!(
                        name,
                        "df_int"
                            | "df_text"
                            | "df_float"
                            | "df_bool"
                            | "df_ge"
                            | "df_sort"
                            | "df_sum_ge"
                    );
                if by_value
                    || (name == "df_slice" && i > 0)
                    || (name == "df_sum_ge_timeout" && i >= 2)
                    || (name == "df_csv_group_timeout" && i == 4)
                    || (name == "df_poll" && i == 1)
                    || matches!(name, "df_wait" | "df_wait_timeout")
                {
                    x.clone()
                } else {
                    format!("&({x})")
                }
            })
            .collect::<Vec<_>>();
        Ok(Some(format!(
            "sentinela_frames::{name}({})",
            params.join(",")
        )))
    }
}
