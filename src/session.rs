//! browser หนึ่ง session ที่ daemon ถือไว้ข้ามคำสั่ง

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use chromiumoxide::Page;
use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::browser::{SetDownloadBehaviorBehavior, SetDownloadBehaviorParams};
use chromiumoxide::cdp::browser_protocol::network::{
    CookieParam, EventLoadingFailed, EventLoadingFinished, EventRequestWillBeSent, EventResponseReceived, ResourceType,
};
use chromiumoxide::cdp::browser_protocol::page::{EventJavascriptDialogOpening, FrameId, HandleJavaScriptDialogParams};
use chromiumoxide::cdp::browser_protocol::storage::{GetCookiesParams, SetCookiesParams};
use chromiumoxide::cdp::browser_protocol::system_info::GetProcessInfoParams;
use chromiumoxide::cdp::browser_protocol::target::{CloseTargetParams, GetTargetsParams};
use chromiumoxide::cdp::js_protocol::runtime::{
    EvaluateParams, EventConsoleApiCalled, EventExceptionThrown, ExecutionContextId,
};
use chromiumoxide::handler::viewport::Viewport;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::args::Command;

pub const PAGE_JS: &str = include_str!("page.js");
const LOG_LIMIT: usize = 500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Options {
    pub session: String,
    pub headed: bool,
    pub insecure: bool,
    pub width: u32,
    pub height: u32,
    pub lang: Option<String>,
    pub timeout_ms: u64,
    pub browser: Option<String>,
}

impl Options {
    pub fn from_command(command: &Command) -> Result<Self> {
        let (width, height) = command
            .flag("viewport")
            .unwrap_or("1440x900")
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .ok_or_else(|| crate::usage("--viewport must look like 1440x900"))?;
        let timeout_ms = match command.flag("timeout") {
            Some(t) => t.parse().map_err(|_| crate::usage("--timeout is in milliseconds"))?,
            None => 15_000,
        };
        Ok(Options {
            session: "default".into(),
            headed: command.has("headed"),
            insecure: command.has("insecure"),
            width,
            height,
            lang: command.flag("lang").map(String::from),
            timeout_ms,
            browser: command.flag("browser").map(String::from),
        })
    }
}

#[derive(Default)]
pub struct Logs {
    pub console: VecDeque<(String, String)>,
    pub network: VecDeque<(i64, String, String)>,
    pub dialogs: VecDeque<String>,
    pub accept_next_dialog: bool,
    pending: HashMap<String, (String, String, Instant)>,
    /// request ที่จบก่อนที่ event "เริ่ม" จะถูกประมวลผล (แต่ละชนิดมาคนละคิว)
    done: HashMap<String, Option<String>>,
    /// error เก็บแยกจาก log ปกติ เพื่อไม่ให้ถูกดันหายไป
    pub failures: Vec<String>,
    pub failure_count: usize,
}

fn push<T>(list: &mut VecDeque<T>, item: T) {
    list.push_back(item);
    if list.len() > LOG_LIMIT {
        list.pop_front();
    }
}

impl Logs {
    fn record_failure(&mut self, text: String) {
        self.failure_count += 1;
        if self.failures.len() < LOG_LIMIT {
            self.failures.push(text);
        }
    }

    fn request_failed(&mut self, method: String, url: String, error: String) {
        self.record_failure(format!("http 0 {method} {url} ({error})"));
        push(&mut self.network, (0, method, format!("{url} ({error})")));
    }

    fn finish(&mut self, id: &str, error: Option<String>) {
        match self.pending.remove(id) {
            Some((method, url, _)) => {
                if let Some(error) = error {
                    self.request_failed(method, url, error);
                }
            }
            None => {
                if self.done.len() > 2000 {
                    self.done.clear();
                }
                self.done.insert(id.to_string(), error);
            }
        }
    }

    pub fn clear(&mut self) {
        self.console.clear();
        self.network.clear();
        self.dialogs.clear();
        self.failures.clear();
        self.failure_count = 0;
    }
}

pub struct Session {
    pub browser: Browser,
    pub page: Page,
    pub options: Options,
    pub logs: Arc<Mutex<Logs>>,
    pub refs: HashMap<String, i64>,
    known_pages: Vec<String>,
    profile: PathBuf,
    _icon: Option<crate::window::IconKeeper>,
    /// มีค่าเฉพาะหน้าต่างที่มองเห็น
    pub pid: Option<u32>,
}

fn find_browser(wanted: Option<&str>) -> Result<PathBuf> {
    if let Some(path) = wanted.filter(|w| w.contains(['\\', '/'])) {
        return Ok(path.into());
    }
    let roots = ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"].map(|v| std::env::var(v).unwrap_or_default());
    let edge = (r"Microsoft\Edge\Application\msedge.exe", "edge");
    let chrome = (r"Google\Chrome\Application\chrome.exe", "chrome");
    [edge, chrome]
        .iter()
        .filter(|(_, name)| wanted.is_none_or(|w| w == *name))
        .flat_map(|(tail, _)| roots.iter().map(move |root| PathBuf::from(root).join(tail)))
        .find(|p| p.is_file())
        .context("Edge or Chrome not found. use --browser <path to exe>")
}

impl Session {
    pub async fn launch(options: Options, cookies: Vec<CookieParam>) -> Result<Self> {
        let profile = crate::home().join("profiles").join(&options.session).join(crate::random_hex(8)?);
        let mut config = BrowserConfig::builder()
            .chrome_executable(find_browser(options.browser.as_deref())?)
            .user_data_dir(&profile)
            .window_size(options.width, options.height)
            // หน้าต่างที่มองเห็นต้องให้หน้าเว็บพอดีกับหน้าต่างจริง ไม่เช่นนั้นส่วนล่างตกขอบและเลื่อนไม่ได้
            .viewport((!options.headed).then(|| Viewport { width: options.width, height: options.height, ..Default::default() }))
            .request_timeout(Duration::from_millis(options.timeout_ms));
        config = if options.session == crate::WINDOW_SESSION {
            // หน้าต่างที่คนใช้ท่องเว็บเอง: ไม่เอาค่าตั้งต้นของ library ที่ลดการป้องกัน
            config.disable_default_args().arg("no-first-run").arg("no-default-browser-check").arg("enable-automation")
        } else {
            // ปิด site isolation เพื่อให้คุม iframe ต่างโดเมนได้ (Fiori Launchpad)
            config.arg("disable-site-isolation-trials").arg(("disable-features", "IsolateOrigins,site-per-process"))
        };
        config = if options.headed { config.with_head() } else { config.new_headless_mode() };
        // library ยอมรับ certificate ผิดเป็นค่าเริ่มต้น เราให้ยอมเฉพาะเมื่อสั่ง --insecure
        config = if options.insecure { config.arg("ignore-certificate-errors") } else { config.respect_https_errors() };
        if let Some(lang) = &options.lang {
            config = config.arg(("lang", lang.as_str())).arg(("accept-lang", lang.as_str()));
        }

        let (browser, mut handler) = Browser::launch(config.build().map_err(|e| anyhow!(e))?).await?;
        tokio::spawn(async move { while handler.next().await.is_some() {} });

        let downloads = crate::home().join("downloads");
        std::fs::create_dir_all(&downloads)?;
        let behavior = SetDownloadBehaviorParams::builder()
            .behavior(SetDownloadBehaviorBehavior::Allow)
            .download_path(downloads.to_string_lossy())
            .build()
            .map_err(|e| anyhow!(e))?;
        browser.execute(behavior).await?;
        if !cookies.is_empty() {
            browser.execute(SetCookiesParams::new(cookies)).await?;
        }

        let page = browser.new_page("about:blank").await?;
        let logs = Arc::new(Mutex::new(Logs::default()));
        watch(&page, logs.clone(), options.session != crate::WINDOW_SESSION).await?;
        close_other_tabs(&browser, &page).await;
        let pid = if options.headed { browser_pid(&browser).await } else { None };
        let icon = pid.map(crate::window::keep_icon);
        let known_pages = browser.pages().await?.iter().map(|p| p.target_id().inner().clone()).collect();
        Ok(Session { browser, page, options, logs, refs: HashMap::new(), known_pages, profile, _icon: icon, pid })
    }

    pub fn timeout(&self) -> Duration {
        Duration::from_millis(self.options.timeout_ms)
    }

    /// ถ้ามีแท็บใหม่ (popup / target=_blank) ให้ย้ายไปแท็บนั้น
    pub async fn follow_new_tab(&mut self) -> Result<()> {
        // browser ที่ตายไปแล้วไม่ตอบเลย ต้องจำกัดเวลารอ ไม่เช่นนั้น daemon ค้างทั้งตัว
        let pages = tokio::time::timeout(Duration::from_secs(5), self.browser.pages())
            .await
            .ok()
            .and_then(Result::ok)
            .context("the browser is not responding. run: skirnir close")?;
        let alive: Vec<String> = pages.iter().map(|p| p.target_id().inner().clone()).collect();
        for page in &pages {
            let id = page.target_id().inner().clone();
            // แท็บที่ปิดไปทันทีจะติดตั้ง listener ไม่ได้ ให้ข้าม
            if !self.known_pages.contains(&id) && watch(page, self.logs.clone(), self.options.session != crate::WINDOW_SESSION).await.is_ok() {
                self.known_pages.push(id);
                self.page = page.clone();
                self.refs.clear();
            }
        }
        // แท็บปัจจุบันปิดไปแล้ว (เช่นหน้าต่าง SSO) กลับไปแท็บล่าสุดที่ยังอยู่
        if !alive.contains(self.page.target_id().inner()) {
            let last = self.known_pages.iter().rev().find_map(|id| pages.iter().find(|p| p.target_id().inner() == id));
            self.page = last.context("all tabs are closed. run: skirnir close")?.clone();
            self.refs.clear();
        }
        Ok(())
    }

    /// แท็บที่เปิดอยู่ เรียงตามลำดับที่เจอ
    async fn tabs(&self) -> Result<Vec<Page>> {
        let pages = self.browser.pages().await?;
        Ok(self.known_pages.iter().filter_map(|id| pages.iter().find(|p| p.target_id().inner() == id).cloned()).collect())
    }

    pub async fn list_tabs(&self) -> Result<String> {
        let mut lines = Vec::new();
        for (index, page) in self.tabs().await?.into_iter().enumerate() {
            let mark = if page.target_id() == self.page.target_id() { '*' } else { ' ' };
            let title = page.get_title().await?.unwrap_or_default();
            let url = page.url().await?.unwrap_or_default();
            lines.push(format!("{mark} {} {title}  {url}", index + 1));
        }
        Ok(lines.join("\n"))
    }

    pub async fn switch_tab(&mut self, number: usize) -> Result<()> {
        let tabs = self.tabs().await?;
        let page = number.checked_sub(1).and_then(|i| tabs.get(i)).context("no such tab. run: skirnir tab")?.clone();
        page.bring_to_front().await?;
        self.page = page;
        self.refs.clear();
        Ok(())
    }

    /// frame ทั้งหมดของแท็บ โดย main frame อยู่แรกสุด
    pub async fn frames(&self) -> Result<Vec<FrameId>> {
        let mut frames = self.page.frames().await?;
        let main = self.page.mainframe().await?;
        frames.sort_by_key(|f| Some(f) != main.as_ref());
        Ok(frames)
    }

    pub async fn contexts(&self) -> Result<Vec<ExecutionContextId>> {
        let mut out = Vec::new();
        for (index, frame) in self.frames().await?.into_iter().enumerate() {
            match self.page.frame_execution_context(frame).await {
                Ok(Some(context)) => out.push(context),
                // main frame อ่านไม่ได้ = ยังไม่รู้ว่าหน้าเป็นอย่างไร ห้ามถือว่าว่าง
                _ if index == 0 => bail!("page is not readable yet"),
                // frame ย่อยที่กำลังโหลดหรือเพิ่งถูกถอดออก
                _ => {}
            }
        }
        if out.is_empty() {
            bail!("page is not readable");
        }
        Ok(out)
    }

    pub async fn eval_in(&self, context: ExecutionContextId, expression: &str) -> Result<Value> {
        let params = EvaluateParams::builder()
            .expression(expression)
            .context_id(context)
            .return_by_value(true)
            .await_promise(true)
            .build()
            .map_err(|e| anyhow!(e))?;
        Ok(self.page.evaluate_expression(params).await?.value().cloned().unwrap_or(Value::Null))
    }

    async fn any_busy(&self) -> bool {
        let expression = format!("{PAGE_JS}.busy()");
        let Ok(contexts) = self.contexts().await else { return true };
        for (index, context) in contexts.into_iter().enumerate() {
            match self.eval_in(context, &expression).await {
                Ok(Value::Bool(false)) => {}
                Ok(_) => return true,
                Err(_) if index == 0 => return true,
                Err(_) => {}
            }
        }
        false
    }

    /// รอจนไม่มี request ค้างและไม่มี busy indicator ต่อเนื่อง 400ms  คืน false ถ้าหมดเวลา
    pub async fn settle(&self) -> bool {
        let deadline = Instant::now() + self.timeout();
        let mut quiet_since = None;
        while Instant::now() < deadline {
            // request ที่ค้างเกิน 10 วินาทีถือว่าเป็น long polling ไม่รอต่อ
            let in_flight =
                self.logs.lock().unwrap().pending.values().any(|p| p.2.elapsed() < Duration::from_secs(10));
            if !in_flight && !self.any_busy().await {
                if quiet_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(400) {
                    return true;
                }
            } else {
                quiet_since = None;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    }

    pub async fn cookies(&self) -> Result<Vec<Value>> {
        let cookies = self.browser.execute(GetCookiesParams::default()).await?.result.cookies;
        cookies.iter().map(|c| Ok(serde_json::to_value(c)?)).collect()
    }

    pub async fn close(mut self) {
        // ถ้าผู้ใช้ปิดหน้าต่างไปแล้ว คำสั่งปิดจะไม่มีใครตอบ ต้องจำกัดเวลารอ
        let _ = tokio::time::timeout(Duration::from_secs(3), self.browser.close()).await;
        if tokio::time::timeout(Duration::from_secs(5), self.browser.wait()).await.is_err() {
            let _ = self.browser.kill().await;
        }
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

/// แปลง cookie ที่อ่านมาให้ใส่กลับได้ โดย session cookie ต้องไม่มี expires
pub fn cookie_params(cookies: Vec<Value>) -> Result<Vec<CookieParam>> {
    cookies
        .into_iter()
        .map(|mut c| {
            if c["session"] == Value::Bool(true) {
                c.as_object_mut().map(|o| o.remove("expires"));
            }
            Ok(serde_json::from_value(c)?)
        })
        .collect()
}

pub fn auth_file(name: &str) -> Result<PathBuf> {
    crate::check_name(name)?;
    Ok(crate::home().join("auth").join(format!("{name}.json")))
}

pub fn load_auth(name: &str) -> Result<Vec<CookieParam>> {
    let file = auth_file(name)?;
    if !file.is_file() {
        bail!("no saved auth \"{name}\". use: skirnir auth save {name}");
    }
    cookie_params(serde_json::from_slice(&std::fs::read(file)?)?)
}

/// Edge เปิดแท็บของตัวเองมาด้วยตอนเริ่ม ปิดให้เหลือแท็บที่เราคุม
async fn close_other_tabs(browser: &Browser, keep: &Page) {
    let Ok(targets) = browser.execute(GetTargetsParams::default()).await else { return };
    for target in &targets.result.target_infos {
        if target.r#type == "page" && target.target_id != *keep.target_id() {
            let _ = browser.execute(CloseTargetParams::new(target.target_id.clone())).await;
        }
    }
}

/// process หลักของ browser ซึ่งเป็นเจ้าของหน้าต่าง
async fn browser_pid(browser: &Browser) -> Option<u32> {
    let info = browser.execute(GetProcessInfoParams::default()).await.ok()?;
    info.result.process_info.iter().find(|p| p.r#type == "browser").and_then(|p| u32::try_from(p.id).ok())
}

async fn watch(page: &Page, logs: Arc<Mutex<Logs>>, answer_dialogs: bool) -> Result<()> {
    macro_rules! on {
        ($event:ty, |$e:ident, $logs:ident| $body:block) => {{
            let mut stream = page.event_listener::<$event>().await?;
            let shared = logs.clone();
            tokio::spawn(async move {
                while let Some($e) = stream.next().await {
                    let mut $logs = shared.lock().unwrap();
                    $body
                }
            });
        }};
    }
    on!(EventRequestWillBeSent, |e, logs| {
        if matches!(e.r#type, Some(ResourceType::Xhr | ResourceType::Fetch | ResourceType::Document)) {
            let (method, url) = (e.request.method.clone(), e.request.url.clone());
            match logs.done.remove(e.request_id.inner()) {
                Some(Some(error)) => logs.request_failed(method, url, error),
                Some(None) => {}
                None => {
                    logs.pending.insert(e.request_id.inner().clone(), (method, url, Instant::now()));
                }
            }
        }
    });
    on!(EventResponseReceived, |e, logs| {
        let method = logs.pending.get(e.request_id.inner()).map(|p| p.0.clone()).unwrap_or_else(|| "GET".into());
        let entry = (e.response.status, method, e.response.url.clone());
        if entry.0 >= 400 {
            logs.record_failure(format!("http {} {} {}", entry.0, entry.1, entry.2));
        }
        push(&mut logs.network, entry);
    });
    on!(EventLoadingFinished, |e, logs| {
        logs.finish(e.request_id.inner(), None);
    });
    on!(EventLoadingFailed, |e, logs| {
        let error = (e.canceled != Some(true)).then(|| e.error_text.clone());
        logs.finish(e.request_id.inner(), error);
    });
    on!(EventConsoleApiCalled, |e, logs| {
        let text: Vec<String> = e
            .args
            .iter()
            .map(|a| match (&a.value, &a.description) {
                (Some(Value::String(s)), _) => s.clone(),
                (Some(v), _) => v.to_string(),
                (None, Some(d)) => d.clone(),
                (None, None) => String::new(),
            })
            .collect();
        let (kind, text) = (e.r#type.as_ref().to_string(), text.join(" "));
        if kind == "error" {
            logs.record_failure(format!("console: {text}"));
        }
        push(&mut logs.console, (kind, text));
    });
    on!(EventExceptionThrown, |e, logs| {
        let details = &e.exception_details;
        let text = details.exception.as_ref().and_then(|x| x.description.clone()).unwrap_or(details.text.clone());
        logs.record_failure(format!("console: uncaught: {text}"));
        push(&mut logs.console, ("error".into(), format!("uncaught: {text}")));
    });

    // หน้าต่างที่ผู้ใช้ใช้เองต้องเห็นและตอบ dialog เอง
    if !answer_dialogs {
        return Ok(());
    }
    // dialog ของ browser บล็อกหน้าเว็บ ต้องตอบทันที ค่าเริ่มต้นคือกด Cancel
    let mut dialogs = page.event_listener::<EventJavascriptDialogOpening>().await?;
    let page = page.clone();
    tokio::spawn(async move {
        while let Some(e) = dialogs.next().await {
            let accept = {
                let mut logs = logs.lock().unwrap();
                let accept = std::mem::take(&mut logs.accept_next_dialog);
                let line = format!("{}: {} -> {}", e.r#type.as_ref(), e.message, if accept { "accept" } else { "dismiss" });
                push(&mut logs.dialogs, line);
                accept
            };
            let _ = page.execute(HandleJavaScriptDialogParams::new(accept)).await;
        }
    });
    Ok(())
}
