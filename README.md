# skirnir (skr) — background browser CLI

Skírnir คือคนสนิทของเทพเฟรย์ร์ ที่รับคำสั่งไปทำงานแทนแล้วกลับมารายงาน `skr` เป็นชื่อย่อ ใช้แทน `skirnir` ได้ทุกคำสั่ง

สั่ง Edge / Chrome จาก command line แบบเบื้องหลัง (headless) ไม่มีหน้าต่างมาบังจอ เน้นทดสอบ SAP Fiori / UI5
แนวคิดเรื่อง ref และการรอหน้านิ่งได้มาจาก CLI ของ [Ardia](https://github.com/ardia-browser/ardia) โค้ดเขียนใหม่ทั้งหมด

## ติดตั้ง

ต้องมี Rust และ Edge หรือ Chrome

```powershell
cargo install --path .
```

ถ้าอยากให้ค้นเจอใน Start menu เป็นแอป `Skirnir` (ทำครั้งเดียว)

```powershell
powershell -ExecutionPolicy Bypass -File assets\install-shortcut.ps1
```

## ใช้งาน

```powershell
skirnir open https://your-fiori-host/sap/bc/ui2/flp
skirnir snapshot
skirnir click e5
skirnir save            # บันทึกไฟล์ที่แท็บเปิดอยู่ เช่น PDF
skirnir close
```

`snapshot` ให้รายการ element พร้อม `ref` สำหรับสั่งต่อ ref ใช้ได้จนกว่าจะ snapshot ใหม่หรือเปลี่ยนหน้า

### ดับเบิลคลิก

ดับเบิลคลิก `skirnir.exe` หรือ `skr.exe` จะเปิดหน้าต่าง browser เปล่าใน session `window` แยกจากงานทดสอบ
หน้าต่างที่มองเห็นทุกบานใช้ไอคอน skirnir บน taskbar
หน้าต่างจากการดับเบิลคลิกแสดง popup ของเว็บให้คุณตอบเอง คลิกซ้ำจะดึงหน้าต่างเดิมขึ้นมา
สั่งต่อด้วย `--session window` ได้ พิมพ์ `skr` เฉย ๆ ใน terminal ยังแสดงวิธีใช้เหมือนเดิม

### ระบุ element

| รูปแบบ | ใช้เมื่อ |
|---|---|
| `e5` | ref จาก snapshot |
| `ui5=Button[text=Save]` | control ของ UI5 ตามชนิดและ property |
| `ui5=Input[label=Supplier]` | ช่องกรอกตาม label |
| `ui5=Button[id=btnGo]` | id ท้ายของ view (ไม่ต้องใส่ prefix) |
| `text=Search` / `label=Plant` / `css=#id` | เว็บทั่วไป |

ถ้าตรงหลายตัว คำสั่งจะ error ไม่เลือกให้เอง

### Login ครั้งเดียว แล้วทำงานเบื้องหลัง

`skirnir` ไม่กรอกรหัสผ่านให้ คุณ login เองในหน้าต่างที่มองเห็น

```powershell
skirnir open https://your-fiori-host/sap/bc/ui2/flp --headed
```

login ให้เสร็จ แล้วซ่อนหน้าต่าง (cookie ตามไปด้วย)

```powershell
skirnir hide
```

เก็บไว้ใช้รอบหน้า แล้วเปิดด้วย `skirnir open <url> --auth qas`

```powershell
skirnir auth save qas
```

ไฟล์ใน `~/.skirnir/auth/` เป็น cookie ของ session ใครได้ไฟล์ไปก็เข้าระบบแทนคุณได้ ลบด้วย `skirnir auth delete qas`

ระบบภายในที่ certificate ไม่ผ่าน ให้เติม `--insecure` ตอน `open`

### อัปโหลดไฟล์และหลายแท็บ

```powershell
skirnir upload label=Attachment invoice.pdf --yes   # ไม่เปิดหน้าต่างเลือกไฟล์
skirnir tab                                          # รายการแท็บ
skirnir tab 2                                        # สลับไปแท็บที่ 2
```

`upload` ต้องใส่ `--yes` เพราะไฟล์ออกจากเครื่องของคุณ ตัวระบุชี้ที่ช่องเลือกไฟล์ ป้ายชื่อของมัน หรือกล่องที่ครอบอยู่ก็ได้

element ใน shadow DOM แบบ open ใช้ `text=` `label=` `css=` และ ref ได้ตามปกติ ส่วนแบบ closed ยังไม่รองรับ และตัวกันปุ่มอ่านข้อความข้างในไม่ได้ ระวังเมื่อกดกล่องที่ครอบมันอยู่

### ปุ่มที่เปลี่ยนข้อมูล
การกดปุ่มที่ข้อความมีคำอย่าง Save, Post, Delete, Approve, บันทึก, อนุมัติ จะถูกบล็อก (exit 4) จนกว่าจะใส่ `--yes`
รายการคำอยู่ที่ [src/policy.rs](src/policy.rs)
เพิ่มคำของระบบคุณเองได้ใน `~/.skirnir/risky-words.txt` หนึ่งคำต่อบรรทัด (เพิ่มได้อย่างเดียว) บันทึกเป็น UTF-8 ถ้าอ่านไฟล์ไม่ได้ ทุกการกดจะถูกกันจนกว่าจะแก้

นี่เป็นตัวกันพลาด ไม่ใช่ระบบสิทธิ์: `eval`, ปุ่มที่มีแต่ไอคอนไม่มี tooltip, หรือคำที่ไม่อยู่ในรายการ จะผ่านได้

### สคริปต์เทสต์

หนึ่งบรรทัดคือหนึ่งคำสั่ง ใช้ `${NAME}` ดึงค่าจาก environment variable ได้

```
fill ui5=Input[label=Supplier] ${SUPPLIER}
click ui5=Button[text=Go]
expect text "Orders for"
expect no-errors
```

```powershell
skirnir run test.skr --report report
```

ได้ `report.md`, `junit.xml` และภาพหน้าจอตอนพลาด ใส่ `--keep-going` ถ้าให้ทำต่อหลังพลาด
ตัวอย่างอยู่ที่ [examples/](examples/)

คำสั่งทั้งหมด: `skirnir help`

## ข้อจำกัด

- session ที่สั่งด้วยคำสั่งปิด site isolation เพื่อคุม iframe ต่างโดเมน อย่าใช้เปิดเว็บที่ไม่ไว้ใจ
- `show` / `hide` พาไปแค่ cookie และ URL ค่าใน localStorage / sessionStorage และข้อมูลที่กรอกค้างไว้จะหาย
- ยังไม่มี helper เฉพาะ value help / ตาราง `sap.ui.table`
- หน้าต่างจากการดับเบิลคลิกใช้การป้องกันปกติของ Edge จึงคุม iframe ต่างโดเมนในหน้าต่างนั้นไม่ได้ และเมื่อปิดหน้าต่างการ login จะหาย
- daemon ปิดตัวเองเมื่อไม่มีคำสั่ง 30 นาที ยกเว้นยังมีหน้าต่างที่มองเห็นเปิดอยู่
- popup ที่เปิดใหม่จะถูกเก็บ console / network หลังคำสั่งถัดไปเริ่มติดตาม error ช่วงแรกของ popup อาจไม่ถูกนับ
- `expect no-errors` นับทุก HTTP 400 ขึ้นไป รวมถึง 401 ตอน SSO และ favicon ที่ไม่มี ใช้ `clear-logs` หลัง login ก่อนเริ่มตรวจ

## พัฒนาต่อ

```powershell
cargo test
```

test ต้องมี Edge หรือ Chrome และรันแบบ headless
