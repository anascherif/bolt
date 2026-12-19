use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SetForegroundWindow};
use windows::core::PWSTR;

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Window { hwnd: isize, exe: String },
    File(PathBuf),
}

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("nothing was copied - click inside the text box first")]
    NothingCopied,
    #[error("the original window is gone - the text is on your clipboard")]
    TargetGone,
    #[error("{0}")]
    Os(String),
}

pub fn is_claude_code_prompt_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("claude-prompt-"))
}

// Claude Code's "show last response in external editor" puts its last answer above this line.
const REPLY_MARKER: &str = "# %%% Write your reply below this line %%%";

fn split_reply(contents: &str) -> (&str, &str) {
    match contents.find(REPLY_MARKER) {
        Some(i) => {
            let after = i + REPLY_MARKER.len();
            let after = after + contents[after..].find('\n').map_or(contents.len() - after, |n| n + 1);
            contents.split_at(after)
        }
        None => ("", contents),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Focus {
    Editable,
    NotEditable,
    Unknown,
}

const UIA_EDIT: i32 = 50004;

pub fn classify_focus(control_type: Option<i32>, value_read_only: Option<bool>) -> Focus {
    match (control_type, value_read_only) {
        (_, Some(true)) => Focus::NotEditable,
        (_, Some(false)) => Focus::Editable,
        (Some(UIA_EDIT), None) => Focus::Editable,
        (Some(_), None) => Focus::NotEditable,
        (None, None) => Focus::Unknown,
    }
}

// Ctrl+A outside a text box selects the whole page, so the hotkey must know what has focus before copying.
pub fn focused_element() -> Focus {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationValuePattern, UIA_ValuePatternId};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else {
            return Focus::Unknown;
        };
        let Ok(element) = uia.GetFocusedElement() else { return Focus::Unknown };
        let control_type = element.CurrentControlType().ok().map(|c| c.0);
        let read_only = element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()
            .and_then(|v| v.CurrentIsReadOnly().ok())
            .map(|b| b.as_bool());
        classify_focus(control_type, read_only)
    }
}

const MODIFIERS: [VIRTUAL_KEY; 5] = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
const VK_A: u16 = 0x41;
const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;

pub fn wait_for_modifiers_released(is_down: impl Fn(u16) -> bool, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        if MODIFIERS.iter().all(|vk| !is_down(vk.0)) {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        sleep(Duration::from_millis(10));
    }
}

fn key_is_down(vk: u16) -> bool {
    // High bit set means the key is down right now.
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

pub fn window_alive(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() }
}

fn exe_name(h: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        if !ok {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

pub fn foreground_target() -> Result<Target, CaptureError> {
    let h = unsafe { GetForegroundWindow() };
    if h.0.is_null() {
        return Err(CaptureError::Os("no foreground window".into()));
    }
    Ok(Target::Window { hwnd: h.0 as isize, exe: exe_name(h) })
}

fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_ctrl(vk: u16) -> Result<(), CaptureError> {
    let inputs = [key(VK_CONTROL.0, false), key(vk, false), key(vk, true), key(VK_CONTROL.0, true)];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(CaptureError::Os("SendInput was blocked".into()));
    }
    Ok(())
}

enum Saved {
    Text(String),
    Image(arboard::ImageData<'static>),
    Empty,
}

pub struct ClipboardGuard(Saved);

impl ClipboardGuard {
    pub fn save() -> Self {
        let Ok(mut cb) = arboard::Clipboard::new() else { return Self(Saved::Empty) };
        if let Ok(t) = cb.get_text() {
            return Self(Saved::Text(t));
        }
        if let Ok(img) = cb.get_image() {
            return Self(Saved::Image(img.to_owned_img()));
        }
        Self(Saved::Empty)
    }

    pub fn restore(self) {
        let Ok(mut cb) = arboard::Clipboard::new() else { return };
        let _ = match self.0 {
            Saved::Text(t) => cb.set_text(t),
            Saved::Image(i) => cb.set_image(i),
            Saved::Empty => cb.clear(),
        };
    }
}

fn set_clipboard_text(text: &str) -> Result<(), CaptureError> {
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_text(text.to_string()))
        .map_err(|e| CaptureError::Os(e.to_string()))
}

pub fn capture(target: &Target) -> Result<String, CaptureError> {
    match target {
        Target::File(path) => {
            let contents = std::fs::read_to_string(path).map_err(|e| CaptureError::Os(e.to_string()))?;
            Ok(split_reply(&contents).1.to_string())
        }
        Target::Window { .. } => {
            wait_for_modifiers_released(key_is_down, Duration::from_secs(1));
            let guard = ClipboardGuard::save();
            let before = unsafe { GetClipboardSequenceNumber() };
            send_ctrl(VK_A)?;
            send_ctrl(VK_C)?;
            let start = Instant::now();
            while unsafe { GetClipboardSequenceNumber() } == before {
                if start.elapsed() > Duration::from_millis(300) {
                    guard.restore();
                    return Err(CaptureError::NothingCopied);
                }
                sleep(Duration::from_millis(10));
            }
            sleep(Duration::from_millis(20));
            let text = arboard::Clipboard::new().and_then(|mut cb| cb.get_text());
            guard.restore();
            text.map_err(|_| CaptureError::NothingCopied)
        }
    }
}

pub fn paste_back(target: &Target, text: &str) -> Result<(), CaptureError> {
    match target {
        Target::File(path) => {
            let contents = std::fs::read_to_string(path).unwrap_or_default();
            let head = split_reply(&contents).0;
            std::fs::write(path, format!("{head}{text}")).map_err(|e| CaptureError::Os(e.to_string()))
        }
        Target::Window { hwnd: h, .. } => {
            if !window_alive(*h) {
                set_clipboard_text(text)?;
                return Err(CaptureError::TargetGone);
            }
            unsafe {
                let _ = SetForegroundWindow(hwnd(*h));
            }
            sleep(Duration::from_millis(80));
            wait_for_modifiers_released(key_is_down, Duration::from_secs(1));
            let guard = ClipboardGuard::save();
            set_clipboard_text(text)?;
            send_ctrl(VK_A)?;
            send_ctrl(VK_V)?;
            sleep(Duration::from_millis(150));
            guard.restore();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn modifiers_released_immediately() {
        assert!(wait_for_modifiers_released(|_| false, Duration::from_millis(50)));
    }

    #[test]
    fn modifiers_held_times_out() {
        assert!(!wait_for_modifiers_released(|_| true, Duration::from_millis(50)));
    }

    #[test]
    fn modifiers_released_after_a_while() {
        let start = Instant::now();
        assert!(wait_for_modifiers_released(
            |_| start.elapsed() < Duration::from_millis(30),
            Duration::from_millis(500)
        ));
    }

    #[test]
    fn bogus_handle_is_not_alive() {
        assert!(!window_alive(0x7fff_fff0));
    }

    #[test]
    fn file_target_round_trip() {
        let dir = std::env::temp_dir().join(format!("pe-capture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prompt.txt");
        std::fs::write(&path, "a\r\nb").unwrap();
        let t = Target::File(path.clone());
        assert_eq!(capture(&t).unwrap(), "a\r\nb");
        paste_back(&t, "c").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "c");
    }

    #[test]
    fn is_claude_code_prompt_file_matches_claude_temp_file() {
        assert!(is_claude_code_prompt_file(Path::new(r"C:\Users\me\AppData\Local\Temp\claude-prompt-3f9a1c.md")));
    }

    #[test]
    fn is_claude_code_prompt_file_rejects_git_commit_message() {
        assert!(!is_claude_code_prompt_file(Path::new(r"C:\repo\.git\COMMIT_EDITMSG")));
    }

    #[test]
    fn file_with_last_response_only_draft_is_captured_and_replaced() {
        let dir = std::env::temp_dir().join(format!("pe-capture-reply-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("claude-prompt-1.md");
        let head = "# %%% Claude's last response (for reference; removed on save) %%%\nDone.\n# %%% Write your reply below this line %%%\n";
        std::fs::write(&path, format!("{head}fix the bug")).unwrap();
        let t = Target::File(path.clone());
        assert_eq!(capture(&t).unwrap(), "fix the bug");
        paste_back(&t, "<task>Fix the bug.</task>").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{head}<task>Fix the bug.</task>"));
    }

    #[test]
    fn edit_control_is_editable() {
        assert_eq!(classify_focus(Some(50004), None), Focus::Editable);
    }

    #[test]
    fn read_only_edit_is_not_editable() {
        assert_eq!(classify_focus(Some(50004), Some(true)), Focus::NotEditable);
    }

    #[test]
    fn element_with_writable_value_is_editable() {
        assert_eq!(classify_focus(Some(50030), Some(false)), Focus::Editable);
    }

    #[test]
    fn web_page_document_is_not_editable() {
        assert_eq!(classify_focus(Some(50030), None), Focus::NotEditable);
    }

    #[test]
    fn unreadable_focus_is_unknown() {
        assert_eq!(classify_focus(None, None), Focus::Unknown);
    }

    #[test]
    #[ignore]
    fn live_focus_probe() {
        println!("focused element: {:?}", focused_element());
    }

    #[test]
    #[ignore]
    fn clipboard_guard_restores_text() {
        let mut cb = arboard::Clipboard::new().unwrap();
        cb.set_text("before").unwrap();
        let guard = ClipboardGuard::save();
        cb.set_text("during").unwrap();
        guard.restore();
        assert_eq!(arboard::Clipboard::new().unwrap().get_text().unwrap(), "before");
    }
}
