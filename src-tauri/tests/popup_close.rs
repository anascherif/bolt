use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn visible_popup_of(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(h: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        let mut buf = [0u16; 64];
        let len = unsafe { GetWindowTextW(h, &mut buf) };
        let title = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
        if owner == search.pid && title == "Prompt Enhancer" && unsafe { IsWindowVisible(h) }.as_bool() {
            search.found = Some(h);
            return false.into();
        }
        true.into()
    }
    let mut search = Search { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    search.found
}

// Shows the popup on the desktop for about two seconds, so it is not part of the normal run.
#[test]
#[ignore]
fn alt_f4_on_popup_hides_it_instead_of_destroying_it() {
    let dir = std::env::temp_dir().join(format!("pe-close-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "hotkey = \"NotAKey+Nothing\"\n").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_prompt-enhancer"))
        .env("PE_CONFIG_DIR", &dir)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    let start = Instant::now();
    let popup = loop {
        if let Some(h) = visible_popup_of(child.id()) {
            break h;
        }
        assert!(child.try_wait().unwrap().is_none(), "app exited before showing the error popup");
        assert!(start.elapsed() < Duration::from_secs(20), "error popup never appeared");
        std::thread::sleep(Duration::from_millis(100));
    };

    unsafe { PostMessageW(Some(popup), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let alive = unsafe { IsWindow(Some(popup)) }.as_bool();
    let still_running = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();

    assert!(still_running, "tray app exited");
    assert!(alive, "popup window was destroyed, so the hotkey could never show it again");
}
