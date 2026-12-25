//! process เบื้องหลังที่ถือ browser และรับคำสั่งทีละคำสั่ง

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use base64::Engine as _;
use chromiumoxide::cdp::browser_protocol::dom::{GetFrameOwnerParams, ResolveNodeParams};
use chromiumoxide::cdp::browser_protocol::page::{CaptureScreenshotFormat, FrameId};
use chromiumoxide::cdp::js_protocol::runtime::{CallFunctionOnParams, RemoteObjectId};
use chromiumoxide::page::ScreenshotParams;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::args::Command;
use crate::session::{self, Options, PAGE_JS, Session};
use crate::{Endpoint, Reply, Request};

const IDLE: Duration = Duration::from_secs(30 * 60);

pub async fn run(name: &str) -> Result<()> {
    kill_children_with_me();
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let token = crate::random_hex(32)?;
    let file = crate::session_file(name)?;
    std::fs::create_dir_all(file.parent().unwrap())?;
    let endpoint = Endpoint { port: listener.local_addr()?.port(), token: token.clone() };
    // create_new: มี daemon ได้ตัวเดียวต่อ session ตัวที่มาทีหลังเลิกไปเอง
    let Ok(mut lock) = std::fs::OpenOptions::new().write(true).create_new(true).open(&file) else { return Ok(()) };
    std::io::Write::write_all(&mut lock, &serde_json::to_vec(&endpoint)?)?;
    drop(lock);
    // โปรไฟล์ที่ค้างจาก daemon ที่ถูก kill มี cookie อยู่ ลบทิ้ง
    let profiles = crate::home().join("profiles").join(name);
    remove_dir(&profiles).await;
    let mut session: Option<Session> = None;
    loop {
        let Ok(accepted) = tokio::time::timeout(IDLE, listener.accept()).await else {
            // หน้าต่างที่ผู้ใช้ยังเปิดอยู่ไม่ปิดทิ้ง แม้ไม่มีคำสั่งเข้ามา
            if let Some(s) = &session
                && s.options.headed
                && tokio::time::timeout(Duration::from_secs(5), s.browser.pages())
                    .await
                    .is_ok_and(|pages| pages.is_ok_and(|p| !p.is_empty()))
            {
                continue;
            }
            break;
        };
        let (read, mut write) = accepted?.0.into_split();
        let mut line = String::new();
        let got = tokio::time::timeout(Duration::from_secs(5), BufReader::new(read).read_line(&mut line)).await;
        if !matches!(got, Ok(Ok(n)) if n > 0) {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else { continue };
        if request.token != token {
            continue;
        }
        let quit = request.command.cmd == "close";
        let reply = if quit {
            Reply { exit: 0, out: "closed".into() }
        } else {
            match handle(&mut session, name, &request.command, &request.cwd).await {
                Ok(out) => Reply { exit: 0, out },
                Err(error) => Reply { exit: crate::exit_code(&error), out: format!("{error:#}") },
            }
        };
        if quit {
            if let Some(s) = session.take() {
                s.close().await;
            }
        }
        let _ = write.write_all(format!("{}\n", serde_json::to_string(&reply)?).as_bytes()).await;
        // session ที่เปิด browser ไม่สำเร็จไม่ต้องค้างไว้
        if quit || session.is_none() {
            break;
        }
    }
    if let Some(s) = session {
        s.close().await;
    }
    // ลบเฉพาะไฟล์ของตัวเอง
    if std::fs::read_to_string(&file).is_ok_and(|content| content.contains(&token)) {
        let _ = std::fs::remove_file(file);
    }
    remove_dir(&profiles).await;
    Ok(())
}

/// Windows ปล่อยไฟล์ช้าหลัง browser ปิด ลองซ้ำสักครู่
async fn remove_dir(path: &Path) {
    for _ in 0..20 {
        if !path.exists() || std::fs::remove_dir_all(path).is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// ใส่ daemon ลง Job Object: เมื่อ daemon ตายด้วยเหตุใดก็ตาม browser ลูกตายตาม
fn kill_children_with_me() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        );
        // ตั้งใจไม่ปิด handle: Windows ปิดให้ตอน process จบ แล้วจึง kill ลูก
        AssignProcessToJobObject(job, GetCurrentProcess());
    }
}

async fn handle(slot: &mut Option<Session>, name: &str, command: &Command, cwd: &Path) -> Result<String> {
    if command.cmd == "open" {
        let launching = ["headed", "insecure", "viewport", "lang", "auth", "browser", "timeout"].iter().any(|f| command.has(f));
        if slot.is_some() && launching {
            bail!("session is already running. run: skirnir close");
        }
        if slot.is_none() {
            let cookies = match command.flag("auth") {
                Some(name) => session::load_auth(name)?,
                None => Vec::new(),
            };
            let options = Options { session: name.into(), ..Options::from_command(command)? };
            *slot = Some(Session::launch(options, cookies).await?);
        }
        let s = slot.as_mut().unwrap();
        return match command.args.first() {
            Some(url) => goto(s, url).await,
            None => {
                // หน้าต่างที่มองเห็นและยังว่างอยู่ แสดงหน้าเริ่มต้นแทน about:blank
                if s.options.headed && s.page.url().await?.unwrap_or_default() == "about:blank" {
                    goto(s, &crate::window::start_page()?).await?;
                }
                Ok("session ready".into())
            }
        };
    }
    let Some(s) = slot.as_mut() else { return Err(crate::fail(3, "no session. run: skirnir open <url>")) };
    s.follow_new_tab().await?;

    match command.cmd.as_str() {
        "show" | "hide" => {
            relaunch(slot, command.cmd == "show").await?;
            Ok(if command.cmd == "show" { "window is visible" } else { "running in the background" }.into())
        }
        _ => run_command(s, command, cwd).await,
    }
}

/// สลับ headless <-> มองเห็น โดยพา cookie (รวม session cookie ของ SAP) และ URL ไปด้วย
async fn relaunch(slot: &mut Option<Session>, headed: bool) -> Result<()> {
    let s = slot.as_ref().unwrap();
    let url = s.page.url().await?.unwrap_or_default();
    let cookies = session::cookie_params(s.cookies().await?)?;
    let options = Options { headed, ..s.options.clone() };
    let next = Session::launch(options, cookies).await?;
    if let Some(old) = slot.replace(next) {
        old.close().await;
    }
    if url.starts_with("http") || url.starts_with("file") {
        goto(slot.as_mut().unwrap(), &url).await?;
    }
    Ok(())
}

async fn goto(s: &mut Session, url: &str) -> Result<String> {
    let url = if url.contains("://") || url.starts_with("about:") || url.starts_with("data:") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    s.refs.clear();
    s.logs.lock().unwrap().accept_next_dialog = false;
    let current = s.page.url().await?.unwrap_or_default();
    let base = |u: &str| u.split('#').next().unwrap_or("").to_string();
    if url.contains('#') && base(&url) == base(&current) {
        // เปลี่ยนแค่ส่วนหลัง # (Fiori สลับแอป) ไม่มีการโหลดหน้าใหม่ ถ้าใช้ goto จะรอจน timeout
        let context = s.contexts().await?[0];
        s.eval_in(context, &format!("location.href = {}", serde_json::json!(url))).await?;
        tokio::time::sleep(Duration::from_millis(100)).await;
    } else {
        s.page.goto(url.as_str()).await.map_err(|e| anyhow!("cannot open {url}: {e}"))?;
    }
    Ok(page_summary(s).await?)
}

async fn page_summary(s: &mut Session) -> Result<String> {
    let settled = s.settle().await;
    let title = s.page.get_title().await?.unwrap_or_default();
    let now = s.page.url().await?.unwrap_or_default();
    Ok(format!("{title}\n{now}{}", if settled { "" } else { "\nwarning: page still busy" }))
}

/// สรุปผลหลังการกระทำ: URL ใหม่ error ใหม่ และ dialog ที่โผล่
async fn act<F>(s: &mut Session, action: F) -> Result<String>
where
    F: AsyncFnOnce(&Session) -> Result<()>,
{
    let url_before = s.page.url().await?.unwrap_or_default();
    let (errors_before, dialogs_before) = {
        let logs = s.logs.lock().unwrap();
        (logs.failure_count, logs.dialogs.len())
    };
    action(s).await?;
    // ให้เวลาหน้าเว็บเริ่มยิง request ก่อนเริ่มรอ
    tokio::time::sleep(Duration::from_millis(100)).await;
    s.follow_new_tab().await?;
    let settled = s.settle().await;
    let mut out = vec!["ok".to_string()];
    let url = s.page.url().await?.unwrap_or_default();
    if url != url_before {
        out.push(format!("url: {url}"));
    }
    let mut logs = s.logs.lock().unwrap();
    if logs.failure_count > errors_before {
        out.push(format!("{} new error(s). see: skirnir console --errors, skirnir network --failed", logs.failure_count - errors_before));
    }
    for dialog in logs.dialogs.iter().skip(dialogs_before) {
        out.push(format!("dialog {dialog}"));
    }
    if std::mem::take(&mut logs.accept_next_dialog) {
        out.push("warning: no dialog appeared, accept is cancelled".into());
    }
    if !settled {
        out.push("warning: page still busy".into());
    }
    Ok(out.join("\n"))
}

/// frame ย่อยที่ซ่อนอยู่ (เช่น iframe ที่ Fiori เก็บแอปเก่าไว้) ไม่นับเป็นข้อความบนจอ
async fn frame_shown(s: &Session, frame: FrameId) -> bool {
    let shown = async {
        let owner = s.page.execute(GetFrameOwnerParams::new(frame)).await?.result.backend_node_id;
        let node = ResolveNodeParams::builder().backend_node_id(owner).build();
        let object = s.page.execute(node).await?.result.object.object_id.ok_or_else(|| anyhow!("no frame element"))?;
        let js = "function() { return this.getClientRects().length > 0 && getComputedStyle(this).visibility !== 'hidden' }";
        Ok::<_, anyhow::Error>(call_on(s, object, js).await? == Value::Bool(true))
    };
    shown.await.unwrap_or(false)
}

async fn visible_text(s: &Session) -> Result<String> {
    let mut out = String::new();
    for (index, frame) in s.frames().await?.into_iter().enumerate() {
        if index > 0 && !frame_shown(s, frame.clone()).await {
            continue;
        }
        let read = async {
            let context = s.page.frame_execution_context(frame).await?.ok_or_else(|| anyhow!("page is not readable"))?;
            s.eval_in(context, &format!("{PAGE_JS}.pageText()")).await
        };
        match read.await {
            Ok(Value::String(text)) => {
                out.push_str(&text);
                out.push('\n');
            }
            _ => bail!("could not read the page text"),
        }
    }
    Ok(out)
}

async fn call_on(s: &Session, object: RemoteObjectId, function: &str) -> Result<Value> {
    let params = CallFunctionOnParams::builder()
        .object_id(object)
        .function_declaration(function)
        .return_by_value(true)
        .build()
        .map_err(|e| anyhow!(e))?;
    let reply = s.page.execute(params).await?.result;
    if let Some(error) = reply.exception_details {
        bail!("page script failed: {}", error.text);
    }
    Ok(reply.result.value.unwrap_or(Value::Null))
}

/// ลองซ้ำจนผ่านหรือหมดเวลา
async fn expect(s: &Session, command: &Command) -> Result<String> {
    let what = command.arg(0, "text|no-text|url|visible|value|no-errors")?;
    let wanted_args = match what {
        "no-errors" => 1,
        "value" => 3,
        "text" | "no-text" | "url" | "visible" => 2,
        other => return Err(crate::usage(format!("unknown expectation {other}"))),
    };
    // ลืมใส่เครื่องหมายคำพูดต้องไม่กลายเป็นตรวจแค่คำแรก
    if command.args.len() != wanted_args {
        return Err(crate::usage(format!("expect {what} takes {} value(s). quote text that has spaces", wanted_args - 1)));
    }
    if what == "no-errors" {
        let logs = s.logs.lock().unwrap();
        if logs.failure_count == 0 {
            return Ok("pass: no errors".into());
        }
        bail!("expected no errors, got {}:\n{}", logs.failure_count, logs.failures.join("\n"));
    }
    let wanted = command.args[1].as_str();
    let deadline = Instant::now() + s.timeout();
    loop {
        // อ่านไม่ได้ = ยังไม่ผ่าน ลองใหม่จนหมดเวลา
        let checked: Result<(bool, String)> = async {
            Ok(match what {
                "text" => (visible_text(s).await?.contains(wanted), String::new()),
                "no-text" => (!visible_text(s).await?.contains(wanted), String::new()),
                "url" => {
                    let url = s.page.url().await?.unwrap_or_default();
                    (url.contains(wanted), url)
                }
                "visible" => (s.resolve(wanted).await.is_ok(), String::new()),
                _ => {
                    let object = s.resolve(wanted).await?;
                    let js = "function() { const i = this.matches('input,textarea,select') ? this : this.querySelector('input,textarea,select'); \
                              return { value: i ? i.value : this.innerText.trim(), secret: i?.type === 'password' } }";
                    let found = call_on(s, object, js).await?;
                    let value = found["value"].as_str().ok_or_else(|| anyhow!("element has no text value"))?;
                    let shown = if found["secret"] == Value::Bool(true) { "hidden".into() } else { value.to_string() };
                    (value == command.args[2], shown)
                }
            })
        }
        .await;
        if matches!(checked, Ok((true, _))) {
            return Ok(format!("pass: {what} {wanted}"));
        }
        if Instant::now() > deadline {
            let detail = match checked {
                Ok((_, actual)) if !actual.is_empty() => format!(" (actual: {actual})"),
                Ok(_) => String::new(),
                Err(error) => format!(" ({error:#})"),
            };
            bail!("expected {what} {}{detail}", command.args[1..].join(" "));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
/// ดึงไฟล์จาก URL ของแท็บปัจจุบันด้วย login เดิม (headless แสดง PDF ไม่ได้ จึงต้องบันทึกมาเปิดเอง)
async fn save(s: &Session, cwd: &Path, file: Option<&String>) -> Result<String> {
    const FETCH: &str = "fetch(location.href).then(async (r) => { \
        const bytes = new Uint8Array(await r.arrayBuffer()); let text = ''; \
        for (let i = 0; i < bytes.length; i += 32768) text += String.fromCharCode.apply(null, bytes.subarray(i, i + 32768)); \
        const url = new URL(location.href); \
        return { status: r.status, type: r.headers.get('content-type') ?? '', data: btoa(text), \
                 name: url.searchParams.get('filename') ?? decodeURIComponent(url.pathname.split('/').pop()) }; })";
    let contexts = s.contexts().await?;
    let found = s.eval_in(contexts[0], FETCH).await?;
    let status = found["status"].as_u64().unwrap_or(0);
    if !(200..300).contains(&status) {
        bail!("server answered {status}, nothing saved");
    }
    let kind = found["type"].as_str().unwrap_or("");
    let path = match file {
        Some(file) => cwd.join(file),
        None => {
            // ชื่อจาก server ใช้แค่ชื่อไฟล์ ไม่ให้พาออกนอกโฟลเดอร์
            let name = found["name"].as_str().and_then(|n| Path::new(n).file_name()).unwrap_or("download".as_ref());
            cwd.join(name)
        }
    };
    // session หมดอายุจะได้หน้า login (200 text/html) กลับมาแทน ห้ามบันทึกเป็น PDF
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) && !kind.contains("pdf") {
        bail!("expected a PDF but got {kind}, nothing saved");
    }
    let data = base64::engine::general_purpose::STANDARD.decode(found["data"].as_str().unwrap_or(""))?;
    std::fs::write(&path, &data)?;
    Ok(format!("{} ({} bytes, {kind})", path.display(), data.len()))
}

fn output_path(cwd: &Path, file: Option<&String>) -> PathBuf {
    match file {
        Some(file) => cwd.join(file),
        None => cwd.join(format!("skirnir-{}.png", std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis()))),
    }
}

async fn run_command(s: &mut Session, command: &Command, cwd: &Path) -> Result<String> {
    let confirmed = command.has("yes");
    Ok(match command.cmd.as_str() {
        "goto" => goto(s, command.arg(0, "url")?).await?,
        "reload" => {
            s.refs.clear();
            s.page.reload().await?;
            page_summary(s).await?
        }
        "back" => act(s, async |s| {
            s.page.evaluate_expression("history.back()").await?;
            Ok(())
        })
        .await?,
        "snapshot" => s.snapshot().await?,
        "click" => {
            let target = command.arg(0, "target")?.to_string();
            act(s, async |s| s.click(&target, confirmed).await).await?
        }
        "fill" => {
            let (target, text) = (command.arg(0, "target")?.to_string(), command.arg(1, "text")?.to_string());
            act(s, async |s| s.fill(&target, &text).await).await?
        }
        "press" => {
            let key = command.arg(0, "key")?.to_string();
            act(s, async |s| s.press(&key, confirmed).await).await?
        }
        "upload" => {
            let target = command.arg(0, "target")?.to_string();
            command.arg(1, "file")?;
            let mut files = Vec::new();
            for name in &command.args[1..] {
                let path = cwd.join(name);
                if !path.is_file() {
                    bail!("no such file: {}", path.display());
                }
                files.push(path.to_string_lossy().into_owned());
            }
            if !confirmed {
                return Err(crate::fail(4, "uploading sends files from this computer to the site. add --yes to allow"));
            }
            act(s, async |s| s.upload(&target, files).await).await?
        }
        "tab" => match command.args.first().map(String::as_str) {
            None | Some("list") => s.list_tabs().await?,
            Some(number) => {
                let number = number.parse().map_err(|_| crate::usage("tab [list | <number>]"))?;
                s.switch_tab(number).await?;
                page_summary(s).await?
            }
        },
        "select" => {
            let (target, value) = (command.arg(0, "target")?.to_string(), command.arg(1, "value")?.to_string());
            act(s, async |s| {
                let object = s.resolve(&target).await?;
                let error = s.call(&object, "choose", Some(&value)).await?;
                match error.as_str() {
                    Some("") | None => Ok(()),
                    Some(error) => bail!("{error}"),
                }
            })
            .await?
        }
        "wait" => {
            if let Some(seconds) = command.args.first() {
                let seconds: f64 = seconds.parse().map_err(|_| crate::usage("wait [seconds]"))?;
                tokio::time::sleep(Duration::from_secs_f64(seconds.clamp(0.0, 300.0))).await;
            }
            if !s.settle().await {
                bail!("page is still busy");
            }
            "ok".into()
        }
        "expect" => expect(s, command).await?,
        "text" => match command.args.first() {
            Some(target) => {
                let object = s.resolve(target).await?;
                let value = call_on(s, object, "function() { return this.innerText || this.value || '' }").await?;
                value.as_str().unwrap_or_default().to_string()
            }
            None => visible_text(s).await?,
        },
        "eval" => {
            let expression = command.arg(0, "javascript")?;
            let contexts = s.contexts().await?;
            let main = *contexts.first().ok_or_else(|| anyhow!("page has no script context"))?;
            serde_json::to_string_pretty(&s.eval_in(main, expression).await?)?
        }
        "screenshot" => {
            let path = output_path(cwd, command.args.first());
            let params = ScreenshotParams::builder()
                .format(CaptureScreenshotFormat::Png)
                .full_page(command.has("full"))
                .build();
            std::fs::write(&path, s.page.screenshot(params).await?)?;
            path.display().to_string()
        }
        "save" => save(s, cwd, command.args.first()).await?,
        "pdf" => {            let path = output_path(cwd, command.args.first()).with_extension("pdf");
            let data = s.page.execute(chromiumoxide::cdp::browser_protocol::page::PrintToPdfParams::default()).await?;
            let bytes: &str = data.result.data.as_ref();
            std::fs::write(&path, base64::engine::general_purpose::STANDARD.decode(bytes)?)?;
            path.display().to_string()
        }
        "messages" => {
            let mut all = Vec::new();
            for context in s.contexts().await? {
                if let Value::Array(items) = s.eval_in(context, &format!("{PAGE_JS}.messages()")).await? {
                    all.extend(items.iter().filter_map(|v| v.as_str().map(String::from)));
                }
            }
            if all.is_empty() { "no messages".into() } else { all.join("\n") }
        }
        "console" => {
            let logs = s.logs.lock().unwrap();
            logs.console
                .iter()
                .filter(|c| !command.has("errors") || c.0 == "error")
                .map(|c| format!("[{}] {}", c.0, c.1))
                .collect::<Vec<_>>()
                .join("\n")
        }
        "network" => {
            let logs = s.logs.lock().unwrap();
            logs.network
                .iter()
                .filter(|n| !command.has("failed") || n.0 == 0 || n.0 >= 400)
                .map(|n| format!("{} {} {}", n.0, n.1, n.2))
                .collect::<Vec<_>>()
                .join("\n")
        }
        "clear-logs" => {
            s.logs.lock().unwrap().clear();
            "ok".into()
        }
        "dialog" => {
            let accept = match command.arg(0, "accept|dismiss")? {
                "accept" => true,
                "dismiss" => false,
                _ => return Err(crate::usage("dialog accept|dismiss")),
            };
            if accept && !confirmed {
                return Err(crate::fail(4, "accepting a dialog may change data. add --yes to allow"));
            }
            s.logs.lock().unwrap().accept_next_dialog = accept;
            "ok: applies to the next dialog".into()
        }
        // ให้ผู้เรียกดึงหน้าต่างขึ้นมาเอง เพราะ process ที่ผู้ใช้เพิ่งคลิกเท่านั้นที่ Windows ยอมให้ทำ
        "focus" => s.pid.map(|p| p.to_string()).unwrap_or_default(),
        "status" => {
            let url = s.page.url().await?.unwrap_or_default();
            let logs = s.logs.lock().unwrap();
            format!("url: {url}\nheaded: {}\nerrors: {}", s.options.headed, logs.failure_count)
        }
        "auth" => match command.arg(0, "save")? {
            "save" => {
                let file = session::auth_file(command.arg(1, "name")?)?;
                std::fs::create_dir_all(file.parent().unwrap())?;
                std::fs::write(&file, serde_json::to_vec(&s.cookies().await?)?)?;
                format!("saved cookies to {} (this file is as sensitive as a password)", file.display())
            }
            _ => return Err(crate::usage("auth save <name> | auth delete <name> | auth list")),
        },
        other => return Err(crate::usage(format!("unknown command {other}. run: skirnir help"))),
    })
}
