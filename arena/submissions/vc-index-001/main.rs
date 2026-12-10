//! VC-INDEX-001: deterministic three-dimensional cosine top-k indexer.
use std::io::{self, Read};

fn main() {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() { std::process::exit(2); }
    let mut lines = input.lines().filter(|line| !line.trim().is_empty());
    let header: Vec<&str> = match lines.next() { Some(line) => line.split_whitespace().collect(), None => std::process::exit(2) };
    if header.len() != 2 { std::process::exit(2); }
    let dim: usize = header[0].parse().unwrap_or(0);
    let k: usize = header[1].parse().unwrap_or(0);
    if dim != 3 || k == 0 { std::process::exit(2); }
    let query: Vec<f64> = match lines.next() {
        Some(line) => line.split_whitespace().map(|x| x.parse::<f64>().unwrap_or(f64::NAN)).collect(),
        None => std::process::exit(2),
    };
    if query.len() != 3 || query.iter().any(|x| !x.is_finite()) { std::process::exit(2); }
    let qnorm = query.iter().map(|x| x*x).sum::<f64>().sqrt();
    let mut entries: Vec<(String, f64)> = Vec::new();
    for line in lines {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != 4 { std::process::exit(2); }
        let values: Vec<f64> = fields[1..].iter().map(|x| x.parse::<f64>().unwrap_or(f64::NAN)).collect();
        if values.iter().any(|x| !x.is_finite()) { std::process::exit(2); }
        let norm = values.iter().map(|x| x*x).sum::<f64>().sqrt();
        let dot = query.iter().zip(values.iter()).map(|(a,b)| a*b).sum::<f64>();
        let score = if qnorm == 0.0 || norm == 0.0 { 0.0 } else { dot / (qnorm * norm) };
        entries.push((fields[0].to_string(), score));
    }
    entries.sort_by(|a,b| b.1.partial_cmp(&a.1).unwrap().then_with(|| a.0.cmp(&b.0)));
    let output: Vec<String> = entries.iter().take(k).map(|(id,score)| {
        format!("{{\"id\":\"{}\",\"score\":{:.6}}}", id, score)
    }).collect();
    println!("[{}]", output.join(","));
}
