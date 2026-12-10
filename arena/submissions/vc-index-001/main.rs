use std::io::{self, Read};

struct ResultRow {
    id: String,
    score: f64,
}

fn main() {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() { std::process::exit(2); }
    let tokens: Vec<&str> = input.split_whitespace().collect();
    if tokens.len() < 2 { std::process::exit(2); }
    let dimension: usize = tokens[0].parse().unwrap_or(0);
    let top_k: usize = tokens[1].parse().unwrap_or(0);
    if dimension == 0 || dimension > 64 || top_k == 0 { std::process::exit(2); }
    let mut cursor = 2;
    if tokens.len() < cursor + dimension { std::process::exit(2); }
    let query: Vec<f64> = tokens[cursor..cursor + dimension]
        .iter().map(|value| value.parse::<f64>().unwrap_or(f64::NAN)).collect();
    cursor += dimension;
    if query.iter().any(|value| !value.is_finite()) { std::process::exit(2); }
    let query_norm = query.iter().map(|value| value * value).sum::<f64>().sqrt();
    let mut rows: Vec<ResultRow> = Vec::new();
    while cursor < tokens.len() {
        let id = tokens[cursor].to_string();
        cursor += 1;
        if tokens.len() < cursor + dimension { std::process::exit(2); }
        let vector: Vec<f64> = tokens[cursor..cursor + dimension]
            .iter().map(|value| value.parse::<f64>().unwrap_or(f64::NAN)).collect();
        cursor += dimension;
        if vector.iter().any(|value| !value.is_finite()) { std::process::exit(2); }
        let dot = query.iter().zip(vector.iter()).map(|(a, b)| a * b).sum::<f64>();
        let norm = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
        let score = if norm == 0.0 || query_norm == 0.0 { 0.0 } else { dot / (query_norm * norm) };
        rows.push(ResultRow { id, score });
    }
    rows.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    let output: Vec<String> = rows.iter().take(top_k)
        .map(|row| format!("{{\"id\":\"{}\",\"score\":{:.6}}}", row.id, row.score))
        .collect();
    println!("[{}]", output.join(","));
}
