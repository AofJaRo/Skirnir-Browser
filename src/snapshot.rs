//! สร้างข้อความสรุปหน้าจอจาก accessibility tree พร้อม ref (e1, e2, …) ไว้สั่งงานต่อ

use std::collections::HashMap;

use anyhow::Result;
use chromiumoxide::cdp::browser_protocol::accessibility::{AxNode, AxValue, GetFullAxTreeParams};

use crate::session::Session;

const SILENT: &[&str] = &["generic", "none", "InlineTextBox", "LineBreak", "RootWebArea", "group", "presentation"];
const ACTIONABLE: &[&str] = &[
    "button", "link", "textbox", "searchbox", "combobox", "checkbox", "radio", "switch", "tab", "menuitem", "option",
    "listitem", "gridcell", "cell", "row", "slider", "spinbutton", "columnheader", "heading", "treeitem",
];

fn text(value: &Option<AxValue>) -> String {
    let Some(value) = value.as_ref().and_then(|v| v.value.as_ref()) else { return String::new() };
    let raw = value.as_str().map(String::from).unwrap_or_else(|| value.to_string());
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Render<'a> {
    nodes: HashMap<&'a str, &'a AxNode>,
    refs: &'a mut HashMap<String, i64>,
    out: String,
}

impl Render<'_> {
    fn node(&mut self, id: &str, depth: usize, parent_name: &str) {
        let Some(&node) = self.nodes.get(id) else { return };
        let role = text(&node.role);
        let name = text(&node.name);
        let value = text(&node.value);
        let silent = node.ignored || (SILENT.contains(&role.as_str()) && name.is_empty()) || role == "InlineTextBox"
            || role == "RootWebArea";
        let repeated_text = role == "StaticText" && parent_name.contains(&name);
        let (mut next_depth, mut next_parent) = (depth, parent_name.to_string());
        if !silent && !repeated_text && role != "LineBreak" {
            self.out.push_str(&"  ".repeat(depth));
            if role == "StaticText" {
                self.out.push_str(&format!("- text \"{name}\""));
            } else {
                self.out.push_str(&format!("- {role}"));
                if !name.is_empty() {
                    self.out.push_str(&format!(" \"{name}\""));
                }
                if !value.is_empty() {
                    self.out.push_str(&format!(" value=\"{value}\""));
                }
                for property in node.properties.iter().flatten() {
                    let key = property.name.as_ref();
                    let state = property.value.value.as_ref().map(|v| v.to_string()).unwrap_or_default();
                    if matches!(key, "disabled" | "checked" | "expanded" | "selected" | "required" | "readonly")
                        && state != "false"
                    {
                        self.out.push_str(&format!(" [{key}]"));
                    }
                }
                if let Some(backend) = &node.backend_dom_node_id {
                    if ACTIONABLE.contains(&role.as_str()) || !name.is_empty() {
                        let reference = format!("e{}", self.refs.len() + 1);
                        self.out.push_str(&format!(" [ref={reference}]"));
                        self.refs.insert(reference, *backend.inner());
                    }
                }
                next_parent = name;
            }
            self.out.push('\n');
            next_depth += 1;
        }
        for child in node.child_ids.iter().flatten() {
            self.node(child.inner(), next_depth, &next_parent);
        }
    }
}

impl Session {
    pub async fn snapshot(&mut self) -> Result<String> {
        self.refs.clear();
        let mut out = String::new();
        for (index, frame) in self.frames().await?.into_iter().enumerate() {
            let url = self.page.frame_url(frame.clone()).await?.unwrap_or_default();
            let params = GetFullAxTreeParams::builder().frame_id(frame).build();
            // frame ที่เพิ่งถูกถอดออกระหว่างอ่านให้ข้ามไป
            let Ok(tree) = self.page.execute(params).await else { continue };
            let nodes = &tree.result.nodes;
            let mut render = Render {
                nodes: nodes.iter().map(|n| (n.node_id.inner().as_str(), n)).collect(),
                refs: &mut self.refs,
                out: String::new(),
            };
            if let Some(root) = nodes.first() {
                render.node(root.node_id.inner(), usize::from(index > 0), "");
            }
            if index > 0 {
                out.push_str(&format!("- frame {url}\n"));
            }
            out.push_str(&render.out);
        }
        Ok(out)
    }
}
