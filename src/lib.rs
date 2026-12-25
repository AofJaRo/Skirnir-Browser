//! skirnir — background browser CLI สำหรับทดสอบเว็บแอป (เน้น SAP Fiori / UI5)

mod args;
mod daemon;
mod element;
mod policy;
mod script;
mod session;
mod snapshot;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use args::Command;

/// session ของหน้าต่างที่เปิดด้วยการดับเบิลคลิก
const WINDOW_SESSION: &str = "window";

const HELP: &str = "skirnir (skr) - background browser CLI

session   open [url] [--headed] [--insecure] [--auth name] [--viewport WxH] [--lang th-TH] [--timeout ms] [--browser edge|chrome|path]
          status | show | hide | close
          auth save <name> | auth list | auth delete <name>
page      goto <url> | reload | back | snapshot | text [target] | screenshot [file] [--full] | pdf [file] | save [file]
          tab [list | <number>]
act       click <target> [--yes] | fill <target> <text> | press <key> [--yes] | select <target> <value>
          upload <target> <file>... --yes
          dialog accept --yes | dialog dismiss
check     wait [seconds] | expect text|no-text|url <s> | expect visible <target> | expect value <target> <s> | expect no-errors
debug     console [--errors] | network [--failed] | messages | eval <js> | clear-logs
test      run <file> [--report dir] [--keep-going]

target    e12                      ref จาก snapshot
          ui5=Button[text=Save]    control ของ UI5 (text, id, label หรือ property อื่น)
          text=Search  label=Supplier  css=#id
global    --session <name>

exit      0 ok, 1 failed, 2 usage, 3 no session, 4 blocked (ต้องใส่ --yes)";

#[derive(Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
}

#[derive(Serialize, Deserialize)]
pub struct Request {
    pub token: String,
    pub cwd: PathBuf,
    pub command: Command,
}

#[derive(Serialize, Deserialize)]
pub struct Reply {
    pub exit: u8,
    pub out: String,
}

#[derive(Debug)]
pub struct Failure {
    exit: u8,
    message: String,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

pub fn fail(exit: u8, message: impl Into<String>) -> anyhow::Error {
    Failure { exit, message: message.into() }.into()
}

pub fn usage(message: impl Into<String>) -> anyhow::Error {
    fail(2, message)
}

pub fn exit_code(error: &anyhow::Error) -> u8 {
    error.downcast_ref::<Failure>().map_or(1, |f| f.exit)
}

pub fn home() -> PathBuf {
    std::env::var_os("SKIRNIR_HOME").map(PathBuf::from).unwrap_or_else(|| {
        std::env::home_dir().unwrap_or_else(std::env::temp_dir).join(".skirnir")
    })
}

pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(usage("name: letters, digits, - and _ only"));
    }
    Ok(())
}

pub fn session_file(name: &str) -> Result<PathBuf> {
    check_name(name)?;
    Ok(home().join("sessions").join(format!("{name}.json")))
}

pub fn random_hex(bytes: usize) -> Result<String> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).map_err(|e| anyhow::anyhow!("random: {e}"))?;
    Ok(buffer.iter().map(|b| format!("{b:02x}")).collect())
}

async fn connect(name: &str) -> Option<(TcpStream, String)> {
    let endpoint: Endpoint = serde_json::from_slice(&std::fs::read(session_file(name).ok()?).ok()?).ok()?;
    let stream = TcpStream::connect(("127.0.0.1", endpoint.port)).await.ok()?;
    Some((stream, endpoint.token))
}

/// เปิด daemon แยกจาก terminal ไม่มีหน้าต่าง
fn spawn_daemon(name: &str) -> Result<()> {
    std::fs::create_dir_all(home())?;
    let log = std::fs::File::create(home().join(format!("daemon-{name}.log")))?;
    let mut command = std::process::Command::new(std::env::current_exe()?);
    // Windows ใส่ตัวนี้ให้ exe ที่เพิ่งเปลี่ยนไฟล์เมื่อดับเบิลคลิก และ Edge ที่สืบทอดไปจะจบทันทีโดยไม่เปิดอะไร
    command.env_remove("__COMPAT_LAYER");
    command.args(["__daemon", name]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        // ไม่ให้ daemon รับ pipe ของผู้เรียกไปถือ ไม่เช่นนั้นสคริปต์ที่อ่านผลลัพธ์จะค้าง
        for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            unsafe { SetHandleInformation(GetStdHandle(id), HANDLE_FLAG_INHERIT, 0) };
        }
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn()?;
    Ok(())
}

/// ส่งคำสั่งไปที่ daemon ของ session ถ้าเป็น open และยังไม่มี daemon จะเปิดให้
pub async fn send(session: &str, command: &Command) -> Result<Reply> {
    let mut connection = connect(session).await;
    if connection.is_none() && command.cmd == "open" {
        let _ = std::fs::remove_file(session_file(session)?);
        spawn_daemon(session)?;
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            connection = connect(session).await;
            if connection.is_some() {
                break;
            }
        }
    }
    let Some((stream, token)) = connection else {
        return Ok(Reply { exit: 3, out: "no session. run: skirnir open <url>".into() });
    };
    let (read, mut write) = stream.into_split();
    let request = Request { token, cwd: std::env::current_dir()?, command: command.clone() };
    write.write_all(format!("{}\n", serde_json::to_string(&request)?).as_bytes()).await?;
    let mut line = String::new();
    BufReader::new(read).read_line(&mut line).await?;
    serde_json::from_str(&line).context("the session stopped unexpectedly. run: skirnir open <url>")
}

/// คำสั่งที่ไม่ต้องใช้ browser
fn local(command: &Command) -> Result<Option<String>> {
    Ok(match (command.cmd.as_str(), command.args.first().map(String::as_str)) {
        ("" | "help", _) => Some(HELP.into()),
        ("auth", Some("list")) => {
            let names: Vec<String> = std::fs::read_dir(home().join("auth"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| Some(e.path().file_stem()?.to_string_lossy().into_owned()))
                .collect();
            Some(if names.is_empty() { "no saved auth".into() } else { names.join("\n") })
        }
        ("auth", Some("delete")) => {
            std::fs::remove_file(session::auth_file(command.arg(1, "name")?)?).context("no such saved auth")?;
            Some("deleted".into())
        }
        _ => None,
    })
}

async fn client(argv: Vec<String>) -> Result<u8> {
    let command = args::parse(&argv)?;
    if let Some(out) = local(&command)? {
        println!("{out}");
        return Ok(0);
    }
    if command.cmd == "run" {
        return script::run(&command).await;
    }
    let reply = send(command.flag("session").unwrap_or("default"), &command).await?;
    if reply.exit == 0 {
        println!("{}", reply.out.trim_end());
    } else {
        eprintln!("error: {}", reply.out.trim_end());
    }
    Ok(reply.exit)
}

/// ดับเบิลคลิกจาก Explorer: console นี้มีเราอยู่ process เดียว ต่างจากรันใน terminal ที่มี shell อยู่ด้วย
fn double_clicked() -> bool {
    #[cfg(windows)]
    {
        use std::io::IsTerminal;
        use windows_sys::Win32::System::Console::GetConsoleProcessList;
        let mut ids = [0u32; 2];
        std::io::stdout().is_terminal() && unsafe { GetConsoleProcessList(ids.as_mut_ptr(), 2) } == 1
    }
    #[cfg(not(windows))]
    false
}

/// เปิดหน้าต่าง browser ใน session "window" แยกจาก session ที่ใช้ทดสอบ
async fn open_window() -> Result<u8> {
    const SESSION: &str = WINDOW_SESSION;
    let command = |words: &[&str]| args::parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    // ยังมีหน้าต่างเปิดอยู่แล้ว ไม่ต้องทำอะไร
    if connect(SESSION).await.is_some() {
        if let Ok(reply) = send(SESSION, &command(&["focus"])?).await
            && reply.exit == 0
        {
            if let Ok(pid) = reply.out.trim().parse() {
                window::raise(pid);
            }
            return Ok(0);
        }
        // ผู้ใช้ปิดหน้าต่างไปแล้ว ล้าง session เก่าก่อน
        let _ = send(SESSION, &command(&["close"])?).await;
        for _ in 0..100 {
            if !session_file(SESSION)?.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let reply = send(SESSION, &command(&["open", "--headed"])?).await?;
    anyhow::ensure!(reply.exit == 0, "{}", reply.out.trim_end());
    Ok(0)
}

#[tokio::main]
pub async fn run() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let clicked = argv.is_empty() && double_clicked();
    let result = match argv.as_slice() {
        [mode, name] if mode == "__daemon" => daemon::run(name).await.map(|()| 0),
        _ if clicked => open_window().await,
        _ => client(argv).await,
    };
    // หน้าต่างดำจะปิดตามโปรแกรม ค้างไว้ให้อ่าน error ก่อน
    if let Err(error) = &result
        && clicked
    {
        let message = format!("error: {error:#}");
        let _ = std::fs::write(home().join("window-error.log"), &message);
        eprintln!("{message}\nกด Enter เพื่อปิด");
        let _ = std::io::stdin().read_line(&mut String::new());
        return ExitCode::from(1);
    }
    match result {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(exit_code(&error))
        }
    }
}
