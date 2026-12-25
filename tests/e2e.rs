//! เรียก skirnir.exe จริงกับหน้าเว็บจำลอง ต้องมี Edge หรือ Chrome ในเครื่อง

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;

const APP: &str = r#"<!doctype html><meta charset="utf-8"><title>Demo app</title>
<label for="s">Supplier</label><input id="s">
<select aria-label="Plant"><option value="">-</option><option value="1010">Hamburg</option></select>
<button onclick="setTimeout(() => out.textContent = 'found ' + s.value, 700); fetch('/slow')">Search</button>
<button onclick="out.textContent='saved'">Save</button>
<button onclick="out.textContent = confirm('Sure?') ? 'yes' : 'no'">Ask</button>
<button disabled>Locked</button>
<div id="bar" style="width:300px;height:60px;display:flex"><button title="Delete item" style="width:300px" onclick="out.textContent='removed'">X</button></div>
<p id="out">idle</p>
<style>.ico{display:inline-block}.ico::before{content:"\2750";display:block;width:32px;height:25px}</style>
<span class="ico" role="button" aria-label="Show Value Help" onclick="out.textContent='value help'"></span>
<div id="wrap" style="display:inline-block"><span class="ico" role="button" aria-label="Delete row" onclick="out.textContent='row removed'"></span></div>
<button onclick="dlg.style.display='block'">Open dialog</button>
<div id="dlg" style="display:none"><div id="sap-ui-blocklayer-popup" class="sapUiBLy" style="position:fixed;inset:0;background:#0004"></div>
<div role="dialog" style="position:fixed;top:10px;left:10px;background:#fff"><button onclick="dlg.style.display='none'">Close dialog</button></div></div>
<input type="file" id="f" style="display:none" onchange="out.textContent = 'got ' + this.files[0].name"><label for="f">Choose file</label>
<a href="/child" target="_blank">Open child</a>
<button onclick="out.textContent='custom'">Frobnicate</button><button onclick="out.textContent='bought'">Checkout</button>
<x-card></x-card><x-btn>Submit</x-btn>
<button id="child-shadow" onclick="out.textContent='revoked'"><x-i18n></x-i18n></button>
<x-role role="button" aria-label="Purchase"></x-role>
<x-banner></x-banner>
<div id="two"><input type="file"><input type="file"></div><script>
const make = (tag, props) => Object.assign(document.createElement(tag), props);
customElements.define('x-card', class extends HTMLElement { connectedCallback() {
  const input = make('input', { id: 'q' }), result = make('p', {});
  const button = make('button', { textContent: 'Shadow go', onclick: () => result.textContent = 'shadow says ' + input.value });
  this.attachShadow({ mode: 'open' }).append(make('label', { htmlFor: 'q', textContent: 'Shadow field' }), input, button, result);
} });
customElements.define('x-btn', class extends HTMLElement { connectedCallback() {
  const button = make('button', {});
  button.append(make('slot', {}));
  this.attachShadow({ mode: 'open' }).append(button);
} });
customElements.define('x-i18n', class extends HTMLElement { connectedCallback() {
  this.attachShadow({ mode: 'open' }).append(make('span', { textContent: 'Revoke' }));
} });
customElements.define('x-role', class extends HTMLElement { connectedCallback() {
  this.attachShadow({ mode: 'open' }).append(make('div', { tabIndex: 0, textContent: 'go', onkeydown: (e) => { if (e.key === 'Enter') out.textContent = 'purchased'; } }));
} });
customElements.define('x-banner', class extends HTMLElement { connectedCallback() {
  const root = this.attachShadow({ mode: 'open' }), wrapper = make('div', {});
  wrapper.style.display = 'contents';
  wrapper.append(make('b', { textContent: 'wrapped notice' }));
  root.append(document.createTextNode('bare notice'), wrapper);
} });
</script>
<iframe src="http://localhost:PORT/child" width="400" height="120"></iframe>"#;

const CHILD: &str = r#"<!doctype html><title>child</title>
<button onclick="this.textContent='clicked inside'">Inner</button><button onclick="this.textContent='gone'">Delete</button>"#;

fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut buffer = [0u8; 4096];
                let n = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/");
                let (status, body) = match path {
                    "/" => ("200 OK", APP.replace("PORT", &port.to_string())),
                    "/child" => ("200 OK", CHILD.to_string()),
                    "/slow" => ("200 OK", "ok".to_string()),
                    p if p.starts_with("/form") => ("200 OK", "%PDF-1.4 demo".to_string()),
                    _ => ("404 Not Found", String::new()),
                };
                let kind = if path.starts_with("/form") { "application/pdf" } else { "text/html; charset=utf-8" };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    port
}

struct Cli {
    home: PathBuf,
}

impl Cli {
    fn run(&self, args: &[&str]) -> (i32, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_skirnir"))
            .args(args)
            .env("SKIRNIR_HOME", &self.home)
            .env("DEMO_SUPPLIER", "ACME")
            .current_dir(&self.home)
            .output()
            .unwrap();
        let text = [output.stdout, output.stderr].concat();
        (output.status.code().unwrap_or(-1), String::from_utf8_lossy(&text).into_owned())
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, text) = self.run(args);
        assert_eq!(code, 0, "skirnir {args:?} failed:\n{text}");
        text
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        self.run(&["close"]);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[test]
fn drives_a_page_in_the_background() {
    let port = serve();
    let home = std::env::temp_dir().join(format!("skirnir-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let skirnir = Cli { home };

    assert_eq!(skirnir.run(&["snapshot"]).0, 3, "no session yet");
    let url = format!("http://127.0.0.1:{port}/");
    assert!(skirnir.ok(&["open", &url]).contains("Demo app"));

    let snapshot = skirnir.ok(&["snapshot"]);
    assert!(snapshot.contains("button \"Search\" [ref=e"), "{snapshot}");
    assert!(snapshot.contains("button \"Inner\" [ref=e"), "cross-origin iframe missing:\n{snapshot}");

    // auto-wait: ผลลัพธ์มาช้า 700ms
    skirnir.ok(&["fill", "label=Supplier", "ACME"]);
    skirnir.ok(&["click", "text=Search"]);
    skirnir.ok(&["expect", "text", "found ACME"]);
    skirnir.ok(&["expect", "value", "#s", "ACME"]);
    skirnir.ok(&["select", "label=Plant", "Hamburg"]);
    skirnir.ok(&["expect", "value", "label=Plant", "1010"]);

    // กดปุ่มใน iframe ต่างโดเมนด้วย ref
    let inner = snapshot.lines().find(|l| l.contains("button \"Inner\"")).unwrap();
    let reference = inner.split("[ref=").nth(1).unwrap().trim_end_matches(']');
    skirnir.ok(&["click", reference]);
    skirnir.ok(&["expect", "text", "clicked inside"]);

    // ปุ่มที่เปลี่ยนข้อมูลต้องใส่ --yes
    let (code, text) = skirnir.run(&["click", "text=Save"]);
    assert_eq!(code, 4, "{text}");
    skirnir.ok(&["expect", "no-text", "saved", "--timeout", "1000"]);
    skirnir.ok(&["click", "text=Save", "--yes"]);
    skirnir.ok(&["expect", "text", "saved"]);

    // ไอคอนที่วาดด้วย ::before (แบบ UI5) ต้องกดได้ และไอคอนอันตรายยังต้องถูกกัน
    skirnir.ok(&["click", "label=Show Value Help"]);
    skirnir.ok(&["expect", "text", "value help"]);
    let (code, text) = skirnir.run(&["click", "label=Delete row"]);
    assert_eq!(code, 4, "icon button: {text}");
    // กดผ่านกล่องที่ครอบ: ชื่อกล่องว่าง ตัวกันต้องรู้จากเจ้าของ ::before
    let (code, text) = skirnir.run(&["click", "css=#wrap"]);
    assert_eq!(code, 4, "wrapped icon: {text}");
    // กล่องที่ซ้อนลึกมากต้องยังกดได้
    skirnir.ok(&["eval", "(() => { let e = document.body.appendChild(document.createElement('div')); e.id = 'deep'; for (let i = 0; i < 150; i++) e = e.appendChild(document.createElement('div')); e.textContent = 'bottom' })()"]);
    skirnir.ok(&["click", "css=#deep"]);

    // ฉากหลังของ dialog ไม่ใช่ตัวโหลด
    skirnir.ok(&["click", "text=Open dialog"]);
    skirnir.ok(&["wait", "--timeout", "3000"]);
    let (code, text) = skirnir.run(&["click", "label=Show Value Help", "--timeout", "1000"]);
    assert!(code == 1 && text.contains("covered"), "behind dialog: {code} {text}");
    skirnir.ok(&["click", "text=Close dialog"]);

    // dialog ถูกกด Cancel เป็นค่าเริ่มต้น
    assert!(skirnir.ok(&["click", "text=Ask"]).contains("dismiss"));
    skirnir.ok(&["expect", "text", "no"]);

    let (code, text) = skirnir.run(&["click", "css=button[disabled]"]);
    assert!(code == 1 && text.contains("disabled"), "{code} {text}");

    // ทางเลี่ยงตัวกันที่ต้องปิด: กดผ่านกล่องที่ครอบปุ่ม และ Enter / Space ใน iframe ต่างโดเมน
    let (code, text) = skirnir.run(&["click", "css=#bar"]);
    assert_eq!(code, 4, "container click: {text}");
    let snapshot = skirnir.ok(&["snapshot"]);
    let danger = snapshot.lines().find(|l| l.contains("button \"Delete\"")).unwrap();
    let danger = danger.split("[ref=").nth(1).unwrap().trim_end_matches(']').to_string();
    skirnir.ok(&["eval", "document.querySelector('iframe').focus()"]);
    skirnir.ok(&["click", "css=button[onclick*='clicked inside']"]);
    skirnir.ok(&["press", "Tab"]);
    for key in ["Enter", "Space", " "] {
        let (code, text) = skirnir.run(&["press", key]);
        assert_eq!(code, 4, "press {key:?} on focused Delete ({danger}): {text}");
    }

    // expect ต้องไม่ผ่านเงียบ
    assert_eq!(skirnir.run(&["expect", "text", "found", "nothing-like-this"]).0, 2, "surplus argument");
    skirnir.ok(&["eval", "fetch('/missing')"]);
    skirnir.ok(&["eval", "(async () => { for (let i = 0; i < 520; i++) await fetch('/slow') })()"]);
    let (code, text) = skirnir.run(&["expect", "no-errors"]);
    assert!(code == 1 && text.contains("/missing"), "old error was forgotten: {code} {text}");

    // ค่าลับจาก env ต้องไม่โผล่ในผลลัพธ์แม้ตอนพลาด
    std::fs::write(skirnir.home.join("secret.skr"), "expect value #s ${DEMO_SUPPLIER}-x --timeout 500\n").unwrap();
    skirnir.ok(&["fill", "#s", "ACME"]);
    let (_, text) = skirnir.run(&["run", "secret.skr"]);
    assert!(!text.contains("ACME"), "secret leaked:\n{text}");

    skirnir.ok(&["screenshot", "shot.png"]);
    assert!(std::fs::metadata(skirnir.home.join("shot.png")).unwrap().len() > 1000);

    // สคริปต์ + รายงาน: ค่าจาก env ต้องไม่ถูกเขียนลงรายงาน
    std::fs::write(
        skirnir.home.join("flow.skr"),
        format!("# demo\ngoto {url}\nfill label=Supplier ${{DEMO_SUPPLIER}}\nclick text=Search\nexpect text \"found ACME\"\nclick text=NoSuchButton\nexpect text never\n"),
    )
    .unwrap();
    let (code, text) = skirnir.run(&["run", "flow.skr", "--report", "out"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("5 steps, 1 failed"), "{text}");
    let report = std::fs::read_to_string(skirnir.home.join("out/report.md")).unwrap();
    assert!(report.contains("${DEMO_SUPPLIER}"), "{report}");
    assert!(skirnir.home.join("out/line-6.png").is_file());
    assert!(std::fs::read_to_string(skirnir.home.join("out/junit.xml")).unwrap().contains("<failure>"));

    // save: ได้ไฟล์จาก URL ปัจจุบัน และไม่ยอมบันทึกหน้า HTML เป็น PDF
    let (code, text) = skirnir.run(&["save", "page.pdf"]);
    assert!(code == 1 && !skirnir.home.join("page.pdf").exists(), "{code} {text}");
    skirnir.ok(&["goto", &format!("{url}form?filename=..%2Fbill.pdf")]);
    skirnir.ok(&["save"]);
    assert_eq!(std::fs::read(skirnir.home.join("bill.pdf")).unwrap(), b"%PDF-1.4 demo");
    skirnir.ok(&["goto", &url]);

    // เปลี่ยนแค่ส่วนหลัง # ต้องไม่ค้าง และ reload ต้องโหลดใหม่จริง
    skirnir.ok(&["goto", &format!("{url}#one")]);
    skirnir.ok(&["eval", "window.marker = 1"]);
    skirnir.ok(&["goto", &format!("{url}#two")]);
    skirnir.ok(&["expect", "url", "#two"]);
    assert_eq!(skirnir.ok(&["eval", "window.marker ?? 0"]).trim(), "1");
    skirnir.ok(&["reload"]);
    assert_eq!(skirnir.ok(&["eval", "window.marker ?? 0"]).trim(), "0");
    skirnir.ok(&["goto", &url]);

    // shadow DOM: หา กรอก กด และอ่านข้อความข้างใน web component ได้
    skirnir.ok(&["fill", "label=Shadow field", "inside"]);
    skirnir.ok(&["click", "text=Shadow go"]);
    skirnir.ok(&["expect", "text", "shadow says inside"]);
    skirnir.ok(&["fill", "css=#q", "again"]);
    skirnir.ok(&["expect", "value", "css=#q", "again"]);
    // ข้อความที่ส่งเข้า slot ต้องยังถูกตัวกันมองเห็น
    let (code, text) = skirnir.run(&["click", "css=x-btn"]);
    assert_eq!(code, 4, "slotted button: {text}");

    // ข้อความของปุ่มอยู่ใน shadow ของลูก และปุ่มที่ focus อยู่ลึกใน shadow ต้องยังถูกกัน
    let (code, text) = skirnir.run(&["click", "css=#child-shadow"]);
    assert_eq!(code, 4, "label in a child's shadow: {text}");
    skirnir.ok(&["eval", "document.querySelector('x-role').shadowRoot.querySelector('div').focus()"]);
    let (code, text) = skirnir.run(&["press", "Enter"]);
    assert_eq!(code, 4, "enter inside a shadow role=button: {text}");
    skirnir.ok(&["expect", "text", "bare notice"]);
    skirnir.ok(&["expect", "text", "wrapped notice"]);
    let (code, text) = skirnir.run(&["upload", "css=#two", "Cargo-none", "--yes"]);
    assert_eq!(code, 1, "{text}");
    std::fs::write(skirnir.home.join("c.txt"), "c").unwrap();
    let (code, text) = skirnir.run(&["upload", "css=#two", "c.txt", "--yes"]);
    assert!(code == 1 && text.contains("file field"), "two inputs: {code} {text}");
    // ไฟล์คำของผู้ใช้ที่อ่านไม่ได้ ต้องไม่ปล่อยผ่านเงียบ ๆ
    std::fs::write(skirnir.home.join("risky-words.txt"), [0xbbu8, 0xd4, 0xb4]).unwrap();
    let (code, text) = skirnir.run(&["click", "text=Frobnicate"]);
    assert!(code == 4 && text.contains("risky-words.txt"), "{code} {text}");
    std::fs::remove_file(skirnir.home.join("risky-words.txt")).unwrap();

    // คำอันตรายที่เพิ่มในตัว และที่ผู้ใช้เพิ่มเอง    assert_eq!(skirnir.run(&["click", "text=Checkout"]).0, 4);
    skirnir.ok(&["click", "text=Frobnicate"]);
    std::fs::write(skirnir.home.join("risky-words.txt"), "# mine\nfrobnicate\n").unwrap();
    assert_eq!(skirnir.run(&["click", "text=Frobnicate"]).0, 4, "user word");

    // อัปโหลด: ไฟล์ออกจากเครื่องจึงต้อง --yes และเลือกผ่าน label ของ input ที่ซ่อนอยู่ได้
    std::fs::write(skirnir.home.join("a.txt"), "a").unwrap();
    std::fs::write(skirnir.home.join("b.txt"), "b").unwrap();
    assert_eq!(skirnir.run(&["upload", "css=#f", "a.txt"]).0, 4);
    skirnir.ok(&["upload", "css=#f", "a.txt", "--yes"]);
    skirnir.ok(&["expect", "text", "got a.txt"]);
    skirnir.ok(&["upload", "text=Choose file", "b.txt", "--yes"]);
    skirnir.ok(&["expect", "text", "got b.txt"]);
    let (code, text) = skirnir.run(&["upload", "css=#f", "missing.txt", "--yes"]);
    assert!(code == 1 && text.contains("missing.txt"), "{code} {text}");
    let (code, text) = skirnir.run(&["upload", "css=#f", "a.txt", "b.txt", "--yes"]);
    assert!(code == 1 && text.contains("one file"), "{code} {text}");

    // แท็บ: ตามไปแท็บใหม่ แล้วสลับกลับได้
    assert_eq!(skirnir.ok(&["tab"]).lines().count(), 1);
    skirnir.ok(&["click", "text=Open child"]);
    let tabs = skirnir.ok(&["tab", "list"]);
    assert!(tabs.lines().count() == 2 && tabs.contains("* 2 child"), "{tabs}");
    skirnir.ok(&["tab", "1"]);
    skirnir.ok(&["expect", "text", "got b.txt"]);
    skirnir.ok(&["tab", "2"]);
    skirnir.ok(&["expect", "url", "/child"]);
    assert_eq!(skirnir.run(&["tab", "9"]).0, 1);
    skirnir.ok(&["tab", "1"]);

    // สลับ headless ใหม่แล้วยังอยู่หน้าเดิม
    skirnir.ok(&["hide"]);
    skirnir.ok(&["expect", "url", &url]);
    skirnir.ok(&["close"]);
}
