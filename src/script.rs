//! skirnir run <file> — รันสคริปต์ทีละบรรทัดแล้วออกรายงาน

use std::path::Path;
use std::time::Instant;

use anyhow::{Context as _, Result};

use crate::args::{self, Command};

struct Step {
    line: usize,
    text: String,
    seconds: f64,
    exit: u8,
    out: String,
    screenshot: Option<String>,
}

/// แทน ${NAME} ด้วยตัวแปรแวดล้อม รายงานจะเก็บบรรทัดเดิมก่อนแทน เพื่อไม่ให้ค่าลับหลุด
fn expand(word: &str, used: &mut Vec<(String, String)>) -> Result<String> {
    let mut out = String::new();
    let mut rest = word;
    while let Some((before, after)) = rest.split_once("${") {
        let (name, tail) = after.split_once('}').with_context(|| format!("unclosed ${{ in {word}"))?;
        out.push_str(before);
        let value = std::env::var(name).map_err(|_| crate::usage(format!("environment variable {name} is not set")))?;
        out.push_str(&value);
        used.push((value, format!("${{{name}}}")));
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

pub async fn run(command: &Command) -> Result<u8> {
    let file = command.arg(0, "file")?;
    let session = command.flag("session").unwrap_or("default");
    let script = std::fs::read_to_string(file).with_context(|| format!("cannot read {file}"))?;
    let report = command.flag("report").map(Path::new);
    if let Some(dir) = report {
        std::fs::create_dir_all(dir)?;
    }

    let mut steps = Vec::new();
    for (index, raw) in script.lines().enumerate() {
        let text = raw.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let started = Instant::now();
        let mut used = Vec::new();
        let mut reply = async {
            let words = args::tokenize(text)?.iter().map(|w| expand(w, &mut used)).collect::<Result<Vec<_>>>()?;
            crate::send(session, &args::parse(&words)?).await
        }
        .await
        .unwrap_or_else(|e| crate::Reply { exit: crate::exit_code(&e), out: format!("{e:#}") });

        // ผลลัพธ์จาก browser อาจสะท้อนค่าลับกลับมา ใส่ชื่อตัวแปรแทนก่อนพิมพ์หรือเขียนลงรายงาน
        for (value, name) in used.iter().filter(|(value, _)| !value.is_empty()) {
            reply.out = reply.out.replace(value, name);
        }
        let number = index + 1;
        println!("{} {number:>3}  {text}", if reply.exit == 0 { "PASS" } else { "FAIL" });
        let mut screenshot = None;
        if reply.exit != 0 {
            println!("          {}", reply.out.replace('\n', "\n          "));
            if let Some(dir) = report {
                let name = format!("line-{number}.png");
                let shot = Command { cmd: "screenshot".into(), args: vec![dir.join(&name).to_string_lossy().into()], ..Default::default() };
                if crate::send(session, &shot).await.is_ok_and(|r| r.exit == 0) {
                    screenshot = Some(name);
                }
            }
        }
        let failed = reply.exit != 0;
        steps.push(Step { line: number, text: text.into(), seconds: started.elapsed().as_secs_f64(), exit: reply.exit, out: reply.out, screenshot });
        if failed && !command.has("keep-going") {
            break;
        }
    }

    let failures = steps.iter().filter(|s| s.exit != 0).count();
    println!("{} steps, {failures} failed", steps.len());
    if let Some(dir) = report {
        std::fs::write(dir.join("report.md"), markdown(file, &steps, failures))?;
        std::fs::write(dir.join("junit.xml"), junit(file, &steps, failures))?;
    }
    Ok(u8::from(failures > 0))
}

fn markdown(file: &str, steps: &[Step], failures: usize) -> String {
    let mut out = format!("# Test report: {file}\n\n{} steps, {failures} failed\n\n| Line | Result | Seconds | Step |\n|---|---|---|---|\n", steps.len());
    for s in steps {
        let result = if s.exit == 0 { "PASS" } else { "FAIL" };
        out.push_str(&format!("| {} | {result} | {:.1} | `{}` |\n", s.line, s.seconds, s.text.replace('|', "\\|")));
    }
    for s in steps.iter().filter(|s| s.exit != 0) {
        out.push_str(&format!("\n## Line {}\n\n```\n{}\n```\n", s.line, s.out));
        if let Some(shot) = &s.screenshot {
            out.push_str(&format!("\n![line {}]({shot})\n", s.line));
        }
    }
    out
}

fn xml(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn junit(file: &str, steps: &[Step], failures: usize) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"{}\" tests=\"{}\" failures=\"{failures}\">\n",
        xml(file),
        steps.len()
    );
    for s in steps {
        out.push_str(&format!("  <testcase name=\"{}: {}\" time=\"{:.2}\">", s.line, xml(&s.text), s.seconds));
        if s.exit != 0 {
            out.push_str(&format!("<failure>{}</failure>", xml(&s.out)));
        }
        out.push_str("</testcase>\n");
    }
    out.push_str("</testsuite>\n");
    out
}
