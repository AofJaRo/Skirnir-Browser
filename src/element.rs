//! แปลง target (ref / ui5= / text= / label= / css) เป็น element จริง แล้วกระทำกับมัน

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use chromiumoxide::cdp::browser_protocol::dom::{
    BackendNodeId, DescribeNodeParams, GetContentQuadsParams, GetNodeForLocationParams, Node, ResolveNodeParams,
    SetFileInputFilesParams,
};
use chromiumoxide::cdp::browser_protocol::input::{
    DispatchKeyEventParams, DispatchKeyEventType, DispatchMouseEventParams, DispatchMouseEventType, InsertTextParams,
    MouseButton,
};
use chromiumoxide::cdp::js_protocol::runtime::{
    CallArgument, CallFunctionOnParams, EvaluateParams, RemoteObjectId,
};
use serde_json::{Value, json};

use crate::session::{PAGE_JS, Session};

impl Session {
    /// รอจนเจอ element เดียว (เหมือน auto-wait) ถ้าเจอหลายตัวถือว่า error
    pub async fn resolve(&self, target: &str) -> Result<RemoteObjectId> {
        self.resolve_with(target, false).await
    }

    async fn resolve_with(&self, target: &str, hidden: bool) -> Result<RemoteObjectId> {
        if is_ref(target) {
            let Some(&node) = self.refs.get(target) else {
                return Err(crate::fail(1, format!("unknown ref {target}. run: skirnir snapshot")));
            };
            let params = ResolveNodeParams::builder().backend_node_id(BackendNodeId::new(node)).build();
            let object = self.page.execute(params).await.map_err(|_| anyhow!("stale ref {target}. run: skirnir snapshot"))?;
            return object.result.object.object_id.ok_or_else(|| anyhow!("stale ref {target}"));
        }
        let (kind, query) = ["ui5", "text", "label", "css"]
            .iter()
            .find_map(|k| Some((*k, target.strip_prefix(&format!("{k}="))?)))
            .unwrap_or(("css", target));
        let list = format!("{PAGE_JS}.find({}, {}, {hidden})", json!(kind), json!(query));
        let deadline = Instant::now() + self.timeout();
        loop {
            let mut found = Vec::new();
            for context in self.contexts().await? {
                let count = self.eval_in(context, &format!("{list}.length")).await?.as_u64().unwrap_or(0);
                if count > 0 {
                    found.push((context, count));
                }
            }
            let total: u64 = found.iter().map(|f| f.1).sum();
            if total == 1 {
                let params = EvaluateParams::builder()
                    .expression(format!("{list}[0]"))
                    .context_id(found[0].0)
                    // ต้องการตัว element ไม่ใช่สำเนาค่า (library ตั้ง true ให้เอง)
                    .return_by_value(false)
                    .build()
                    .map_err(|e| anyhow!(e))?;
                let result = self.page.evaluate_expression(params).await?;
                return result.object().object_id.clone().ok_or_else(|| anyhow!("element disappeared: {target}"));
            }
            if total > 1 {
                bail!("{total} elements match {target}. narrow it down, or use a ref from: skirnir snapshot");
            }
            if Instant::now() > deadline {
                bail!("not found: {target}");
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// เรียกฟังก์ชันใน page.js โดยให้ element เป็น argument ตัวแรก
    pub async fn call(&self, object: &RemoteObjectId, function: &str, extra: Option<&str>) -> Result<Value> {
        let mut params = CallFunctionOnParams::builder()
            .object_id(object.clone())
            // ต้องมีวงเล็บ: page.js ขึ้นต้นด้วย comment ถ้าเขียน return ตามตรง JS จะคืน undefined ทันที
            .function_declaration(format!("function(extra) {{ return ({PAGE_JS}).{function}(this, extra) }}"))
            .return_by_value(true);
        if let Some(extra) = extra {
            params = params.argument(CallArgument::builder().value(json!(extra)).build());
        }
        let response = self.page.execute(params.build().map_err(|e| anyhow!(e))?).await?.result;
        if let Some(error) = response.exception_details {
            bail!("page script failed: {}", error.text);
        }
        // ทุกฟังก์ชันที่เรียกต้องคืนค่า ถ้าว่างแปลว่ามันไม่ได้รัน ห้ามปล่อยผ่าน
        response.result.value.ok_or_else(|| anyhow!("page script {function} returned nothing"))
    }

    pub async fn click(&self, target: &str, confirmed: bool) -> Result<()> {
        let object = self.resolve(target).await?;
        let deadline = Instant::now() + self.timeout();
        let probe = loop {
            let probe = self.call(&object, "probe", None).await?;
            match probe["error"].as_str() {
                None => break probe,
                Some(error) if Instant::now() > deadline => bail!("cannot click {target}: {error}"),
                Some(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        };
        guard(probe["label"].as_str().unwrap_or(""), confirmed)?;
        let target_object = object.clone();

        let quads = self.page.execute(GetContentQuadsParams::builder().object_id(object).build()).await?;
        let quad = quads.result.quads.first().ok_or_else(|| anyhow!("{target} has no visible box"))?;
        let points = quad.inner();
        let x = points.iter().step_by(2).sum::<f64>() / 4.0;
        let y = points.iter().skip(1).step_by(2).sum::<f64>() / 4.0;
        // สิ่งที่จะโดนกดจริงตรงพิกัดนี้ (อาจเป็นปุ่มข้างใน หรือ overlay จาก frame แม่)
        self.guard_point(target, &target_object, x, y, confirmed).await?;
        for kind in [DispatchMouseEventType::MouseMoved, DispatchMouseEventType::MousePressed, DispatchMouseEventType::MouseReleased] {
            let mut event = DispatchMouseEventParams::new(kind.clone(), x, y);
            if kind != DispatchMouseEventType::MouseMoved {
                event.button = Some(MouseButton::Left);
                event.click_count = Some(1);
            }
            self.page.execute(event).await?;
        }
        Ok(())
    }

    async fn guard_point(&self, target: &str, object: &RemoteObjectId, x: f64, y: f64, confirmed: bool) -> Result<()> {
        let at = GetNodeForLocationParams::builder().x(x as i64).y(y as i64).build().map_err(|e| anyhow!(e))?;
        let node = self.page.execute(at).await?.result.backend_node_id;
        let mut value = self.reaches(target, object, node).await?;
        // ไอคอนแบบ UI5 วาดด้วย ::before จึงได้ pseudo-element กลับมา ซึ่งใน JS ไม่มีทางย้อนไปหาเจ้าของ
        // ถ้ามันเป็นของ element ข้างในปุ่มที่สั่งกด ให้ตรวจที่เจ้าของแทน ถ้าเป็นของอย่างอื่นก็ยังถือว่าบัง
        if value["inside"] != Value::Bool(true) {
            // จำกัดความลึก: คำตอบที่ซ้อนเกินราว 60 ชั้น library ถอดรหัสไม่ได้แล้วคำสั่งจะค้าง
            let describe = DescribeNodeParams::builder().object_id(object.clone()).depth(20).build();
            if let Some(owner) = pseudo_owner(&self.page.execute(describe).await?.result.node, node) {
                value = self.reaches(target, object, owner).await?;
            }
        }
        guard(value["label"].as_str().unwrap_or(""), confirmed)?;
        if value["inside"] != Value::Bool(true) {
            bail!("cannot click {target}: covered by another element");
        }
        Ok(())
    }

    /// ถาม page.js ว่า node ตรงจุดคลิกอยู่ข้างในปุ่มที่สั่งกดไหม และมันชื่ออะไร
    async fn reaches(&self, target: &str, object: &RemoteObjectId, node: BackendNodeId) -> Result<Value> {
        let resolve = ResolveNodeParams::builder().backend_node_id(node).build();
        let hit = self.page.execute(resolve).await?.result.object.object_id.ok_or_else(|| anyhow!("cannot inspect {target}"))?;
        let params = CallFunctionOnParams::builder()
            .object_id(object.clone())
            .function_declaration(format!("function(hit) {{ return ({PAGE_JS}).reaches(this, hit) }}"))
            .argument(CallArgument::builder().object_id(hit).build())
            .return_by_value(true)
            .build()
            .map_err(|e| anyhow!(e))?;
        // ถ้าอยู่คนละ frame จะเรียกไม่ได้ แปลว่ามีอย่างอื่นบังอยู่
        let reply = self.page.execute(params).await.map_err(|_| anyhow!("cannot click {target}: covered by another frame"))?;
        reply.result.result.value.ok_or_else(|| anyhow!("cannot verify what {target} would click"))
    }

    /// ใส่ไฟล์ให้ช่องเลือกไฟล์โดยตรง ไม่เปิดหน้าต่างเลือกไฟล์ของ Windows
    pub async fn upload(&self, target: &str, files: Vec<String>) -> Result<()> {
        let object = self.resolve_with(target, true).await?;
        let params = CallFunctionOnParams::builder()
            .object_id(object)
            .function_declaration(format!("function() {{ return ({PAGE_JS}).fileInput(this) }}"))
            .return_by_value(false)
            .build()
            .map_err(|e| anyhow!(e))?;
        let found = self.page.execute(params).await?.result.result.object_id;
        let input = found.ok_or_else(|| anyhow!("{target} is not a single file field. point at one input"))?;
        if files.len() > 1 && self.call(&input, "multiple", None).await? != Value::Bool(true) {
            bail!("{target} takes one file only");
        }
        let params = SetFileInputFilesParams::builder().files(files).object_id(input).build().map_err(|e| anyhow!(e))?;
        self.page.execute(params).await?;
        Ok(())
    }

    pub async fn fill(&self, target: &str, text: &str) -> Result<()> {
        let object = self.resolve(target).await?;
        let error = self.call(&object, "focusForTyping", None).await?;
        if let Some(error) = error.as_str().filter(|e| !e.is_empty()) {
            bail!("cannot fill {target}: {error}");
        }
        if text.is_empty() {
            self.press("Delete", false).await?;
        } else {
            self.page.execute(InsertTextParams::new(text)).await?;
        }
        // ย้าย focus ออกเพื่อให้ UI5 ยิง change event
        self.press("Tab", false).await
    }

    /// เช่น Enter, Escape, F4, ctrl+s, a
    pub async fn press(&self, combo: &str, confirmed: bool) -> Result<()> {
        let mut parts: Vec<&str> = combo.split('+').collect();
        let name = parts.pop().filter(|k| !k.is_empty()).ok_or_else(|| crate::usage("press <key>"))?;
        let mut modifiers = 0;
        for part in parts {
            modifiers |= match part.to_lowercase().as_str() {
                "alt" => 1,
                "ctrl" => 2,
                "meta" => 4,
                "shift" => 8,
                other => return Err(crate::usage(format!("unknown modifier {other}"))),
            };
        }
        if modifiers & 2 != 0 && name.eq_ignore_ascii_case("s") && !confirmed {
            return Err(crate::fail(4, "ctrl+s saves data. add --yes to allow"));
        }
        if matches!(name, "Enter" | "Space" | " ") {
            // ถามทุก frame ว่า focus อยู่ที่ไหน (frame ต่างโดเมนมองจากแม่ไม่เห็น)
            let kind = if name == "Enter" { "Enter" } else { "Space" };
            let expression = format!("({PAGE_JS}).focusedLabel('{kind}')");
            let mut found = false;
            for context in self.contexts().await? {
                if let Value::String(label) = self.eval_in(context, &expression).await? {
                    found = true;
                    guard(&label, confirmed)?;
                }
            }
            if !found && !confirmed {
                return Err(crate::fail(4, "cannot tell which element has focus. add --yes to allow"));
            }
        }
        let (key, code, virtual_code, text) = key_info(name)?;
        let mut down = DispatchKeyEventParams::new(DispatchKeyEventType::KeyDown);
        down.key = Some(key.clone());
        down.code = Some(code);
        down.windows_virtual_key_code = Some(virtual_code);
        down.modifiers = Some(modifiers);
        down.text = text.filter(|_| modifiers & 7 == 0);
        let mut up = down.clone();
        up.r#type = DispatchKeyEventType::KeyUp;
        up.text = None;
        self.page.execute(down).await?;
        self.page.execute(up).await?;
        Ok(())
    }
}

/// element ใต้ `node` (รวมตัวเอง) ที่เป็นเจ้าของ pseudo-element ตัวนี้
fn pseudo_owner(node: &Node, pseudo: BackendNodeId) -> Option<BackendNodeId> {
    if node.pseudo_elements.iter().flatten().any(|p| p.backend_node_id == pseudo) {
        return Some(node.backend_node_id);
    }
    node.children.iter().flatten().chain(node.shadow_roots.iter().flatten()).find_map(|child| pseudo_owner(child, pseudo))
}

fn guard(label: &str, confirmed: bool) -> Result<()> {
    if confirmed {
        return Ok(());
    }
    match crate::policy::is_risky(label) {
        Ok(false) => Ok(()),
        Ok(true) => {
            let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
            Err(crate::fail(4, format!("blocked: \"{label}\" looks like it changes data. add --yes to allow")))
        }
        Err(e) => Err(crate::fail(4, format!("blocked: cannot read risky-words.txt ({e}). save it as UTF-8, or add --yes to allow"))),
    }
}

pub fn is_ref(target: &str) -> bool {
    target.strip_prefix('e').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn key_info(name: &str) -> Result<(String, String, i64, Option<String>)> {
    let named = |code: i64, text: Option<&str>| (name.to_string(), name.to_string(), code, text.map(String::from));
    Ok(match name {
        "Enter" => named(13, Some("\r")),
        "Tab" => named(9, None),
        "Escape" => named(27, None),
        "Backspace" => named(8, None),
        "Delete" => named(46, None),
        "Space" => (" ".into(), "Space".into(), 32, Some(" ".into())),
        "ArrowLeft" => named(37, None),
        "ArrowUp" => named(38, None),
        "ArrowRight" => named(39, None),
        "ArrowDown" => named(40, None),
        "Home" => named(36, None),
        "End" => named(35, None),
        "PageUp" => named(33, None),
        "PageDown" => named(34, None),
        _ => {
            if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<i64>().ok()).filter(|n| (1..=12).contains(n)) {
                named(111 + n, None)
            } else if name.chars().count() == 1 {
                let c = name.chars().next().unwrap();
                let code = if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() as i64 } else { 0 };
                (name.into(), String::new(), code, Some(name.into()))
            } else {
                return Err(crate::usage(format!("unknown key {name}")));
            }
        }
    })
}
