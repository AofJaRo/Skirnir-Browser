//! หน้าตาของหน้าต่างที่มองเห็น: หน้าเริ่มต้น และไอคอนของหน้าต่าง Edge

use std::time::Duration;

use anyhow::Result;
use base64::Engine as _;

/// เขียนหน้าเริ่มต้นลงโฟลเดอร์ข้อมูล แล้วคืน URL แบบ file:
pub fn start_page() -> Result<String> {
    let logo = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/skirnir-256.png"));
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>Skirnir</title>
<link rel="icon" href="data:image/png;base64,{logo}">
<style>
body {{ margin:0; min-height:100vh; display:grid; place-content:center; justify-items:center; background:#FBF3E0; color:#5A3D0A; font:15px/1.6 'Segoe UI',sans-serif; text-align:center }}
main {{ max-width:640px; padding:24px }}
h1 {{ margin:8px 0 0; font-weight:600; color:#6E4706 }}
blockquote {{ margin:12px 0 16px; font-style:italic; color:#8A6420 }}
code {{ display:inline-block; padding:4px 14px; border-radius:6px; background:#F1E4C4; font-family:Consolas,monospace }}
.hint {{ margin-top:20px; font-size:13px; color:#8A6420 }}
</style>
<main>
<img src="data:image/png;base64,{logo}" width="128" alt="">
<h1>The Legend of Skirnir</h1>
<blockquote>Command from the high seat. Let the shining envoy cross the web for you.</blockquote>
<p>Freyr sat on Hliðskjálf, the high seat that looks over all the worlds. He could see far, but he did not make the journey himself. He sent Skírnir, the bright one, who rode through darkness and flickering fire and came back with an answer. When the gods needed Gleipnir, a binding as thin as silk that would not break, it was Skírnir who went down to the dwarves.</p>
<p>Your high seat is the terminal. The web below is full of tabs, popups and login walls. You do not have to wade through it yourself. Send your envoy: it works quietly in the background, leaves no window in your way, and brings the result back to you.</p>
<code>skr run your-test.skr</code>
<p class="hint">Or type a web address in the bar above.</p>
</main>"#
    );
    std::fs::create_dir_all(crate::home())?;
    let file = crate::home().join("start.html");
    std::fs::write(&file, html)?;
    let path = file.to_string_lossy().replace('\\', "/").replace('%', "%25").replace(' ', "%20").replace('#', "%23");
    Ok(format!("file:///{}", path.trim_start_matches('/')))
}

/// ตั้งไอคอนให้ทุกหน้าต่างของ browser ตัวนี้ซ้ำเป็นระยะ หน้าต่างที่เปิดทีหลังจะได้ด้วย  หยุดเมื่อ drop
pub struct IconKeeper(Option<tokio::task::JoinHandle<()>>);

impl Drop for IconKeeper {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

pub fn keep_icon(browser_pid: u32) -> IconKeeper {
    #[cfg(windows)]
    {
        let Some((small, big)) = win32::load_icons() else { return IconKeeper(None) };
        IconKeeper(Some(tokio::spawn(async move {
            // ถือ handle ไว้: Windows จะไม่เอา PID นี้ไปให้โปรแกรมอื่น และรู้ว่า browser ปิดเมื่อไร
            let Some(process) = win32::Process::open(browser_pid) else { return };
            let mut branded = std::collections::HashSet::new();
            while process.running() {
                for window in win32::apply(browser_pid, small, big) {
                    if !branded.contains(&window) && win32::brand(window).is_ok() {
                        branded.insert(window);
                    }
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        })))
    }
    #[cfg(not(windows))]
    {
        let _ = (browser_pid, Duration::ZERO);
        IconKeeper(None)
    }
}

/// ย่อหรือถูกบังอยู่ให้ขึ้นมาข้างหน้า
pub fn raise(browser_pid: u32) {
    #[cfg(windows)]
    win32::raise(browser_pid);
    #[cfg(not(windows))]
    let _ = browser_pid;
}

#[cfg(windows)]
mod win32 {
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, IMAGE_ICON, IsWindowVisible, LR_LOADFROMFILE,
        LoadImageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETICON, IsIconic, SW_RESTORE, SetForegroundWindow,
        ShowWindow,
    };
    use windows_sys::core::BOOL;

    pub struct Process(isize);

    impl Process {
        pub fn open(pid: u32) -> Option<Self> {
            let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            (!handle.is_null()).then_some(Process(handle as isize))
        }

        pub fn running(&self) -> bool {
            unsafe { WaitForSingleObject(self.0 as _, 0) == WAIT_TIMEOUT }
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0 as _) };
        }
    }

    pub fn raise(pid: u32) {
        let mut target = Target { pid, small: 0, big: 0, windows: Vec::new() };
        unsafe {
            EnumWindows(Some(visit), &mut target as *mut Target as LPARAM);
            if let Some(&window) = target.windows.first() {
                if IsIconic(window as _) != 0 {
                    ShowWindow(window as _, SW_RESTORE);
                }
                SetForegroundWindow(window as _);
            }
        }
    }

    struct Target {
        pid: u32,
        small: isize,
        big: isize,
        windows: Vec<isize>,
    }

    const ICON: &[u8] = include_bytes!("../assets/skirnir.ico");

    /// Windows จำรูปไอคอนตาม path ชื่อไฟล์จึงต้องเปลี่ยนเมื่อรูปเปลี่ยน ไม่อย่างนั้น taskbar ยังแสดงรูปเก่า
    fn icon_file() -> std::path::PathBuf {
        let mut hasher = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(ICON, &mut hasher);
        crate::home().join(format!("skirnir-{:016x}.ico", std::hash::Hasher::finish(&hasher)))
    }

    /// Edge ผูกปุ่ม taskbar ไว้กับรหัสแอปของตัวเอง ต้องให้หน้าต่างเป็นแอป "skirnir" จึงจะใช้ไอคอนเรา
    pub fn brand(window: isize) -> windows::core::Result<()> {
        use windows::Win32::Foundation::{HWND, PROPERTYKEY};
        use windows::Win32::Storage::EnhancedStorage::{
            PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource,
            PKEY_AppUserModel_RelaunchIconResource,
        };
        use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
        use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};

        let icon = format!("{},0", icon_file().display());
        let command = format!("\"{}\"", std::env::current_exe()?.display());
        // รหัสแอปต้องตั้งเป็นอย่างสุดท้าย ค่า relaunch จึงจะมีผล
        let values: [(&PROPERTYKEY, &str); 4] = [
            (&PKEY_AppUserModel_RelaunchCommand, &command),
            (&PKEY_AppUserModel_RelaunchDisplayNameResource, "Skirnir"),
            (&PKEY_AppUserModel_RelaunchIconResource, &icon),
            (&PKEY_AppUserModel_ID, "Skirnir.Browser"),
        ];
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreForWindow(HWND(window as *mut _))?;
            for (key, value) in values {
                store.SetValue(key, &PROPVARIANT::from(value))?;
            }
            store.Commit()
        }
    }

    /// handle ของไอคอนเป็นของ daemon และใช้ได้ตราบที่ daemon ยังอยู่ จึงโหลดครั้งเดียว
    pub fn load_icons() -> Option<(isize, isize)> {
        static ICONS: std::sync::OnceLock<Option<(isize, isize)>> = std::sync::OnceLock::new();
        *ICONS.get_or_init(|| {
            let file = icon_file();
            std::fs::write(&file, ICON).ok()?;
            let wide: Vec<u16> = file.to_string_lossy().encode_utf16().chain([0]).collect();
            // ขนาดไม่เกิน 32 ใช้รุ่นย่อใน .ico ซึ่งอ่านออกบน taskbar
            let load = |size| unsafe {
                LoadImageW(std::ptr::null_mut(), wide.as_ptr(), IMAGE_ICON, size, size, LR_LOADFROMFILE) as isize
            };
            let (small, big) = (load(24), load(32));
            (small != 0 && big != 0).then_some((small, big))
        })
    }

    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let target = &mut *(data as *mut Target);
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if pid == target.pid && IsWindowVisible(window) != 0 {
                target.windows.push(window as isize);
                for (kind, icon) in [(ICON_SMALL, target.small), (ICON_BIG, target.big)] {
                    if icon == 0 {
                        continue;
                    }
                    // จำกัดเวลา เผื่อหน้าต่างค้าง
                    SendMessageTimeoutW(window, WM_SETICON, kind as usize, icon, SMTO_ABORTIFHUNG, 200, std::ptr::null_mut());
                }
            }
        }
        1
    }

    /// ตั้งไอคอน แล้วคืนรายการหน้าต่างที่พบ
    pub fn apply(pid: u32, small: isize, big: isize) -> Vec<isize> {
        let mut target = Target { pid, small, big, windows: Vec::new() };
        unsafe { EnumWindows(Some(visit), &mut target as *mut Target as LPARAM) };
        target.windows
    }
}
