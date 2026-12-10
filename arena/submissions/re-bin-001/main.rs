//! RE-BIN-001: strict Rust binary telemetry frame decoder.
use std::io::{self, Read};

fn decode(input: &str) -> Result<(u8, u8, u16), &'static str> {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() != 12 { return Err("frame must contain exactly six bytes"); }
    let mut bytes = [0u8; 6];
    for (index, pair) in compact.as_bytes().chunks_exact(2).enumerate() {
        let text = std::str::from_utf8(pair).map_err(|_| "invalid hex")?;
        bytes[index] = u8::from_str_radix(text, 16).map_err(|_| "invalid hex")?;
    }
    if &bytes[0..2] != b"DC" { return Err("invalid magic"); }
    Ok((bytes[2], bytes[3], u16::from_be_bytes([bytes[4], bytes[5]])))
}

fn main() {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() { std::process::exit(2); }
    match decode(&input) {
        Ok((division_id, status, payload_len)) => println!(
            "{{\"magic\":\"DC\",\"division_id\":{},\"status\":{},\"payload_len\":{}}}",
            division_id, status, payload_len
        ),
        Err(_) => std::process::exit(2),
    }
}
