//! A small strict JSON decoder for the account protocol. No renderer, scripting
//! runtime, or external HTTP/JSON dependency is required by the native client.
use std::collections::BTreeMap;

pub enum Json {
    Object(BTreeMap<String, Json>),
    Array(Vec<Json>),
    Text(String),
    Number(u64),
    Negative(u64),
    Bool(bool),
    Null,
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self { Self::Text(s) => Some(s), _ => None }
    }
    pub fn number(&self) -> Option<u64> {
        match self { Self::Number(n) => Some(*n), _ => None }
    }
    pub fn signed(&self) -> Option<i64> {
        match self { Self::Number(n) => i64::try_from(*n).ok(), Self::Negative(n) => i64::try_from(*n).ok()?.checked_neg(), _ => None }
    }
    pub fn boolean(&self) -> Option<bool> {
        match self { Self::Bool(b) => Some(*b), _ => None }
    }
    pub fn array(&self) -> Option<&[Self]> {
        match self { Self::Array(v) => Some(v), _ => None }
    }
}

// JSON string quoting for credentials and action names. Unlike interpolating a
// raw edit-control value into JSON, this cannot inject an extra field.
pub fn quote(value: &str) -> String {
    let mut result = String::with_capacity(value.len() + 2);
    quote_into(&mut result, value);
    result
}

pub fn quote_into(result: &mut String, value: &str) {
    use std::fmt::Write;
    result.push('"');
    for c in value.chars() {
        match c {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\u{0}'..='\u{1f}' => { let _ = write!(result, "\\u{:04x}", c as u32); }
            _ => result.push(c),
        }
    }
    result.push('"');
}

pub fn parse(input: &[u8]) -> Option<Json> {
    parse_mode(input,false)
}
pub fn parse_signed(input:&[u8])->Option<Json>{parse_mode(input,true)}
fn parse_mode(input:&[u8],signed:bool)->Option<Json>{
    let mut p = Parser { bytes: std::str::from_utf8(input).ok()?.as_bytes(), at: 0, signed };
    let value = p.value(0)?;
    p.whitespace();
    (p.at == p.bytes.len()).then_some(value)
}

struct Parser<'a> { bytes: &'a [u8], at: usize, signed:bool }

impl Parser<'_> {
    fn peek(&self) -> Option<u8> { self.bytes.get(self.at).copied() }
    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) { self.at += 1; }
    }
    fn take(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) { self.at += 1; true } else { false }
    }
    fn literal(&mut self, word: &[u8], value: Json) -> Option<Json> {
        if self.bytes[self.at..].starts_with(word) { self.at += word.len(); Some(value) }
        else { None }
    }
    fn hex(&mut self) -> Option<u16> {
        let mut n = 0u16;
        for _ in 0..4 {
            n = n * 16 + (self.peek()? as char).to_digit(16)? as u16;
            self.at += 1;
        }
        Some(n)
    }
    fn string(&mut self) -> Option<String> {
        if !self.take(b'"') { return None; }
        let mut out = String::new();
        loop {
            match self.peek()? {
                b'"' => { self.at += 1; return Some(out); }
                b'\\' => {
                    self.at += 1;
                    let e = self.peek()?;
                    self.at += 1;
                    let ch = match e {
                        b'"' => '"', b'\\' => '\\', b'/' => '/',
                        b'b' => '\u{8}', b'f' => '\u{c}', b'n' => '\n', b'r' => '\r', b't' => '\t',
                        b'u' => {
                            let first = self.hex()?;
                            let cp = if (0xd800..=0xdbff).contains(&first) {
                                if !self.take(b'\\') || !self.take(b'u') { return None; }
                                let second = self.hex()?;
                                if !(0xdc00..=0xdfff).contains(&second) { return None; }
                                0x10000 + ((first as u32 - 0xd800) << 10) + second as u32 - 0xdc00
                            } else { first as u32 };
                            char::from_u32(cp)?
                        }
                        _ => return None,
                    };
                    out.push(ch);
                }
                0..=31 => return None,
                _ => {
                    let start = self.at;
                    while matches!(self.peek(), Some(32..=255)) && !matches!(self.peek(), Some(b'"' | b'\\')) {
                        self.at += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.bytes[start..self.at]).ok()?);
                }
            }
        }
    }
    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 32 { return None; }
        self.whitespace();
        match self.peek()? {
            b'"' => self.string().map(Json::Text),
            b't' => self.literal(b"true", Json::Bool(true)),
            b'f' => self.literal(b"false", Json::Bool(false)),
            b'n' => self.literal(b"null", Json::Null),
            b'-' if self.signed => {
                self.at+=1;let start=self.at;
                if !matches!(self.peek(),Some(b'1'..=b'9')){return None}
                while matches!(self.peek(),Some(b'0'..=b'9')){self.at+=1;}
                Some(Json::Negative(std::str::from_utf8(&self.bytes[start..self.at]).ok()?.parse().ok()?))
            }
            b'0'..=b'9' => {
                // The account schema only uses nonnegative integer IDs/times.
                let start = self.at;
                if !self.take(b'0') {
                    while matches!(self.peek(), Some(b'0'..=b'9')) { self.at += 1; }
                }
                Some(Json::Number(std::str::from_utf8(&self.bytes[start..self.at]).ok()?.parse().ok()?))
            }
            b'{' => {
                self.at += 1;
                let mut map = BTreeMap::new();
                self.whitespace();
                if self.take(b'}') { return Some(Json::Object(map)); }
                loop {
                    self.whitespace();
                    let key = self.string()?;
                    self.whitespace();
                    if !self.take(b':') { return None; }
                    let value = self.value(depth + 1)?;
                    if map.insert(key, value).is_some() { return None; }
                    self.whitespace();
                    if self.take(b'}') { return Some(Json::Object(map)); }
                    if !self.take(b',') { return None; }
                }
            }
            b'[' => {
                self.at += 1;
                let mut values = Vec::new();
                self.whitespace();
                if self.take(b']') { return Some(Json::Array(values)); }
                loop {
                    values.push(self.value(depth + 1)?);
                    self.whitespace();
                    if self.take(b']') { return Some(Json::Array(values)); }
                    if !self.take(b',') { return None; }
                }
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_string_and_escaped_input_roundtrip() {
        let text = "тест 😎 \" \\ \t\n";
        let encoded = quote(text);
        assert_eq!(parse(encoded.as_bytes()).unwrap().text(), Some(text));
        let j = parse(br#"{"text":"\uD83D\uDE0E","id":12,"owner":true,"list":[null,"x"]}"#).unwrap();
        assert_eq!(j.get("text").unwrap().text(), Some("😎"));
        assert_eq!(j.get("id").unwrap().number(), Some(12));
        assert_eq!(j.get("owner").unwrap().boolean(), Some(true));
        assert_eq!(j.get("list").unwrap().array().unwrap().len(), 2);
    }
    #[test]
    fn rejects_ambiguous_or_excessively_nested_response() {
        for bad in [r#"{"a":1,"a":2}"#, r#"{"a":01}"#, r#""\ud900""#, "[1,]", "{}{}", "12.0", "[", "[1 2]"] {
            assert!(parse(bad.as_bytes()).is_none(), "{bad}");
        }
        let nested = format!("{}0{}", "[".repeat(35), "]".repeat(35));
        assert!(parse(nested.as_bytes()).is_none());
    }
}
