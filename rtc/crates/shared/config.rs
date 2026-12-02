// crates/shared/config.rs   (included via #[path = "../../shared/config.rs"] mod config;)
#![allow(dead_code)]

// Minimal TOML subset: [section], key = "string" | number | bool, '#' comments.
// No arrays, no inline tables, no '#' inside values. Order of keys is preserved.
#[derive(Default, Debug)]
pub struct Config {
    items: Vec<(String, String, String)>, // (section, key, value), file order
}

impl Config {
    pub fn parse(text: &str) -> Config {
        let mut cfg = Config::default();
        let mut section = String::new();
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = s.trim().to_string();
            } else if let Some((k, v)) = line.split_once('=') {
                let v = v.trim().trim_matches('"');
                cfg.items.push((section.clone(), k.trim().to_string(), v.to_string()));
            }
        }
        cfg
    }

    pub fn get(&self, sec: &str, key: &str) -> Option<&str> {
        self.items.iter().find(|(s, k, _)| s == sec && k == key).map(|(_, _, v)| v.as_str())
    }

    pub fn section<'a>(&'a self, sec: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.items
            .iter()
            .filter(move |(s, _, _)| s == sec)
            .map(|(_, k, v)| (k.as_str(), v.as_str()))
    }

    pub fn get_u64(&self, sec: &str, key: &str) -> Option<u64> {
        let v = self.get(sec, key)?;
        match v.strip_prefix("0x") {
            Some(h) => u64::from_str_radix(h, 16).ok(),
            None => v.parse().ok(),
        }
    }

    pub fn get_bool(&self, sec: &str, key: &str) -> bool {
        matches!(self.get(sec, key), Some("true"))
    }
}

/// Expands %VAR% occurrences (Windows style).
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        match rest[i + 1..].find('%') {
            Some(j) => {
                let name = &rest[i + 1..i + 1 + j];
                out.push_str(&std::env::var(name).unwrap_or_default());
                rest = &rest[i + j + 2..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}
