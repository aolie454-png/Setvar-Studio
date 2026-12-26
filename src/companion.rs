//! Track the foreground launcher using only a limited process query. The
//! small window is non-activating. Only an explicit click focuses the editor.
use std::{thread, time::Duration};
use windows_sys::Win32::{
    Foundation::*,
    System::Threading::*,
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};
fn placement() -> Option<(i32, i32)> {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_null() || IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut n);
        CloseHandle(p);
        if ok == 0
            || !String::from_utf16_lossy(&buf[..n as usize])
                .to_lowercase()
                .ends_with("\\openomsi-launcher-app.exe")
        {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r) == 0 {
            return None;
        }
        let scale = GetDpiForWindow(h) as f32 / 96.;
        Some((
            r.right - (scale * 164.) as i32,
            r.top + (scale * 84.) as i32,
        ))
    }
}
pub fn follow(w: tauri::WebviewWindow) {
    thread::spawn(move || {
        let mut last = None;
        loop {
            let pos = placement();
            if pos != last {
                if let Some((x, y)) = pos {
                    let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
                    if let Ok(h) = w.hwnd() {
                        unsafe {
                            ShowWindow(h.0, SW_SHOWNOACTIVATE);
                        }
                    }
                } else {
                    let _ = w.hide();
                }
                last = pos;
            }
            thread::sleep(Duration::from_millis(280));
        }
    });
}
