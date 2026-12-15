use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};

const MAX_LINE_BYTES: usize = 65_536;
const MAX_NUMBER_ABS: f64 = 9_007_199_254_740_991.0;

#[derive(Clone)]
enum JsonValue {
    String(String),
    Number(String),
    Bool(bool),
    Null,
    Nested,
}

struct EventRecord {
    event_id: String,
    timestamp: String,
    canonical_json: String,
    fields: BTreeMap<String, JsonValue>,
}

fn ascii_trim(value: &str) -> &str {
    value.trim_matches(|ch: char| ch.is_ascii_whitespace())
}


fn skip_ws(bytes: &[u8], position: &mut usize) {
    while *position < bytes.len() && bytes[*position].is_ascii_whitespace() {
        *position += 1;
    }
}

fn hex_quad(bytes: &[u8], position: &mut usize) -> Result<u16, ()> {
    if *position + 4 > bytes.len() {
        return Err(());
    }
    let mut value = 0u16;
    for _ in 0..4 {
        let digit = match bytes[*position] {
            b'0'..=b'9' => (bytes[*position] - b'0') as u16,
            b'a'..=b'f' => (bytes[*position] - b'a' + 10) as u16,
            b'A'..=b'F' => (bytes[*position] - b'A' + 10) as u16,
            _ => return Err(()),
        };
        value = (value << 4) | digit;
        *position += 1;
    }
    Ok(value)
}

fn parse_json_string(bytes: &[u8], position: &mut usize) -> Result<String, ()> {
    if bytes.get(*position) != Some(&b'"') {
        return Err(());
    }
    *position += 1;
    let mut output = String::new();
    while *position < bytes.len() {
        let byte = bytes[*position];
        if byte == b'"' {
            *position += 1;
            return Ok(output);
        }
        if byte == b'\\' {
            *position += 1;
            if *position >= bytes.len() {
                return Err(());
            }
            match bytes[*position] {
                b'"' => output.push('"'),
                b'\\' => output.push('\\'),
                b'/' => output.push('/'),
                b'b' => output.push('\u{0008}'),
                b'f' => output.push('\u{000c}'),
                b'n' => output.push('\n'),
                b'r' => output.push('\r'),
                b't' => output.push('\t'),
                b'u' => {
                    *position += 1;
                    let first = hex_quad(bytes, position)?;
                    let codepoint = if (0xd800..=0xdbff).contains(&first) {
                        if bytes.get(*position..*position + 2) != Some(&b"\\u"[..]) {
                            return Err(());
                        }
                        *position += 2;
                        let second = hex_quad(bytes, position)?;
                        if !(0xdc00..=0xdfff).contains(&second) {
                            return Err(());
                        }
                        0x10000 + (((first as u32 - 0xd800) << 10) | (second as u32 - 0xdc00))
                    } else if (0xdc00..=0xdfff).contains(&first) {
                        return Err(());
                    } else {
                        first as u32
                    };
                    output.push(char::from_u32(codepoint).ok_or(())?);
                    continue;
                }
                _ => return Err(()),
            }
            *position += 1;
            continue;
        }
        if byte < 0x20 {
            return Err(());
        }
        let tail = std::str::from_utf8(&bytes[*position..]).map_err(|_| ())?;
        let character = tail.chars().next().ok_or(())?;
        output.push(character);
        *position += character.len_utf8();
    }
    Err(())
}

fn valid_json_number(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    if bytes.get(index) == Some(&b'-') {
        index += 1;
    }
    match bytes.get(index) {
        Some(b'0') => index += 1,
        Some(b'1'..=b'9') => {
            index += 1;
            while matches!(bytes.get(index).copied(), Some(b'0'..=b'9')) {
                index += 1;
            }
        }
        _ => return false,
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while matches!(bytes.get(index).copied(), Some(b'0'..=b'9')) {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    if matches!(bytes.get(index).copied(), Some(b'e' | b'E')) {
        index += 1;
        if matches!(bytes.get(index).copied(), Some(b'+' | b'-')) {
            index += 1;
        }
        let start = index;
        while matches!(bytes.get(index).copied(), Some(b'0'..=b'9')) {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    if index != bytes.len() {
        return false;
    }
    value.parse::<f64>().map(|number| number.is_finite()).unwrap_or(false)
}

fn parse_object_fields(
    bytes: &[u8],
    position: &mut usize,
    depth: usize,
) -> Result<BTreeMap<String, JsonValue>, ()> {
    if depth > 64 || bytes.get(*position) != Some(&b'{') {
        return Err(());
    }
    *position += 1;
    skip_ws(bytes, position);
    let mut fields = BTreeMap::new();
    if bytes.get(*position) == Some(&b'}') {
        *position += 1;
        return Ok(fields);
    }
    loop {
        skip_ws(bytes, position);
        let key = parse_json_string(bytes, position)?;
        skip_ws(bytes, position);
        if bytes.get(*position) != Some(&b':') {
            return Err(());
        }
        *position += 1;
        let value = parse_json_value(bytes, position, depth + 1)?;
        let normalized_key = ascii_trim(&key);
        if !normalized_key.is_empty() {
            fields.insert(normalized_key.to_string(), value);
        }
        skip_ws(bytes, position);
        match bytes.get(*position) {
            Some(b',') => *position += 1,
            Some(b'}') => {
                *position += 1;
                return Ok(fields);
            }
            _ => return Err(()),
        }
    }
}

fn parse_array(bytes: &[u8], position: &mut usize, depth: usize) -> Result<(), ()> {
    if depth > 64 || bytes.get(*position) != Some(&b'[') {
        return Err(());
    }
    *position += 1;
    skip_ws(bytes, position);
    if bytes.get(*position) == Some(&b']') {
        *position += 1;
        return Ok(());
    }
    loop {
        let _ = parse_json_value(bytes, position, depth + 1)?;
        skip_ws(bytes, position);
        match bytes.get(*position) {
            Some(b',') => *position += 1,
            Some(b']') => {
                *position += 1;
                return Ok(());
            }
            _ => return Err(()),
        }
    }
}

fn parse_json_value(bytes: &[u8], position: &mut usize, depth: usize) -> Result<JsonValue, ()> {
    if depth > 64 {
        return Err(());
    }
    skip_ws(bytes, position);
    match bytes.get(*position) {
        Some(b'"') => Ok(JsonValue::String(parse_json_string(bytes, position)?)),
        Some(b'{') => {
            let _ = parse_object_fields(bytes, position, depth + 1)?;
            Ok(JsonValue::Nested)
        }
        Some(b'[') => {
            parse_array(bytes, position, depth + 1)?;
            Ok(JsonValue::Nested)
        }
        Some(_) => {
            let start = *position;
            while *position < bytes.len()
                && !bytes[*position].is_ascii_whitespace()
                && !matches!(bytes[*position], b',' | b']' | b'}')
            {
                *position += 1;
            }
            if start == *position {
                return Err(());
            }
            let token = std::str::from_utf8(&bytes[start..*position]).map_err(|_| ())?;
            match token {
                "true" => Ok(JsonValue::Bool(true)),
                "false" => Ok(JsonValue::Bool(false)),
                "null" => Ok(JsonValue::Null),
                _ if valid_json_number(token) => {
                    let number = token.parse::<f64>().map_err(|_| ())?;
                    if number.abs() <= MAX_NUMBER_ABS {
                        Ok(JsonValue::Number(token.to_string()))
                    } else {
                        Ok(JsonValue::Nested)
                    }
                },
                _ => Err(()),
            }
        }
        None => Err(()),
    }
}

fn parse_line(line: &str) -> Result<BTreeMap<String, JsonValue>, &'static str> {
    if line.as_bytes().len() > MAX_LINE_BYTES {
        return Err("line_exceeds_size_limit");
    }
    let bytes = line.as_bytes();
    let mut position = 0;
    skip_ws(bytes, &mut position);
    if bytes.get(position) != Some(&b'{') {
        let _ = parse_json_value(bytes, &mut position, 0).map_err(|_| "invalid_json")?;
        skip_ws(bytes, &mut position);
        if position == bytes.len() {
            return Err("record_must_be_object");
        }
        return Err("invalid_json");
    }
    let fields = parse_object_fields(bytes, &mut position, 0).map_err(|_| "invalid_json")?;
    skip_ws(bytes, &mut position);
    if position != bytes.len() {
        return Err("invalid_json");
    }
    if fields.values().any(|value| matches!(value, JsonValue::Nested)) {
        return Err("optional_fields_must_be_scalar");
    }
    Ok(fields)
}

fn valid_required(value: &str) -> bool {
    let trimmed = ascii_trim(value);
    !trimmed.is_empty() && trimmed.is_ascii() && trimmed.bytes().all(|byte| byte >= 0x20 && byte != 0x7f)
}

fn is_canonical_timestamp(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 27
        || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T'
        || bytes[13] != b':' || bytes[16] != b':' || bytes[19] != b'.' || bytes[26] != b'Z'
    {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        if !matches!(index, 4 | 7 | 10 | 13 | 16 | 19 | 26) && !byte.is_ascii_digit() {
            return false;
        }
    }
    fn number(bytes: &[u8], start: usize, count: usize) -> u32 {
        bytes[start..start + count].iter().fold(0, |value, digit| value * 10 + u32::from(*digit - b'0'))
    }
    let year = number(bytes, 0, 4);
    let month = number(bytes, 5, 2);
    let day = number(bytes, 8, 2);
    let hour = number(bytes, 11, 2);
    let minute = number(bytes, 14, 2);
    let second = number(bytes, 17, 2);
    if year == 0 || !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
        return false;
    }
    let leap_year = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [31, if leap_year { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    day >= 1 && day <= month_days[(month - 1) as usize]
}

fn escape_json(value: &str) -> String {
    let mut output = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000c}' => output.push_str("\\f"),
            ch if (ch as u32) < 0x20 => output.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => output.push(ch),
        }
    }
    output.push('"');
    output
}

fn serialize_value(value: &JsonValue) -> String {
    match value {
        JsonValue::String(text) => escape_json(text),
        JsonValue::Number(number) => number.clone(),
        JsonValue::Bool(value) => value.to_string(),
        JsonValue::Null => "null".to_string(),
        JsonValue::Nested => "null".to_string(),
    }
}

fn serialize_record(fields: &BTreeMap<String, JsonValue>) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(key, value)| format!("{}:{}", escape_json(key), serialize_value(value)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

fn normalize_lines(lines: &[&str]) -> String {
    let mut accepted: HashMap<String, EventRecord> = HashMap::new();
    let mut malformed: Vec<(usize, &'static str)> = Vec::new();
    let mut valid_count = 0usize;

    for (index, line) in lines.iter().enumerate() {
        let line_number = index + 1;
        let mut fields = match parse_line(line) {
            Ok(fields) => fields,
            Err(error) => {
                malformed.push((line_number, error));
                continue;
            }
        };
        let event_id = match fields.get("event_id") {
            Some(JsonValue::String(value)) if valid_required(value) => ascii_trim(value).to_string(),
            _ => {
                malformed.push((line_number, "required_fields_must_be_nonempty_ascii_strings"));
                continue;
            }
        };
        let timestamp = match fields.get("timestamp") {
            Some(JsonValue::String(value)) if valid_required(value) => ascii_trim(value).to_string(),
            _ => {
                malformed.push((line_number, "required_fields_must_be_nonempty_ascii_strings"));
                continue;
            }
        };
        let event_type = match fields.get("event_type") {
            Some(JsonValue::String(value)) if valid_required(value) => ascii_trim(value).to_ascii_lowercase(),
            _ => {
                malformed.push((line_number, "required_fields_must_be_nonempty_ascii_strings"));
                continue;
            }
        };
        if !is_canonical_timestamp(&timestamp) {
            malformed.push((line_number, "timestamp_must_be_canonical_utc_microseconds"));
            continue;
        }
        fields.insert("event_id".to_string(), JsonValue::String(event_id.clone()));
        fields.insert("timestamp".to_string(), JsonValue::String(timestamp.clone()));
        fields.insert("event_type".to_string(), JsonValue::String(event_type));
        valid_count += 1;

        let canonical_json = serialize_record(&fields);
        let replace = accepted
            .get(&event_id)
            .map(|previous| {
                timestamp > previous.timestamp
                    || (timestamp == previous.timestamp
                        && canonical_json.as_str() > previous.canonical_json.as_str())
            })
            .unwrap_or(true);
        if replace {
            accepted.insert(
                event_id.clone(),
                EventRecord {
                    event_id,
                    timestamp,
                    canonical_json,
                    fields,
                },
            );
        }
    }

    let mut records: Vec<EventRecord> = accepted.into_values().collect();
    records.sort_by(|a, b| {
        a.timestamp.cmp(&b.timestamp).then_with(|| a.event_id.cmp(&b.event_id))
    });
    let serialized_records: Vec<String> = records.iter().map(|record| serialize_record(&record.fields)).collect();
    let serialized_malformed: Vec<String> = malformed
        .iter()
        .map(|(line, error)| format!("{{\"line\":{},\"error\":{}}}", line, escape_json(error)))
        .collect();
    format!(
        "{{\"records\":[{}],\"malformed\":[{}],\"duplicate_ids_resolved\":{}}}",
        serialized_records.join(","),
        serialized_malformed.join(","),
        valid_count - records.len()
    )
}

const MAX_TOTAL_INPUT_BYTES: usize = 16_777_216;
const MAX_INPUT_LINES: usize = 100_000;

fn read_bounded_input() -> io::Result<String> {
    let mut input = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 4096];
    let mut line_bytes = 0usize;
    let mut line_count = 0usize;
    let mut pending_line = false;
    loop {
        let count = io::stdin().read(&mut chunk)?;
        if count == 0 { break; }
        if input.len().saturating_add(count) > MAX_TOTAL_INPUT_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "total input limit exceeded"));
        }
        for byte in &chunk[..count] {
            if *byte == b'\n' {
                line_bytes = 0;
                line_count += 1;
                pending_line = false;
                if line_count > MAX_INPUT_LINES {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "line count limit exceeded"));
                }
            } else {
                pending_line = true;
                line_bytes += 1;
                if line_bytes > MAX_LINE_BYTES {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "line size limit exceeded"));
                }
            }
        }
        input.extend_from_slice(&chunk[..count]);
    }
    if pending_line {
        line_count += 1;
        if line_count > MAX_INPUT_LINES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "line count limit exceeded"));
        }
    }
    String::from_utf8(input).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn main() {
    let input = match read_bounded_input() {
        Ok(value) => value,
        Err(_) => std::process::exit(2),
    };
    let lines: Vec<&str> = input.lines().collect();
    println!("{}", normalize_lines(&lines));
}
