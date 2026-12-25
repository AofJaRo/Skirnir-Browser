# สร้างทางลัด skirnir ใน Start menu (รันหลัง cargo install)
# ลบออก: ลบไฟล์ Skirnir.lnk ในโฟลเดอร์ที่สคริปต์พิมพ์ออกมา
$ErrorActionPreference = 'Stop'
$exe = Join-Path $HOME '.cargo\bin\skirnir.exe'
if (-not (Test-Path $exe)) { throw "not found: $exe  (run: cargo install --path .)" }
$link = Join-Path ([Environment]::GetFolderPath('Programs')) 'Skirnir.lnk'
# Windows ไม่เปลี่ยนตัวพิมพ์ของไฟล์เดิมให้ ต้องลบก่อน
Remove-Item $link -ErrorAction SilentlyContinue
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
$s.TargetPath = $exe
$s.WorkingDirectory = $HOME
$s.IconLocation = "$exe,0"
$s.Description = 'Skirnir browser'
$s.WindowStyle = 7   # ย่อหน้าต่าง console ไว้ จะได้ไม่แวบขึ้นมา
$s.Save()
"created: $link"
