use std::io::{self, Read};

fn main() {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() { std::process::exit(2); }
    let hex = input.trim();
    if hex.len() != 12 { std::process::exit(2); }
    let parsed: Result<Vec<u8>, _> = (0..12).step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16))
        .collect();
    let bytes = match parsed { Ok(value) => value, Err(_) => std::process::exit(2) };
    if bytes[0] != b'D' || bytes[1] != b'C' { std::process::exit(2); }
    let payload_len = u16::from_be_bytes([bytes[4], bytes[5]]);
    println!(
        "{{\"magic\":\"DC\",\"division_id\":{},\"status\":{},\"payload_len\":{}}}",
        bytes[2], bytes[3], payload_len
    );
}
