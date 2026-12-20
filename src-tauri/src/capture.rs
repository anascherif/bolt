use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};
use crate::popup_layout::Rect;
use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
};
use windows::core::PWSTR;

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Window { hwnd: isize, exe: String, title: String },
    File(PathBuf),
}

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("nothing was copied - click inside the text box first")]
    NothingCopied,
    #[error("the original window is gone - the text is on your clipboard")]
    TargetGone,
    #[error("the window or tab changed before Keep - the text is on your clipboard, paste it yourself")]
    TargetChanged,
    #[error("This is a terminal: the hotkey would send Ctrl+C to the program running there. In Claude Code, press Ctrl+G instead (see docs/claude-code-setup.md).")]
    Terminal,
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

// In a terminal with nothing selected, the Ctrl+C the hotkey sends is ^C to the running program.
const TERMINAL_HOSTS: [&str; 10] = [
    "windowsterminal.exe",
    "openconsole.exe",
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "mintty.exe",
    "wt.exe",
];

pub fn is_terminal_host(exe: &str) -> bool {
    TERMINAL_HOSTS.iter().any(|t| t.eq_ignore_ascii_case(exe))
}

// A browser keeps one window for all its tabs; the title is what changes when the tab does.
pub fn target_unchanged(title_then: &str, alive: bool, title_now: &str) -> bool {
    alive && title_then == title_now
}

// These formats hold GDI or private handles, not global memory, so their bytes cannot be copied.
// Windows synthesises CF_BITMAP and the metafile formats from CF_DIB and CF_ENHMETAFILE's siblings.
pub fn should_save_format(format: u32) -> bool {
    !matches!(format, 2 | 3 | 9 | 14 | 0x80 | 0x82 | 0x83 | 0x8E | 0x200..=0x3FF)
}

// Outside a text box Ctrl+V may land nowhere, so the result must not be taken off the clipboard.
pub fn leave_result_on_clipboard(focus: Focus) -> bool {
    focus != Focus::Editable
}

pub struct OnDrop<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> OnDrop<F> {
    pub fn new(f: F) -> Self {
        Self(Some(f))
    }

    pub fn disarm(mut self) {
        self.0 = None;
    }
}

impl<F: FnOnce()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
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
pub fn focused_element() -> (Focus, Option<Rect>) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationValuePattern, UIA_ValuePatternId};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else {
            return (Focus::Unknown, None);
        };
        let Ok(element) = uia.GetFocusedElement() else { return (Focus::Unknown, None) };
        let control_type = element.CurrentControlType().ok().map(|c| c.0);
        let read_only = element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()
            .and_then(|v| v.CurrentIsReadOnly().ok())
            .map(|b| b.as_bool());
        let rect = element.CurrentBoundingRectangle().ok().and_then(rect_from_uia);
        (classify_focus(control_type, read_only), rect)
    }
}

fn rect_from_uia(r: RECT) -> Option<Rect> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    (w > 0 && h > 0).then_some(Rect { x: r.left, y: r.top, w, h })
}

pub fn client_rect(h: isize) -> Option<Rect> {
    if !window_alive(h) {
        return None;
    }
    let mut r = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        GetClientRect(hwnd(h), &mut r).ok()?;
        ClientToScreen(hwnd(h), &mut origin).ok().ok()?;
    }
    rect_from_uia(RECT { left: origin.x, top: origin.y, right: origin.x + r.right, bottom: origin.y + r.bottom })
}

pub fn foreground_hwnd() -> Option<isize> {
    let h = unsafe { GetForegroundWindow() };
    (!h.0.is_null()).then_some(h.0 as isize)
}

const MODIFIERS: [VIRTUAL_KEY; 5] = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
const VK_A: u16 = 0x41;
const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;
const VK_END: u16 = 0x23;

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

fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

pub fn foreground_target() -> Result<Target, CaptureError> {
    let h = unsafe { GetForegroundWindow() };
    if h.0.is_null() {
        return Err(CaptureError::Os("no foreground window".into()));
    }
    Ok(Target::Window { hwnd: h.0 as isize, exe: exe_name(h), title: window_title(h) })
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
    send_ctrl_inputs([key(VK_CONTROL.0, false), key(vk, false), key(vk, true), key(VK_CONTROL.0, true)])
}

// Sent the way a real End key arrives (E0 4F), so apps that read the scan code still see End, not numpad 1.
fn end_key(up: bool) -> INPUT {
    let mut input = key(VK_END, up);
    unsafe {
        input.Anonymous.ki.wScan = 0x4F;
        input.Anonymous.ki.dwFlags |= KEYEVENTF_EXTENDEDKEY;
    }
    input
}

fn send_ctrl_inputs(inputs: [INPUT; 4]) -> Result<(), CaptureError> {
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(CaptureError::Os("SendInput was blocked".into()));
    }
    Ok(())
}

pub struct Snapshot(Vec<(u32, Vec<u8>)>);

fn open_clipboard() -> bool {
    // Clipboard managers hold the clipboard open for a few milliseconds after every change.
    for _ in 0..20 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
        sleep(Duration::from_millis(10));
    }
    false
}

/// Every format whose data lives in global memory: text, rich text, HTML, images (DIB) and copied files.
/// None means the clipboard could not be opened, so nothing should be restored over it later.
pub fn snapshot() -> Option<Snapshot> {
    if !open_clipboard() {
        return None;
    }
    let mut items = Vec::new();
    let mut format = 0u32;
    unsafe {
        loop {
            format = EnumClipboardFormats(format);
            if format == 0 {
                break;
            }
            if !should_save_format(format) {
                continue;
            }
            let Ok(handle) = GetClipboardData(format) else { continue };
            let mem = HGLOBAL(handle.0);
            let size = GlobalSize(mem);
            let ptr = GlobalLock(mem);
            if size == 0 || ptr.is_null() {
                continue;
            }
            items.push((format, std::slice::from_raw_parts(ptr as *const u8, size).to_vec()));
            let _ = GlobalUnlock(mem);
        }
        let _ = CloseClipboard();
    }
    Some(Snapshot(items))
}

pub fn restore(snapshot: Snapshot) {
    if !open_clipboard() {
        return;
    }
    unsafe {
        let _ = EmptyClipboard();
        for (format, bytes) in snapshot.0 {
            let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { continue };
            let ptr = GlobalLock(mem);
            if ptr.is_null() {
                let _ = GlobalFree(Some(mem));
                continue;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
            let _ = GlobalUnlock(mem);
            // On success the clipboard owns the memory; on failure it is still ours to free.
            if SetClipboardData(format, Some(HANDLE(mem.0))).is_err() {
                let _ = GlobalFree(Some(mem));
            }
        }
        let _ = CloseClipboard();
    }
}

fn restore_on_drop() -> OnDrop<impl FnOnce()> {
    let saved = snapshot();
    OnDrop::new(move || {
        if let Some(s) = saved {
            restore(s);
        }
    })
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
        Target::Window { exe, .. } => {
            if is_terminal_host(exe) {
                return Err(CaptureError::Terminal);
            }
            wait_for_modifiers_released(key_is_down, Duration::from_secs(1));
            let _restore = restore_on_drop();
            let before = unsafe { GetClipboardSequenceNumber() };
            send_ctrl(VK_A)?;
            send_ctrl(VK_C)?;
            let start = Instant::now();
            while unsafe { GetClipboardSequenceNumber() } == before {
                if start.elapsed() > Duration::from_millis(300) {
                    return Err(CaptureError::NothingCopied);
                }
                sleep(Duration::from_millis(10));
            }
            sleep(Duration::from_millis(20));
            arboard::Clipboard::new().and_then(|mut cb| cb.get_text()).map_err(|_| CaptureError::NothingCopied)
        }
    }
}

pub fn paste_back(target: &Target, text: &str, leave_on_clipboard: bool) -> Result<(), CaptureError> {
    match target {
        Target::File(path) => {
            let contents = std::fs::read_to_string(path).unwrap_or_default();
            let head = split_reply(&contents).0;
            std::fs::write(path, format!("{head}{text}")).map_err(|e| CaptureError::Os(e.to_string()))
        }
        Target::Window { hwnd: h, title, .. } => {
            if !window_alive(*h) {
                set_clipboard_text(text)?;
                return Err(CaptureError::TargetGone);
            }
            if !target_unchanged(title, true, &window_title(hwnd(*h))) {
                set_clipboard_text(text)?;
                return Err(CaptureError::TargetChanged);
            }
            unsafe {
                let _ = SetForegroundWindow(hwnd(*h));
            }
            sleep(Duration::from_millis(80));
            if unsafe { GetForegroundWindow() }.0 as isize != *h {
                set_clipboard_text(text)?;
                return Err(CaptureError::TargetChanged);
            }
            wait_for_modifiers_released(key_is_down, Duration::from_secs(1));
            let restore = restore_on_drop();
            set_clipboard_text(text)?;
            send_ctrl(VK_A)?;
            send_ctrl(VK_V)?;
            // Busy Electron and browser renderers read the clipboard late; restoring sooner pastes the old content.
            sleep(Duration::from_millis(500));
            if leave_on_clipboard {
                restore.disarm();
            }
            Ok(())
        }
    }
}

// Capture selected everything with Ctrl+A. Outside a text box there is no caret to move, and Ctrl+End would scroll the page.
pub fn should_clear_selection(target: &Target, focus: Focus) -> bool {
    matches!(target, Target::Window { .. }) && focus == Focus::Editable
}

pub fn clear_selection(target: &Target) -> Result<(), CaptureError> {
    let Target::Window { hwnd: h, title, .. } = target else { return Ok(()) };
    if !target_unchanged(title, window_alive(*h), &window_title(hwnd(*h))) {
        return Err(CaptureError::TargetChanged);
    }
    unsafe {
        let _ = SetForegroundWindow(hwnd(*h));
    }
    sleep(Duration::from_millis(80));
    if unsafe { GetForegroundWindow() }.0 as isize != *h {
        return Err(CaptureError::TargetChanged);
    }
    wait_for_modifiers_released(key_is_down, Duration::from_secs(1));
    send_ctrl_inputs([key(VK_CONTROL.0, false), end_key(false), end_key(true), key(VK_CONTROL.0, true)])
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
    fn bogus_handle_has_no_client_rect() {
        assert_eq!(client_rect(0x7fff_fff0), None);
    }

    #[test]
    fn uia_rect_converts() {
        let r = windows::Win32::Foundation::RECT { left: 10, top: 20, right: 110, bottom: 70 };
        assert_eq!(rect_from_uia(r), Some(Rect { x: 10, y: 20, w: 100, h: 50 }));
    }

    #[test]
    fn inverted_uia_rect_is_none() {
        let r = windows::Win32::Foundation::RECT { left: 110, top: 20, right: 10, bottom: 70 };
        assert_eq!(rect_from_uia(r), None);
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
        paste_back(&t, "c", false).unwrap();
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
        paste_back(&t, "<task>Fix the bug.</task>", false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{head}<task>Fix the bug.</task>"));
    }

    #[test]
    fn same_window_same_title_is_unchanged() {
        assert!(target_unchanged("New chat - Claude", true, "New chat - Claude"));
    }

    #[test]
    fn switched_tab_is_a_changed_target() {
        assert!(!target_unchanged("New chat - Claude", true, "Inbox - Gmail"));
    }

    #[test]
    fn closed_window_is_a_changed_target() {
        assert!(!target_unchanged("New chat - Claude", false, ""));
    }

    #[test]
    fn text_image_files_and_rich_text_are_saved() {
        for f in [1, 7, 8, 13, 15, 16, 17, 0xC0FF] {
            assert!(should_save_format(f), "{f}");
        }
    }

    #[test]
    fn handle_formats_that_are_not_memory_are_skipped() {
        for f in [2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8E, 0x200, 0x2FF, 0x300, 0x3FF] {
            assert!(!should_save_format(f), "{f}");
        }
    }

    #[test]
    fn result_stays_on_clipboard_unless_focus_was_a_text_box() {
        assert!(!leave_result_on_clipboard(Focus::Editable));
        assert!(leave_result_on_clipboard(Focus::NotEditable));
        assert!(leave_result_on_clipboard(Focus::Unknown));
    }

    #[test]
    fn discard_clears_the_selection_only_after_copying_from_a_text_box() {
        let window = Target::Window { hwnd: 1, exe: "Claude.exe".into(), title: "New chat".into() };
        assert!(should_clear_selection(&window, Focus::Editable));
        assert!(!should_clear_selection(&window, Focus::NotEditable));
        assert!(!should_clear_selection(&window, Focus::Unknown));
        assert!(!should_clear_selection(&Target::File("prompt.md".into()), Focus::Editable));
    }

    #[test]
    fn end_key_is_sent_like_a_real_keyboard() {
        for up in [false, true] {
            let ki = unsafe { end_key(up).Anonymous.ki };
            assert_eq!(ki.wVk, VIRTUAL_KEY(VK_END));
            assert_eq!(ki.wScan, 0x4F);
            assert!(ki.dwFlags.contains(KEYEVENTF_EXTENDEDKEY));
            assert_eq!(ki.dwFlags.contains(KEYEVENTF_KEYUP), up);
        }
    }

    #[test]
    fn on_drop_runs_when_a_step_fails_early() {
        let ran = std::cell::Cell::new(false);
        let step = || -> Result<(), ()> {
            let _guard = OnDrop::new(|| ran.set(true));
            Err(())?;
            Ok(())
        };
        let _ = step();
        assert!(ran.get());
    }

    #[test]
    fn disarmed_on_drop_does_not_run() {
        let ran = std::cell::Cell::new(false);
        OnDrop::new(|| ran.set(true)).disarm();
        assert!(!ran.get());
    }

    #[test]
    fn terminals_are_recognised() {
        for exe in ["windowsterminal.exe", "WindowsTerminal.exe", "openconsole.exe", "conhost.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "wezterm-gui.exe", "alacritty.exe", "mintty.exe"] {
            assert!(is_terminal_host(exe), "{exe}");
        }
    }

    #[test]
    fn browsers_and_claude_desktop_are_not_terminals() {
        for exe in ["chrome.exe", "msedge.exe", "firefox.exe", "claude.exe", "code.exe", ""] {
            assert!(!is_terminal_host(exe), "{exe}");
        }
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
    fn clipboard_snapshot_round_trips_text_and_html() {
        let user = snapshot().expect("clipboard opens");
        let mut cb = arboard::Clipboard::new().unwrap();
        cb.set_html("<b>before</b>", Some("before")).unwrap();
        let saved = snapshot().unwrap();
        cb.set_text("during").unwrap();
        restore(Snapshot(saved.0.clone()));
        let again = snapshot().unwrap();
        let text = arboard::Clipboard::new().unwrap().get_text().unwrap();
        restore(user);
        assert_eq!(text, "before");
        for item in &saved.0 {
            assert!(again.0.contains(item), "format {} not restored", item.0);
        }
        assert!(saved.0.len() >= 2, "expected text and HTML formats, got {}", saved.0.len());
    }
}
