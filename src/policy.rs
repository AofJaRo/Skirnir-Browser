//! กติกาว่าการกดไหน "เปลี่ยนข้อมูลจริง" และต้องใส่ --yes ก่อน
//! แก้รายการให้ตรงกับระบบของคุณได้ ไฟล์นี้คือที่เดียวที่ตัดสินเรื่องนี้

const RISKY_EN: &[&str] = &[
    "save", "post", "delete", "remove", "submit", "release", "activate", "approve", "reject", "confirm", "send",
    "pay", "reverse",
];
const RISKY_TH: &[&str] = &["บันทึก", "ลบ", "ส่งอนุมัติ", "ส่งข้อมูล", "ผ่านรายการ", "อนุมัติ", "ปฏิเสธ", "ยืนยัน", "ชำระ", "กลับรายการ"];

/// `label` คือข้อความบนปุ่ม รวม aria-label / title
pub fn is_risky(label: &str) -> bool {
    let lower = label.to_lowercase();
    // ภาษาอังกฤษเทียบทั้งคำ เพื่อไม่ให้ "Postal Code" ติดเพราะมีคำว่า post
    lower.split(|c: char| !c.is_ascii_alphabetic()).any(|w| RISKY_EN.contains(&w))
        || RISKY_TH.iter().any(|w| label.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_data_changing_buttons_only() {
        for label in ["Save", "Post Goods", "DELETE", "บันทึกเอกสาร", "Approve (2)"] {
            assert!(is_risky(label), "{label}");
        }
        for label in ["Postal Code", "Search", "Display", "Sender", "ค้นหา", "Cancel"] {
            assert!(!is_risky(label), "{label}");
        }
    }
}
