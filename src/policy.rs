//! กติกาว่าการกดไหน "เปลี่ยนข้อมูลจริง" และต้องใส่ --yes ก่อน
//! รายการในตัวอยู่ที่นี่ เพิ่มคำของระบบคุณเองได้ใน ~/.skirnir/risky-words.txt (หนึ่งคำต่อบรรทัด)
//! ไฟล์นั้นเพิ่มคำได้อย่างเดียว เอาคำในตัวออกไม่ได้

const RISKY_EN: &[&str] = &[
    "save", "post", "delete", "remove", "submit", "release", "activate", "approve", "reject", "confirm", "send",
    "pay", "reverse", "buy", "purchase", "checkout", "transfer", "withdraw", "publish", "deploy", "merge", "destroy",
    "drop", "reset", "revoke", "unsubscribe", "deactivate", "terminate",
];
const RISKY_TH: &[&str] = &[
    "บันทึก", "ลบ", "ส่งอนุมัติ", "ส่งข้อมูล", "ผ่านรายการ", "อนุมัติ", "ปฏิเสธ", "ยืนยัน", "ชำระ", "กลับรายการ",
    "สั่งซื้อ", "ส่งคำสั่ง", "โอนเงิน", "ถอนเงิน", "จ่ายเงิน", "เผยแพร่",
];

/// `label` คือข้อความบนปุ่ม รวม aria-label / title
/// Err = มีไฟล์คำของผู้ใช้แต่อ่านไม่ได้ ผู้เรียกต้องกันไว้ก่อน ห้ามถือว่าไม่มีคำ
pub fn is_risky(label: &str) -> std::io::Result<bool> {
    let own = match std::fs::read(crate::home().join("risky-words.txt")) {
        Ok(bytes) => decode(bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    Ok(matches_any(label, &own))
}

/// UTF-8 หรือ UTF-16 LE มี BOM (ค่าเริ่มต้นของ `>` ใน Windows PowerShell 5.1)
fn decode(bytes: Vec<u8>) -> std::io::Result<String> {
    let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "not UTF-8");
    match bytes.strip_prefix(&[0xff, 0xfe]) {
        Some(rest) => {
            let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16(&units).map_err(|_| bad())
        }
        None => String::from_utf8(bytes).map_err(|_| bad()),
    }
}

/// ตัวพิมพ์เล็ก และช่องว่างทุกชนิด (ขึ้นบรรทัด, non-breaking) เหลือช่องเดียว
fn normalise(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn matches_any(label: &str, own: &str) -> bool {
    let lower = normalise(label);
    // คำภาษาอังกฤษคำเดียวเทียบทั้งคำ เพื่อไม่ให้ "Postal Code" ติดเพราะมีคำว่า post
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphabetic()).collect();
    let user = own
        .lines()
        .map(|line| normalise(line.trim_start_matches('\u{feff}')))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|word| {
            if word.chars().all(|c| c.is_ascii_alphabetic()) {
                words.contains(&word.as_str())
            } else {
                // วลีหลายคำ หรือภาษาอื่น เทียบแบบมีอยู่ในข้อความ
                lower.contains(&word)
            }
        });
    user || words.iter().any(|w| RISKY_EN.contains(w)) || RISKY_TH.iter().any(|w| label.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_data_changing_buttons_only() {
        for label in ["Save", "Post Goods", "DELETE", "บันทึกเอกสาร", "Approve (2)", "Checkout", "สั่งซื้อ"] {
            assert!(matches_any(label, ""), "{label}");
        }
        for label in ["Postal Code", "Search", "Display", "Sender", "ค้นหา", "Cancel", "Dropdown"] {
            assert!(!matches_any(label, ""), "{label}");
        }
    }

    #[test]
    fn reads_utf16_and_rejects_other_encodings() {
        assert_eq!(decode(vec![0xff, 0xfe, b'o', 0, b'k', 0]).unwrap(), "ok");
        assert!(decode(vec![0xbb, 0xd4, 0xb4]).is_err());
    }

    #[test]
    fn user_words_are_added() {
        let own = "\u{feff}Book\n# comment\nsign off\nปิดงวด\n";
        for label in ["Book now", "Sign Off", "Sign\n\u{a0} off", "ปิดงวดบัญชี", "Save"] {
            assert!(matches_any(label, own), "{label}");
        }
        for label in ["Bookmark", "comment"] {
            assert!(!matches_any(label, own), "{label}");
        }
    }
}
