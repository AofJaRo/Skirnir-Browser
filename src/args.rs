//! แยกคำสั่งเป็น cmd / args / flags ใช้ร่วมกันทั้ง command line และไฟล์สคริปต์

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const VALUED: &[&str] = &["session", "auth", "viewport", "lang", "timeout", "report", "browser"];

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Command {
    pub cmd: String,
    pub args: Vec<String>,
    pub flags: BTreeMap<String, String>,
}

impl Command {
    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains_key(flag)
    }
    pub fn flag(&self, flag: &str) -> Option<&str> {
        self.flags.get(flag).map(String::as_str)
    }
    pub fn arg(&self, index: usize, name: &str) -> anyhow::Result<&str> {
        self.args.get(index).map(String::as_str).ok_or_else(|| crate::usage(format!("{} needs <{name}>", self.cmd)))
    }
}

pub fn parse(argv: &[String]) -> anyhow::Result<Command> {
    let mut command = Command::default();
    let mut words = Vec::new();
    let mut iter = argv.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            words.extend(iter.by_ref().cloned());
        } else if let Some(name) = arg.strip_prefix("--") {
            let value = if VALUED.contains(&name) {
                iter.next().cloned().ok_or_else(|| crate::usage(format!("--{name} needs a value")))?
            } else {
                String::new()
            };
            command.flags.insert(name.to_string(), value);
        } else {
            words.push(arg.clone());
        }
    }
    if !words.is_empty() {
        command.cmd = words.remove(0);
    }
    command.args = words;
    Ok(command)
}

/// "..." และ '...' รวมเป็นคำเดียว ส่วน ui5=Button[text=Post Goods] เก็บช่องว่างใน [] ไว้
pub fn tokenize(line: &str) -> anyhow::Result<Vec<String>> {
    let (mut out, mut word, mut quote, mut depth, mut started) = (Vec::new(), String::new(), None, 0u32, false);
    for ch in line.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => word.push(ch),
            None if depth == 0 && (ch == '"' || ch == '\'') => (quote, started) = (Some(ch), true),
            None if depth == 0 && ch.is_whitespace() => {
                if started || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                started = false;
            }
            None => {
                if ch == '[' {
                    depth += 1;
                } else if ch == ']' {
                    depth = depth.saturating_sub(1);
                }
                word.push(ch);
            }
        }
    }
    if quote.is_some() {
        return Err(crate::usage(format!("unclosed quote: {line}")));
    }
    if started || !word.is_empty() {
        out.push(word);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_quoted_and_bracketed_spaces() {
        let words = tokenize(r#"click ui5=Button[text=Post Goods] --yes"#).unwrap();
        assert_eq!(words, ["click", "ui5=Button[text=Post Goods]", "--yes"]);
        assert_eq!(tokenize(r#"fill e3 "a b" """#).unwrap(), ["fill", "e3", "a b", ""]);
        assert!(tokenize(r#"fill e3 "oops"#).is_err());
    }

    #[test]
    fn splits_flags_from_arguments() {
        let argv: Vec<String> = ["--session", "qa", "open", "http://x", "--headed"].map(String::from).into();
        let c = parse(&argv).unwrap();
        assert_eq!((c.cmd.as_str(), c.args[0].as_str(), c.flag("session")), ("open", "http://x", Some("qa")));
        assert!(c.has("headed"));
    }
}
