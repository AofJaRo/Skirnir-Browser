# สร้าง skirnir.ico จาก SVG โดยให้ skirnir เป็นคนวาดเอง (ต้องติดตั้ง skr แล้ว)
#   skirnir.svg        รุ่นเต็ม ใช้กับขนาด 48 ขึ้นไป
#   skirnir-small.svg  รุ่นย่อ ใช้กับ 16-32 เพราะรายละเอียดของรุ่นเต็มจะเลือน
# รัน: powershell -File assets\make-icon.ps1
$ErrorActionPreference = 'Stop'
$sizes = 16, 24, 32, 48, 64, 128, 256
function Get-DataUrl($name) {
    'data:image/svg+xml;base64,' + [Convert]::ToBase64String([IO.File]::ReadAllBytes("$PSScriptRoot\$name"))
}

# SVG ยาวเกินกว่าจะส่งทาง command line จึงเขียนใส่หน้าเว็บชั่วคราว
# วาดลง canvas จึงได้มุมโปร่งใส (screenshot จะได้พื้นขาว)
$page = Join-Path ([IO.Path]::GetTempPath()) 'skirnir-icon.html'
@"
<!doctype html><meta charset="utf-8"><script>
window.render = async () => {
  const load = async (src) => { const i = new Image(); i.src = src; await i.decode(); return i; };
  const full = await load('$(Get-DataUrl 'skirnir.svg')'), small = await load('$(Get-DataUrl 'skirnir-small.svg')');
  return [$($sizes -join ',')].map(n => {
    const c = document.createElement('canvas'); c.width = c.height = n;
    c.getContext('2d').drawImage(n <= 32 ? small : full, 0, 0, n, n);
    return c.toDataURL('image/png').split(',')[1];
  }).join(' ');
};
</script>
"@ | Set-Content $page -Encoding utf8

skr --session icon open ([Uri]$page).AbsoluteUri | Out-Null
try {
    $out = skr --session icon eval "render()"
    if ($LASTEXITCODE -ne 0) { throw "render failed: $out" }
} finally {
    skr --session icon close | Out-Null
}
$images = @(($out -join '').Trim().Trim('"') -split ' ' | ForEach-Object { , [Convert]::FromBase64String($_) })
if ($images.Count -ne $sizes.Count) { throw "expected $($sizes.Count) images, got $($images.Count)" }

# ไฟล์ .ico = หัว 6 ไบต์ + สารบัญ 16 ไบต์ต่อขนาด + ข้อมูล PNG
$file = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $file
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256)   # 0 หมายถึง 256
    $w.Write($side); $w.Write($side); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$images[$i].Length); $w.Write([uint32]$offset)
    $offset += $images[$i].Length
}
foreach ($image in $images) { $w.Write([byte[]]$image) }
[IO.File]::WriteAllBytes("$PSScriptRoot\skirnir.ico", $file.ToArray())
[IO.File]::WriteAllBytes("$PSScriptRoot\skirnir-256.png", $images[-1])
"skirnir.ico: $($file.Length) bytes, sizes $($sizes -join ', ')"
