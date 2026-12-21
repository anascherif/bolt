use crate::backends::openai_compat::{groq, openrouter};
use crate::backends::opencode::OpenCodeBackend;
use crate::backends::{Backend, Chain};
use crate::cache::{DEFAULT_CAPACITY, ResultCache};
use crate::capture::{
    CaptureError, Focus, Target, capture, clear_selection, client_rect, focused_element, foreground_hwnd, foreground_target,
    is_claude_code_prompt_file, is_terminal_host, leave_result_on_clipboard, paste_back, set_hit_area, should_clear_selection,
};
use crate::config::{BackendKind, Config, config_dir};
use crate::context::{ConversationContext, for_claude_code};
use crate::contract::Answer;
use crate::enhance::{EnhanceError, EnhanceInput, EnhanceOutcome, Enhancer, SYSTEM_PROMPT};
use crate::gate::{GateToken, TriggerGate};
use crate::history::{Entry, History};
use crate::popup_layout::{
    Anchor, Placement, Point, Rect, Side, Theme, box_or_cursor, hit_area, is_user_move, layout, moved_by_user, theme_for,
};
use crate::secrets;
use crate::session::SessionSlot;
use serde::Serialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

static GATE: LazyLock<TriggerGate> = LazyLock::new(TriggerGate::default);

pub struct Session {
    pub target: Target,
    pub original: Option<String>,
    pub focus: Focus,
    pub context: Option<ConversationContext>,
    pub answers: Vec<Answer>,
    _token: GateToken<'static>,
}

pub struct AppState {
    pub enhancer: RwLock<Arc<Enhancer>>,
    pub session: Mutex<SessionSlot<Session>>,
    pub config: Config,
    pub exit_on_close: bool,
    pub last_state: Mutex<Option<serde_json::Value>>,
    pub layout: Mutex<LayoutState>,
    pub edit_terminal: Option<isize>,
    pub history: Mutex<History>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn history_path() -> PathBuf {
    config_dir().join("history.jsonl")
}

// Claude Code keeps its own transcript; only chat apps need Bolt's record.
pub fn history_entry(target: &Target, text: &str, at: u64) -> Option<Entry> {
    match target {
        Target::Window { exe, title, .. } => Some(Entry { exe: exe.clone(), title: title.clone(), at, text: text.to_string() }),
        Target::File(_) => None,
    }
}

async fn context_for(app: &AppHandle, target: &Target, text: &str) -> Option<ConversationContext> {
    let state = app.state::<AppState>();
    if !state.config.use_context {
        return None;
    }
    match target {
        Target::File(path) => {
            let path = path.clone();
            tauri::async_runtime::spawn_blocking(move || for_claude_code(&path)).await.ok().flatten()
        }
        Target::Window { exe, title, .. } => {
            state.history.lock().expect("history lock").context_for(exe, title, now_secs(), text)
        }
    }
}

pub struct LayoutState {
    pub theme: Theme,
    pub anchor: Option<Anchor>,
    pub scale: f64,
    pub placed: Option<Point>,
    pub dragged: bool,
}

impl LayoutState {
    pub fn new(theme: Theme) -> Self {
        Self { theme, anchor: None, scale: 1.0, placed: None, dragged: false }
    }
}

#[derive(Debug, Serialize)]
pub struct FitResult {
    pub side: Side,
    pub pointer_x: Option<f64>,
    pub height: f64,
}

// The page needs the granted height: near a crowded box the window can be shorter than it asked for.
pub fn fit_result(p: &Placement, scale: f64) -> FitResult {
    FitResult { side: p.side, pointer_x: p.pointer_x.map(|x| x as f64 / scale), height: p.h as f64 / scale }
}

// Height of the loading card, margins included, in CSS px: the page reports the real height once it renders.
const LOADING_H: f64 = 150.0;

pub fn load_config() -> (Config, Option<String>) {
    crate::config::migrate_legacy_config_dir();
    match Config::load_or_create(&config_dir().join("config.toml")) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(format!("config.toml has an error, using defaults: {e}"))),
    }
}

pub fn build_enhancer(config: &Config) -> Enhancer {
    let mut backends: Vec<Box<dyn Backend>> = Vec::new();
    for kind in &config.backend_order {
        match kind {
            BackendKind::Groq => {
                if let Some(key) = secrets::get_key("groq") {
                    backends.push(Box::new(groq(key, None)));
                }
            }
            BackendKind::Opencode => {
                backends.push(Box::new(OpenCodeBackend::new(config.opencode_models.clone(), Arc::from(SYSTEM_PROMPT))));
            }
            BackendKind::Openrouter => {
                if let Some(key) = secrets::get_key("openrouter") {
                    backends.push(Box::new(openrouter(key, config.openrouter_models.clone(), None)));
                }
            }
        }
    }
    let cache = ResultCache::load(config_dir().join("cache.json"), DEFAULT_CAPACITY);
    Enhancer::new(Chain::new(backends), cache, config.clone())
}

pub fn decorate(mut payload: serde_json::Value, theme: Theme, session: Option<u64>) -> serde_json::Value {
    if let Some(fields) = payload.as_object_mut() {
        fields.insert("theme".into(), json!(theme));
        fields.insert("session".into(), json!(session));
    }
    payload
}

fn emit_state(app: &AppHandle, payload: serde_json::Value) {
    let state = app.state::<AppState>();
    let theme = state.layout.lock().expect("layout lock").theme;
    let session = state.session.lock().expect("session lock").current().map(|(id, _)| id);
    let payload = decorate(payload, theme, session);
    *state.last_state.lock().expect("state lock") = Some(payload.clone());
    let _ = app.emit_to("popup", "popup-state", payload);
}

// A request can outlive its popup (Esc during loading); its result must not reach the next session.
fn emit_for(app: &AppHandle, session_id: u64, payload: serde_json::Value) {
    if app.state::<AppState>().session.lock().expect("session lock").is_current(session_id) {
        emit_state(app, payload);
    }
}

fn cursor_point(app: &AppHandle) -> Point {
    app.cursor_position().map(|c| Point { x: c.x as i32, y: c.y as i32 }).unwrap_or(Point { x: 0, y: 0 })
}

// Work area and scale of the monitor under a point, so the card never lands under the taskbar.
fn monitor_at(app: &AppHandle, p: Point) -> (Rect, f64) {
    let monitor = app.monitor_from_point(p.x as f64, p.y as f64).ok().flatten().or_else(|| app.primary_monitor().ok().flatten());
    match monitor {
        Some(m) => {
            let area = m.work_area();
            let rect = Rect { x: area.position.x, y: area.position.y, w: area.size.width as i32, h: area.size.height as i32 };
            (rect, m.scale_factor())
        }
        None => (Rect { x: 0, y: 0, w: 1920, h: 1080 }, 1.0),
    }
}

fn centre(r: Rect) -> Point {
    Point { x: r.center_x(), y: r.y + r.h / 2 }
}

fn anchor_for(app: &AppHandle, target: &Target, text_box: Option<Rect>) -> (Anchor, f64) {
    let cursor = cursor_point(app);
    let docked = |window: Option<Rect>| {
        let (monitor, scale) = monitor_at(app, window.map(centre).unwrap_or(cursor));
        (Anchor::Dock { window, monitor }, scale)
    };
    match target {
        Target::File(_) => docked(app.state::<AppState>().edit_terminal.and_then(client_rect)),
        Target::Window { hwnd, exe, .. } if is_terminal_host(exe) => docked(client_rect(*hwnd)),
        Target::Window { .. } => match text_box {
            Some(rect) => {
                let (rect_monitor, rect_scale) = monitor_at(app, centre(rect));
                let (cursor_monitor, cursor_scale) = monitor_at(app, cursor);
                let anchor = box_or_cursor(rect, rect_monitor, cursor, cursor_monitor);
                let scale = if matches!(anchor, Anchor::TextBox { .. }) { rect_scale } else { cursor_scale };
                (anchor, scale)
            }
            None => {
                let (monitor, scale) = monitor_at(app, cursor);
                (Anchor::Cursor { point: cursor, monitor }, scale)
            }
        },
    }
}

fn set_layout(app: &AppHandle, target: &Target, text_box: Option<Rect>) {
    let (anchor, scale) = anchor_for(app, target, text_box);
    let state = app.state::<AppState>();
    *state.layout.lock().expect("layout lock") = LayoutState { anchor: Some(anchor), scale, ..LayoutState::new(theme_for(target)) };
}

pub trait PopupWindow {
    fn move_to(&self, x: i32, y: i32);
    fn resize(&self, w: u32, h: u32);
}

impl PopupWindow for tauri::WebviewWindow {
    fn move_to(&self, x: i32, y: i32) {
        let _ = self.set_position(PhysicalPosition::new(x, y));
    }

    fn resize(&self, w: u32, h: u32) {
        let _ = self.set_size(PhysicalSize::new(w, h));
    }
}

// Sizes are physical pixels of the target monitor: resizing first, on a monitor with another scale, lets the
// DPI change that follows the move rescale the size. Moving again undoes any position that change suggested.
pub fn apply_placement(win: &impl PopupWindow, p: &Placement) {
    win.move_to(p.x, p.y);
    win.resize(p.w.max(1) as u32, p.h.max(1) as u32);
    win.move_to(p.x, p.y);
}

fn place_popup(app: &AppHandle, height_css: f64) -> Option<FitResult> {
    let win = app.get_webview_window("popup")?;
    let state = app.state::<AppState>();
    let (anchor, scale, dragged) = {
        let l = state.layout.lock().expect("layout lock");
        (l.anchor?, l.scale, l.dragged)
    };
    let window_h = (height_css * scale).round() as i32;
    let mut p = layout(&anchor, window_h, scale);
    let mut area = hit_area(&p, &anchor);
    if dragged && let Ok(pos) = win.outer_position() {
        let pos = Point { x: pos.x, y: pos.y };
        p = moved_by_user(&p, window_h, pos, monitor_at(app, pos).0);
        area = None;
    }
    state.layout.lock().expect("layout lock").placed = Some(Point { x: p.x, y: p.y });
    apply_placement(&win, &p);
    if let Ok(h) = win.hwnd() {
        set_hit_area(h.0 as isize, area);
    }
    Some(fit_result(&p, scale))
}

fn show_popup(app: &AppHandle) {
    let Some(win) = app.get_webview_window("popup") else { return };
    place_popup(app, LOADING_H);
    let _ = win.show();
    let _ = win.set_focus();
}

#[tauri::command]
fn fit_popup(app: AppHandle, height: f64) -> Result<FitResult, String> {
    place_popup(&app, height).ok_or_else(|| "the popup has no anchor".to_string())
}

pub fn show_error(app: &AppHandle, message: &str) {
    let state = app.state::<AppState>();
    let unplaced = state.layout.lock().expect("layout lock").anchor.is_none();
    if unplaced {
        let (anchor, scale) = if state.edit_terminal.is_some() {
            anchor_for(app, &Target::File(PathBuf::new()), None)
        } else {
            let cursor = cursor_point(app);
            let (monitor, scale) = monitor_at(app, cursor);
            (Anchor::Cursor { point: cursor, monitor }, scale)
        };
        let mut l = state.layout.lock().expect("layout lock");
        l.anchor = Some(anchor);
        l.scale = scale;
        l.dragged = false;
    }
    show_popup(app);
    emit_state(app, json!({"kind": "error", "message": message}));
}

fn describe(e: &EnhanceError) -> String {
    match e {
        EnhanceError::AllFailed(c) if c.attempts.is_empty() => {
            "No backend is ready: the backends in config.toml need an API key that is not saved. \
             Open the tray menu, choose Set API keys..., and add one. Your text was not changed."
                .to_string()
        }
        EnhanceError::AllFailed(c) => {
            let lines: Vec<String> = c.attempts.iter().map(|(n, r)| format!("{n}: {r}")).collect();
            format!("Every backend failed. Your text was not changed.\n{}", lines.join("\n"))
        }
        other => format!("{other}. Your text was not changed."),
    }
}

fn update_tray(app: &AppHandle, outcome: &EnhanceOutcome) {
    if let EnhanceOutcome::Result { backend, quota, .. } = outcome {
        let q = quota
            .as_ref()
            .and_then(|q| Some(format!(" {}/{}", q.remaining?, q.limit?)))
            .unwrap_or_default();
        if let Some(tray) = app.try_state::<TrayIcon>() {
            let _ = tray.set_tooltip(Some(format!("Bolt - {backend}{q}")));
        }
    }
}

pub async fn run_enhance(
    app: AppHandle,
    session_id: u64,
    original: String,
    answers: Vec<Answer>,
    context: Option<ConversationContext>,
) {
    let state = app.state::<AppState>();
    let enhancer = state.enhancer.read().expect("enhancer lock").clone();
    emit_for(&app, session_id, json!({"kind": "loading"}));
    match enhancer.enhance(&EnhanceInput { original, answers, context }).await {
        Ok(outcome) => {
            update_tray(&app, &outcome);
            emit_for(&app, session_id, serde_json::to_value(&outcome).unwrap_or_default());
        }
        Err(e) => emit_for(&app, session_id, json!({"kind": "error", "message": describe(&e)})),
    }
}

pub fn start_session(app: &AppHandle, target: Target, token: GateToken<'static>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let t = target.clone();
        let captured = tauri::async_runtime::spawn_blocking(move || {
            let (focus, text_box) = match t {
                Target::File(_) => (Focus::Editable, None),
                Target::Window { .. } => focused_element(),
            };
            (capture(&t).map(|text| (text, focus)), text_box)
        })
        .await
        .unwrap_or_else(|e| (Err(CaptureError::Os(e.to_string())), None));
        let (captured, text_box) = captured;
        set_layout(&app, &target, text_box);
        let state = app.state::<AppState>();
        match captured {
            Ok((text, focus)) => {
                let context = context_for(&app, &target, &text).await;
                let session = Session { target, original: Some(text.clone()), focus, context: context.clone(), answers: vec![], _token: token };
                let id = state.session.lock().expect("session lock").start(session);
                show_popup(&app);
                if focus == Focus::Editable {
                    run_enhance(app.clone(), id, text, vec![], context).await;
                } else {
                    let preview: String = text.chars().take(600).collect();
                    emit_for(&app, id, json!({"kind": "confirm", "preview": preview, "chars": text.chars().count()}));
                }
            }
            Err(e) => {
                let session = Session { target, original: None, focus: Focus::Unknown, context: None, answers: vec![], _token: token };
                state.session.lock().expect("session lock").start(session);
                show_error(&app, &e.to_string());
            }
        }
    });
}

fn on_hotkey(app: &AppHandle) {
    let Some(token) = GATE.try_enter() else { return };
    let target = match foreground_target() {
        Ok(t) => t,
        Err(_) => return,
    };
    if let Target::Window { exe, .. } = &target {
        let disabled = &app.state::<AppState>().config.disabled_apps;
        if disabled.iter().any(|d| d.eq_ignore_ascii_case(exe)) {
            return;
        }
    }
    start_session(app, target, token);
}

pub fn gate_token() -> Option<GateToken<'static>> {
    GATE.try_enter()
}

fn close_popup(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("popup") {
        let _ = win.hide();
    }
    let state = app.state::<AppState>();
    state.session.lock().expect("session lock").end();
    state.last_state.lock().expect("state lock").take();
    if state.exit_on_close {
        app.exit(0);
    }
}

fn current_original(state: &AppState) -> Option<(u64, String, Option<ConversationContext>)> {
    let slot = state.session.lock().expect("session lock");
    slot.current().and_then(|(id, s)| Some((id, s.original.clone()?, s.context.clone())))
}

#[tauri::command]
async fn submit_answers(app: AppHandle, state: State<'_, AppState>, answers: Vec<Answer>) -> Result<(), String> {
    let Some((id, original, context)) = current_original(&state) else { return Err("no prompt to enhance".into()) };
    if let Some(s) = state.session.lock().expect("session lock").current_mut(id) {
        s.answers = answers.clone();
    }
    run_enhance(app, id, original, answers, context).await;
    Ok(())
}

// None once the context is gone, so a second click on Remove sends nothing.
pub fn take_context_for_rerun(
    context: &mut Option<ConversationContext>,
    original: Option<&str>,
    answers: &[Answer],
) -> Option<(String, Vec<Answer>)> {
    context.take()?;
    Some((original?.to_string(), answers.to_vec()))
}

#[tauri::command]
async fn drop_context(app: AppHandle, state: State<'_, AppState>, session: Option<u64>) -> Result<(), String> {
    let original = {
        let mut slot = state.session.lock().expect("session lock");
        let id = match session {
            Some(id) => id,
            None => slot.current().map(|(id, _)| id).ok_or("no prompt to enhance")?,
        };
        let s = slot.current_mut(id).ok_or("no prompt to enhance")?;
        match take_context_for_rerun(&mut s.context, s.original.as_deref(), &s.answers) {
            Some((text, answers)) => (id, text, answers),
            None => return Ok(()),
        }
    };
    run_enhance(app, original.0, original.1, original.2, None).await;
    Ok(())
}

#[tauri::command]
async fn keep(app: AppHandle, state: State<'_, AppState>, text: String, session: Option<u64>) -> Result<(), String> {
    let begun = {
        let mut slot = state.session.lock().expect("session lock");
        match session {
            Some(id) => slot.begin_keep_for(id),
            None => slot.begin_keep(),
        }
        .map(|s| (s.target.clone(), s.focus))
    };
    let Some((target, focus)) = begun else { return Err("nothing to replace".into()) };
    let entry = history_entry(&target, &text, now_secs()).filter(|_| state.config.keep_history && state.config.use_context);
    if let Some(win) = app.get_webview_window("popup") {
        let _ = win.hide();
    }
    let leave = leave_result_on_clipboard(focus);
    let result = tauri::async_runtime::spawn_blocking(move || paste_back(&target, &text, leave))
        .await
        .unwrap_or_else(|e| Err(CaptureError::Os(e.to_string())));
    match result {
        Ok(()) => {
            if let Some(e) = entry {
                state.history.lock().expect("history lock").push(e);
            }
            close_popup(&app);
            Ok(())
        }
        Err(e) => {
            state.session.lock().expect("session lock").keep_failed();
            show_error(&app, &e.to_string());
            Err(e.to_string())
        }
    }
}

#[tauri::command]
async fn confirm_send(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let Some((id, original, context)) = current_original(&state) else { return Err("no text to send".into()) };
    run_enhance(app, id, original, vec![], context).await;
    Ok(())
}

#[tauri::command]
fn current_state(state: State<'_, AppState>) -> Option<serde_json::Value> {
    state.last_state.lock().expect("state lock").clone()
}

#[tauri::command]
async fn discard(app: AppHandle, state: State<'_, AppState>, session: Option<u64>) -> Result<(), String> {
    let pending = {
        let slot = state.session.lock().expect("session lock");
        // A close that started before another session began belongs to the old one, which is gone already.
        if let (Some(asked), Some((id, _))) = (session, slot.current())
            && asked != id
        {
            return Ok(());
        }
        slot.current().map(|(_, s)| (s.target.clone(), s.focus))
    };
    if let Some(win) = app.get_webview_window("popup") {
        let _ = win.hide();
    }
    // Discard must never fail: if the window changed, the selection is simply left as it is.
    if let Some((target, _)) = pending.filter(|(t, f)| should_clear_selection(t, *f)) {
        let _ = tauri::async_runtime::spawn_blocking(move || clear_selection(&target)).await;
    }
    close_popup(&app);
    Ok(())
}

#[tauri::command]
fn save_keys(state: State<'_, AppState>, groq: Option<String>, openrouter: Option<String>) -> Result<(), String> {
    if let Some(k) = groq.filter(|k| !k.trim().is_empty()) {
        secrets::set_key("groq", &k)?;
    }
    if let Some(k) = openrouter.filter(|k| !k.trim().is_empty()) {
        secrets::set_key("openrouter", &k)?;
    }
    *state.enhancer.write().expect("enhancer lock") = Arc::new(build_enhancer(&state.config));
    Ok(())
}

fn open_keys_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("keys") {
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let _ = WebviewWindowBuilder::new(app, "keys", WebviewUrl::App("keys.html".into()))
        .title("Bolt - API keys")
        .inner_size(460.0, 300.0)
        .resizable(false)
        .build();
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    let keys = MenuItem::with_id(app, "keys", "Set API keys...", true, None::<&str>)?;
    let config = MenuItem::with_id(app, "config", "Open config file", true, None::<&str>)?;
    let start = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, autostart, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&keys, &config, &start, &sep, &quit])?;
    let tray = TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().cloned().expect("app icon"))
        .tooltip("Bolt")
        .menu(&menu)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "keys" => open_keys_window(app),
            "config" => {
                let _ = std::process::Command::new("cmd")
                    .args(["/C", "start", "", &config_dir().join("config.toml").to_string_lossy()])
                    .spawn();
            }
            "autostart" => {
                let al = app.autolaunch();
                let _ = if al.is_enabled().unwrap_or(false) { al.disable() } else { al.enable() };
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    app.manage(tray);
    Ok(())
}

fn already_running() -> bool {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::w;
    unsafe {
        let handle = CreateMutexW(None, true, w!("Local\\BoltTray"));
        // The handle is intentionally leaked: the mutex must live as long as the process.
        handle.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS
    }
}

pub fn base_builder(state: AppState) -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default()
        .manage(state)
        .on_window_event(|window, event| {
            // Alt+F4 still closes an undecorated window; destroying the popup would leave the
            // session (and the hotkey gate) held, and nothing could be shown again.
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "popup"
            {
                api.prevent_close();
                close_popup(window.app_handle());
            }
            if let WindowEvent::Moved(pos) = event
                && window.label() == "popup"
                && let Ok(now) = window.outer_position()
            {
                let state = window.app_handle().state::<AppState>();
                let mut l = state.layout.lock().expect("layout lock");
                if is_user_move(Point { x: pos.x, y: pos.y }, Point { x: now.x, y: now.y }, l.placed) && !l.dragged {
                    l.dragged = true;
                    // Away from the box, the clip would only cut the shadow and keep clicks off that strip.
                    if let Ok(h) = window.hwnd() {
                        set_hit_area(h.0 as isize, None);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            submit_answers,
            keep,
            discard,
            save_keys,
            current_state,
            confirm_send,
            fit_popup,
            drop_context
        ])
}

pub fn run_tray() {
    if already_running() {
        return;
    }
    let (config, config_error) = load_config();
    secrets::import_groq_from_env();
    let state = AppState {
        enhancer: RwLock::new(Arc::new(build_enhancer(&config))),
        session: Mutex::new(SessionSlot::default()),
        config: config.clone(),
        exit_on_close: false,
        last_state: Mutex::new(None),
        layout: Mutex::new(LayoutState::new(Theme::Light)),
        edit_terminal: None,
        history: Mutex::new(History::load(history_path())),
    };
    let hotkey = config.hotkey.clone();
    base_builder(state)
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        on_hotkey(app);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let handle = app.handle().clone();
            build_tray(&handle)?;
            if let Err(e) = handle.global_shortcut().register(hotkey.as_str()) {
                show_error(&handle, &format!("Hotkey {hotkey} is taken or invalid ({e}) - change it in config.toml"));
            } else if let Some(msg) = config_error {
                show_error(&handle, &msg);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}

pub fn run_edit(path: PathBuf) -> i32 {
    let (config, config_error) = load_config();
    if !is_claude_code_prompt_file(&path) {
        return std::process::Command::new(&config.fallback_editor)
            .arg(&path)
            .status()
            .map(|s| s.code().unwrap_or(1))
            .unwrap_or(1);
    }
    // Claude Code's terminal is still in front here: no window of ours exists yet.
    let edit_terminal = foreground_hwnd();
    secrets::import_groq_from_env();
    let state = AppState {
        enhancer: RwLock::new(Arc::new(build_enhancer(&config))),
        session: Mutex::new(SessionSlot::default()),
        config,
        exit_on_close: true,
        last_state: Mutex::new(None),
        layout: Mutex::new(LayoutState::new(Theme::Terminal)),
        edit_terminal,
        history: Mutex::new(History::load(history_path())),
    };
    base_builder(state)
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Some(msg) = config_error {
                show_error(&handle, &msg);
            }
            if let Some(token) = gate_token() {
                start_session(&handle, Target::File(path.clone()), token);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::ChainError;

    #[test]
    fn placement_moves_before_it_resizes_and_moves_again() {
        struct Log(std::cell::RefCell<Vec<String>>);
        impl PopupWindow for Log {
            fn move_to(&self, x: i32, y: i32) {
                self.0.borrow_mut().push(format!("move {x},{y}"));
            }
            fn resize(&self, w: u32, h: u32) {
                self.0.borrow_mut().push(format!("size {w}x{h}"));
            }
        }
        let log = Log(Default::default());
        let p = Placement { x: -1500, y: 200, w: 900, h: 600, side: Side::Above, pointer_x: None };
        apply_placement(&log, &p);
        assert_eq!(*log.0.borrow(), ["move -1500,200", "size 900x600", "move -1500,200"]);
    }

    #[test]
    fn fit_result_is_in_css_pixels() {
        let p = Placement { x: 10, y: 20, w: 1152, h: 570, side: Side::Above, pointer_x: Some(330) };
        let r = fit_result(&p, 1.5);
        assert_eq!((r.side, r.pointer_x, r.height), (Side::Above, Some(220.0), 380.0));
    }

    #[test]
    fn decorate_adds_theme_and_session() {
        let v = decorate(json!({"kind": "loading"}), Theme::Terminal, Some(7));
        assert_eq!(v, json!({"kind": "loading", "theme": "terminal", "session": 7}));
    }

    #[test]
    fn decorate_keeps_other_fields() {
        let v = decorate(json!({"kind": "error", "message": "m"}), Theme::Light, None);
        assert_eq!(v, json!({"kind": "error", "message": "m", "theme": "light", "session": null}));
    }

    #[test]
    fn empty_chain_says_which_step_is_missing() {
        let msg = describe(&EnhanceError::AllFailed(ChainError { attempts: vec![] }));
        assert!(msg.contains("No backend is ready"), "{msg}");
        assert!(msg.contains("Set API keys"), "{msg}");
    }

    #[test]
    fn failed_attempts_are_listed() {
        let attempts = vec![("groq".to_string(), "401 invalid key".to_string())];
        let msg = describe(&EnhanceError::AllFailed(ChainError { attempts }));
        assert!(msg.contains("groq: 401 invalid key"), "{msg}");
    }

    #[test]
    fn kept_text_is_recorded_for_windows_only() {
        let window = Target::Window { hwnd: 1, exe: "chrome.exe".into(), title: "Garden - Claude".into() };
        let e = history_entry(&window, "add a blog", 42).unwrap();
        assert_eq!((e.exe.as_str(), e.title.as_str(), e.at, e.text.as_str()), ("chrome.exe", "Garden - Claude", 42, "add a blog"));
        assert!(history_entry(&Target::File("x".into()), "add a blog", 42).is_none());
    }

    #[test]
    fn remove_keeps_the_answers_already_given() {
        let mut context = Some(ConversationContext { first_prompt: Some("build a shop".into()), ..Default::default() });
        let answers = vec![Answer { question_id: "q1".into(), question: "Which stack?".into(), text: Some("Rust".into()) }];
        let (original, kept) = take_context_for_rerun(&mut context, Some("add a cart"), &answers).unwrap();
        assert_eq!((original.as_str(), kept), ("add a cart", answers));
        assert!(context.is_none());
    }

    #[test]
    fn second_remove_does_not_run_again() {
        let mut context = Some(ConversationContext { first_prompt: Some("build a shop".into()), ..Default::default() });
        assert!(take_context_for_rerun(&mut context, Some("add a cart"), &[]).is_some());
        assert!(take_context_for_rerun(&mut context, Some("add a cart"), &[]).is_none());
    }
}
