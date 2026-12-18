//! Text search across a project. (0.11.4) Moved here from the earlier web-view app (src-tauri), where Tern's first backend lived.
use serde::Serialize;
use std::fs;
// ---------------------------------------------------------------- search
const NEVER_INDEX: [&str; 8] = [".git", "node_modules", "target", "dist", "build", ".next", ".idea", ".DS_Store"];

/// Walks a project. With `include_ignored` it also enters `.gitignore`d folders such as `vendor/` (PhpStorm's "non-project items").
pub fn walk(root: &str, include_ignored: bool) -> impl Iterator<Item = ignore::DirEntry> {
    let mut b = ignore::WalkBuilder::new(root);
    b.hidden(false);
    if include_ignored {
        b.standard_filters(false);
    }
    b.filter_entry(|e| !NEVER_INDEX.iter().any(|n| e.file_name() == *n)).build().flatten()
}

#[derive(Serialize, Debug, PartialEq)]
pub struct TextHit {
    path: String,
    line: usize,
    col: usize,
    text: String,
}

pub fn search_text_impl(root: &str, query: &str, case: bool, limit: usize, include_ignored: bool) -> Vec<TextHit> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    let q = if case { query.to_string() } else { query.to_lowercase() };
    for e in walk(root, include_ignored) {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        if e.metadata().map(|m| m.len() > 1_000_000).unwrap_or(true) {
            continue;
        }
        let Ok(text) = fs::read_to_string(e.path()) else { continue };
        for (i, line) in text.lines().enumerate() {
            let hay = if case { line.to_string() } else { line.to_lowercase() };
            if let Some(c) = hay.find(&q) {
                out.push(TextHit { path: e.path().to_string_lossy().to_string(), line: i + 1, col: c + 1, text: line.trim().chars().take(200).collect() });
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}


#[derive(Serialize, Debug, PartialEq, Clone)]
pub struct Symbol {
    name: String,
    kind: String,
    path: String,
    line: usize,
}

pub fn symbols_in(path: &str, text: &str) -> Vec<Symbol> {
    use regex::Regex;
    let ext = path.rsplit('.').next().unwrap_or("");
    let pats: &[(&str, &str)] = match ext {
        "php" => &[(r"^\s*(?:abstract\s+|final\s+|readonly\s+)*(class|interface|trait|enum)\s+(\w+)", ""), (r"^\s*(?:public\s+|protected\s+|private\s+|static\s+|abstract\s+|final\s+)*(function)\s+&?(\w+)", "")],
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "vue" => &[(r"^\s*(?:export\s+)?(?:default\s+)?(?:abstract\s+)?(class|interface|enum|type)\s+(\w+)", ""), (r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?(function)\s*\*?\s*(\w+)", ""), (r"^\s*(?:export\s+)?(const)\s+(\w+)\s*(?::[^=]+)?=\s*(?:async\s*)?\(", "")],
        "py" => &[(r"^\s*(class)\s+(\w+)", ""), (r"^\s*(?:async\s+)?(def)\s+(\w+)", "")],
        "rs" => &[(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(struct|enum|trait|mod|type)\s+(\w+)", ""), (r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(fn)\s+(\w+)", "")],
        "java" => &[(r"^\s*(?:public\s+|protected\s+|private\s+|abstract\s+|final\s+|static\s+|sealed\s+|non-sealed\s+)*(class|interface|enum|record)\s+(\w+)", ""), (r"^\s*(?:@\w+(?:\([^)]*\))?\s+)*(?:public|protected|private)\s+(?:static\s+|final\s+|abstract\s+|synchronized\s+|default\s+)*[\w<>\[\],.?]+\s+()(\w+)\s*\(", "")],
        "kt" => &[(r"^\s*(?:public\s+|private\s+|internal\s+|protected\s+|abstract\s+|open\s+|data\s+|sealed\s+|enum\s+|annotation\s+|inline\s+|value\s+)*(class|interface|object)\s+(\w+)", ""), (r"^\s*(?:public\s+|private\s+|internal\s+|protected\s+|override\s+|open\s+|suspend\s+|inline\s+)*(fun)\s+(?:<[^>]+>\s*)?(?:[\w.]+\.)?(\w+)", "")],
        _ => return vec![],
    };
    let res: Vec<Regex> = pats.iter().map(|(p, _)| Regex::new(p).unwrap()).collect();
    let mut out = Vec::new();
    if ext == "vue" { // a Vue single-file component is a class-like symbol named after its file, so ⌘N finds <ProductCard>
        let stem = path.rsplit('/').next().unwrap_or("").trim_end_matches(".vue");
        if !stem.is_empty() { out.push(Symbol { name: stem.to_string(), kind: "class".into(), path: path.to_string(), line: 1 }); }
    }
    for (i, line) in text.lines().enumerate() {
        for re in &res {
            if let Some(c) = re.captures(line) {
                let kind = match &c[1] {
                    "function" | "def" | "fn" | "const" | "fun" | "" => "function",
                    k => k,
                };
                out.push(Symbol { name: c[2].to_string(), kind: kind.to_string(), path: path.to_string(), line: i + 1 });
                break;
            }
        }
    }
    if ext == "java" || ext == "kt" { out.extend(spring_endpoints(path, text)); }
    out
}

/// Spring MVC endpoints (`@GetMapping("/orders")` …) as searchable symbols named like "GET /api/orders", so ⌘N finds a route.
pub fn spring_endpoints(path: &str, text: &str) -> Vec<Symbol> {
    use regex::Regex;
    let ann = Regex::new(r#"@(Get|Post|Put|Delete|Patch|Request)Mapping\s*(?:\(\s*(?:(?:value|path)\s*=\s*)?\{?\s*"([^"]*)")?"#).unwrap();
    let class_re = Regex::new(r"^\s*(?:public\s+|abstract\s+|final\s+|open\s+)*(?:class|interface)\s").unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let mut prefix = String::new(); let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(c) = ann.captures(l) else { continue };
        let sub = c.get(2).map(|m| m.as_str()).unwrap_or("");
        let is_class_level = lines[i + 1..(i + 4).min(lines.len())].iter().find(|n| !n.trim_start().starts_with('@') && !n.trim().is_empty()).map(|n| class_re.is_match(n)).unwrap_or(false);
        if is_class_level { prefix = sub.to_string(); continue; }
        let verb = if &c[1] == "Request" { "ANY".to_string() } else { c[1].to_uppercase() };
        let route = format!("{}{}", prefix.trim_end_matches('/'), if sub.is_empty() || sub.starts_with('/') { sub.to_string() } else { format!("/{sub}") });
        out.push(Symbol { name: format!("{verb} {}", if route.is_empty() { "/" } else { &route }), kind: "endpoint".into(), path: path.to_string(), line: i + 1 });
    }
    out
}

pub async fn index_symbols(root: String, include_ignored: Option<bool>) -> Vec<Symbol> {
    let mut out = Vec::new();
    for e in walk(&root, include_ignored.unwrap_or(false)) {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) || e.metadata().map(|m| m.len() > 512_000).unwrap_or(true) {
            continue;
        }
        let p = e.path().to_string_lossy().to_string();
        if let Ok(t) = fs::read_to_string(e.path()) {
            out.extend(symbols_in(&p, &t));
        }
        if out.len() > 150_000 {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------- formatters
