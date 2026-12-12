//! A query plan in a few words (Claude's db_explain and the database view).
use serde_json::Value;

/// MariaDB's JSON plan in a few words: each table, how it is read, the key used, rows looked at.
pub fn plan_summary(json: &str) -> String {
    // Oracle's plan is a text table: its lines, shortened
    let Ok(v) = serde_json::from_str::<Value>(json) else { let lines: Vec<&str> = json.lines().filter(|l| l.contains('|') && !l.trim_start().starts_with("|  Id")).collect(); return if lines.is_empty() { json.chars().take(400).collect() } else { format!("Plan · {}", lines.iter().map(|l| l.split('|').filter(|x| !x.trim().is_empty()).map(str::trim).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" · ").chars().take(600).collect::<String>()) } };
    let mut out = vec![];
    fn walk(v: &Value, out: &mut Vec<String>) {
        // MariaDB / MySQL
        if let Some(t) = v.get("table") {
            let name = t["table_name"].as_str().unwrap_or("?");
            let access = t["access_type"].as_str().unwrap_or("?");
            let key = t["key"].as_str().map(|k| format!(" by {k}")).unwrap_or_default();
            let rows = t["rows"].as_u64().or(t["loops"].as_u64()).map(|r| format!(", ~{r} rows")).unwrap_or_default();
            let scan = if access == "ALL" { " (reads the whole table: an index could help)" } else { "" };
            out.push(format!("{name}: {access}{key}{rows}{scan}"));
        }
        // PostgreSQL
        if let (Some(node), Some(rel)) = (v.get("Node Type").and_then(|x| x.as_str()), v.get("Relation Name").and_then(|x| x.as_str())) {
            let key = v.get("Index Name").and_then(|x| x.as_str()).map(|k| format!(" by {k}")).unwrap_or_default();
            let rows = v.get("Plan Rows").and_then(|x| x.as_u64()).map(|r| format!(", ~{r} rows")).unwrap_or_default();
            let scan = if node == "Seq Scan" { " (reads the whole table: an index could help)" } else { "" };
            out.push(format!("{rel}: {node}{key}{rows}{scan}"));
        }
        match v { Value::Object(o) => for x in o.values() { walk(x, out) }, Value::Array(a) => for x in a { walk(x, out) }, _ => {} }
    }
    walk(&v, &mut out);
    if out.is_empty() { "No tables read".into() } else { format!("Plan · {}", out.join(" · ")) }
}
