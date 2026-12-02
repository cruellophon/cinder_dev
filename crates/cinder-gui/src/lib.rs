pub mod app_state;
pub mod backend;
pub mod chat;
pub mod customizations;
pub mod demo;
pub mod editor;
pub mod explorer;
pub mod forge;
pub mod graph;
pub mod icons;
pub mod inspector;
pub mod markdown;
pub mod modals;
pub mod plugins;
pub mod settings;
pub mod sidebar;
pub mod theme;

use app_state::{
    AgentSubTab, EditorTab, ExtensionsSubTab, GuiState, ModelsSubTab, SettingsTab, SidebarTab,
    StageTab, WorkspaceFocus,
};
use backend::{BackendEvent, BackendHandle, FolderPickTarget};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use icons::{icon_button, Icon};
use image::ImageFormat;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use theme::{
    apply_palette, draw_cinder_flame, floating_drawer_frame, install_system_fonts,
    paint_spatial_ambient_glow, underline_tab, CinderPalette,
};

const CINDER_ICO_BYTES: &[u8] = include_bytes!("../../../bins/cinder-app/ui/cinder.ico");

#[derive(Debug, Clone, Default)]
pub struct CinderLaunchOptions {
    pub screenshot_out: Option<PathBuf>,
    pub open_stage: bool,
    pub open_graph: bool,
    pub open_file: Option<String>,
    pub open_settings: bool,
    pub open_memory: bool,
    pub open_automations: bool,
    pub open_forge: bool,
    pub open_customizations: bool,
    pub demo_state: Option<String>,
    pub theme_override: Option<String>,
}

pub fn load_cinder_icon_data() -> Option<egui::IconData> {
    let img = image::load_from_memory_with_format(CINDER_ICO_BYTES, ImageFormat::Ico).ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

pub fn run_native_cinder_with_launch(opts: CinderLaunchOptions) -> anyhow::Result<()> {
    let persisted_ui = if opts.demo_state.is_none() {
        let state_path = harness_store::CinderPaths::discover().state_file;
        std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<harness_store::PersistedState>(&raw).ok())
            .map(|ps| ps.settings.ui)
    } else {
        None
    };
    let init_w = persisted_ui
        .as_ref()
        .and_then(|u| u.window_width)
        .unwrap_or(1560.0)
        .clamp(800.0, 3840.0);
    let init_h = persisted_ui
        .as_ref()
        .and_then(|u| u.window_height)
        .unwrap_or(960.0)
        .clamp(560.0, 2160.0);
    let init_max = persisted_ui
        .as_ref()
        .is_some_and(|u| u.window_maximized);
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([init_w, init_h])
        .with_min_inner_size([960.0, 640.0])
        .with_maximized(init_max)
        .with_title(format!(
            "Cinder v{} — Local Agentic IDE & Model Forge",
            env!("CARGO_PKG_VERSION")
        ))
        .with_drag_and_drop(true);
    #[cfg(target_os = "macos")]
    let mut viewport = viewport
        .with_decorations(true)
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_titlebar_buttons_shown(true);
    #[cfg(not(target_os = "macos"))]
    let mut viewport = viewport.with_decorations(false);
    if let Some(icon) = load_cinder_icon_data() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    let theme_override = opts
        .theme_override
        .as_deref()
        .and_then(demo::normalize_theme_arg)
        .map(str::to_string);
    let demo_preset = opts.demo_state.as_deref().and_then(demo::DemoPreset::parse);
    let demo_guard = match demo_preset {
        Some(preset) => Some(demo::stage_demo_environment(preset, theme_override.as_deref())?),
        None => None,
    };
    let custom_data_dir = demo_guard.as_ref().map(|g| g.data_dir());

    eframe::run_native(
        "Cinder",
        options,
        Box::new(move |cc| {
            install_system_fonts(&cc.egui_ctx);
            let mut app = CinderApp::new(&cc.egui_ctx, custom_data_dir, demo_guard, theme_override)?;
            if let Some(preset) = demo_preset {
                demo::apply_demo_preset_to_state(preset, &mut app.state, &app.backend);
            }
            if opts.open_stage {
                app.state.show_workbench = true;
                app.state.sidebar_tab = SidebarTab::Files;
            }
            if opts.open_graph {
                app.state.open_stage_tab(StageTab::Graph);
            }
            if let Some(rel) = opts.open_file.clone() {
                app.state.open_stage_tab(StageTab::Editor);
                app.backend.load_workspace_file(rel);
            }
            if opts.open_settings {
                app.state.open_settings_hub();
            }
            if opts.open_memory {
                app.state.open_agent_settings(AgentSubTab::Memory);
            }
            if opts.open_automations {
                app.state.open_settings(SettingsTab::Automations);
            }
            if opts.open_forge {
                app.state.open_models_settings(ModelsSubTab::Vault);
            }
            if opts.open_customizations {
                app.state.open_extensions_settings(ExtensionsSubTab::Plugins);
            }
            if let Some(path) = opts.screenshot_out.clone() {
                app.screenshot = Some(ScreenshotCapture::new(path));
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe native window failed: {e}"))
}

struct ScreenshotCapture {
    out_path: PathBuf,
    frames_seen: u32,
    started_at: std::time::Instant,
    requested: bool,
    saved: bool,
}

impl ScreenshotCapture {
    fn new(out_path: PathBuf) -> Self {
        Self {
            out_path,
            frames_seen: 0,
            started_at: std::time::Instant::now(),
            requested: false,
            saved: false,
        }
    }
}

struct CinderApp {
    backend: Arc<BackendHandle>,
    rx: Receiver<BackendEvent>,
    state: GuiState,
    last_applied_theme_key: String,
    #[cfg(windows)]
    last_dwm_border_key: Option<[u8; 3]>,
    screenshot: Option<ScreenshotCapture>,
    _demo_guard: Option<demo::DemoDirGuard>,
    theme_override: Option<String>,
}

#[cfg(windows)]
fn apply_win32_window_rounding(border_color: Color32) -> bool {
    use std::ffi::{c_char, c_void};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn LoadLibraryA(lp_lib_file_name: *const c_char) -> isize;
        fn GetProcAddress(h_module: isize, lp_proc_name: *const c_char) -> *const c_void;
    }
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            lp_enum_func: extern "system" fn(isize, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(h_wnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn IsWindowVisible(h_wnd: isize) -> i32;
    }

    type DwmSetWindowAttributeFn =
        unsafe extern "system" fn(isize, u32, *const c_void, u32) -> i32;

    struct SearchCtx {
        pid: u32,
        hwnds: Vec<isize>,
    }

    extern "system" fn enum_cb(hwnd: isize, lparam: isize) -> i32 {
        unsafe {
            let ctx = &mut *(lparam as *mut SearchCtx);
            let mut win_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == ctx.pid && IsWindowVisible(hwnd) != 0 {
                ctx.hwnds.push(hwnd);
            }
        }
        1
    }

    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWCP_ROUND: u32 = 2;

    static DWM_SET_ATTR: std::sync::OnceLock<Option<DwmSetWindowAttributeFn>> =
        std::sync::OnceLock::new();
    let dwm_set = match *DWM_SET_ATTR.get_or_init(|| {
        let dwmapi_mod = unsafe { LoadLibraryA(c"dwmapi.dll".as_ptr()) };
        if dwmapi_mod == 0 {
            return None;
        }
        let proc = unsafe { GetProcAddress(dwmapi_mod, c"DwmSetWindowAttribute".as_ptr()) };
        if proc.is_null() {
            return None;
        }
        Some(unsafe { std::mem::transmute::<*const c_void, DwmSetWindowAttributeFn>(proc) })
    }) {
        Some(f) => f,
        None => return false,
    };

    let mut ctx = SearchCtx {
        pid: unsafe { GetCurrentProcessId() },
        hwnds: Vec::new(),
    };
    unsafe {
        EnumWindows(enum_cb, (&mut ctx as *mut SearchCtx) as isize);
    }
    if ctx.hwnds.is_empty() {
        return false;
    }

    let corner_pref: u32 = DWMWCP_ROUND;
    let colorref: u32 = (border_color.r() as u32)
        | ((border_color.g() as u32) << 8)
        | ((border_color.b() as u32) << 16);

    for hwnd in ctx.hwnds {
        unsafe {
            let _ = dwm_set(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner_pref as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = dwm_set(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&colorref as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
    true
}

#[cfg(windows)]
fn enable_win32_drag_drop_filters() {
    #[link(name = "user32")]
    extern "system" {
        fn ChangeWindowMessageFilter(message: u32, dw_flag: u32) -> i32;
    }
    const WM_DROPFILES: u32 = 0x0233;
    const WM_COPYDATA: u32 = 0x004A;
    const WM_COPYGLOBALDATA: u32 = 0x0049;
    const MSGFLT_ADD: u32 = 1;
    unsafe {
        ChangeWindowMessageFilter(WM_DROPFILES, MSGFLT_ADD);
        ChangeWindowMessageFilter(WM_COPYDATA, MSGFLT_ADD);
        ChangeWindowMessageFilter(WM_COPYGLOBALDATA, MSGFLT_ADD);
    }
}

#[cfg(windows)]
fn poll_win32_ctrl_v_down() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_CONTROL: i32 = 0x11;
    const VK_V: i32 = 0x56;
    unsafe {
        let ctrl_down = (GetAsyncKeyState(VK_CONTROL) as u16 & 0x8000) != 0;
        let v_down = (GetAsyncKeyState(VK_V) as u16 & 0x8000) != 0;
        ctrl_down && v_down
    }
}

impl CinderApp {
    fn new(
        ctx: &egui::Context,
        custom_data_dir: Option<PathBuf>,
        demo_guard: Option<demo::DemoDirGuard>,
        theme_override: Option<String>,
    ) -> anyhow::Result<Self> {
        #[cfg(windows)]
        enable_win32_drag_drop_filters();
        let (backend, rx) = match custom_data_dir {
            Some(dir) => BackendHandle::start_with_paths(
                ctx.clone(),
                harness_store::CinderPaths::from_base_dir(dir),
            )?,
            None => BackendHandle::start(ctx.clone())?,
        };
        let state = GuiState::new();
        let mut default_ui = harness_store::UiCustomization::default();
        if let Some(ref t) = theme_override {
            default_ui.theme = t.clone();
        }
        let p = CinderPalette::from_ui(&default_ui);
        apply_palette(ctx, &p);

        Ok(Self {
            backend,
            rx,
            state,
            last_applied_theme_key: String::new(),
            #[cfg(windows)]
            last_dwm_border_key: None,
            screenshot: None,
            _demo_guard: demo_guard,
            theme_override,
        })
    }

    fn process_screenshot(&mut self, ctx: &egui::Context) {
        let Some(ref mut cap) = self.screenshot else {
            return;
        };
        let captured = ctx.input(|i| {
            i.raw.events.iter().find_map(|ev| match ev {
                egui::Event::Screenshot { image, .. } => Some(Arc::clone(image)),
                _ => None,
            })
        });
        if let Some(img) = captured {
            if !cap.saved {
                let w = img.size[0] as u32;
                let h = img.size[1] as u32;
                let mut rgba = Vec::with_capacity(img.pixels.len() * 4);
                for px in &img.pixels {
                    rgba.extend_from_slice(&[px.r(), px.g(), px.b(), 255]);
                }
                if let Some(buf) = image::RgbaImage::from_raw(w, h, rgba) {
                    if let Some(parent) = cap.out_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = buf.save(&cap.out_path);
                }
                cap.saved = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if !cap.requested {
            cap.frames_seen += 1;
            if (self.state.snap.is_some() && cap.frames_seen >= 8)
                || cap.started_at.elapsed().as_secs() >= 6
            {
                cap.requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::UserData::default(),
                ));
            }
        }
        ctx.request_repaint();
    }

    fn drain_backend_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                BackendEvent::FullSnapshot(snap) => {
                    self.state.sync_from_snapshot(&snap);
                    self.state.snap = Some(Arc::new(*snap));
                }
                BackendEvent::LiveTick {
                    live_activity,
                    downloads,
                    install_jobs,
                    server_status,
                    privacy_audit,
                    live_gpus,
                    live_vram_history,
                    was_downloading_or_installing_finished,
                } => {
                    if let Some(ref mut snap_arc) = self.state.snap {
                        let snap = Arc::make_mut(snap_arc);
                        snap.settings.privacy_mode = privacy_audit.privacy_mode;
                        snap.live_activity = live_activity;
                        snap.downloads = downloads;
                        snap.install_jobs = install_jobs;
                        snap.server_status = server_status;
                        snap.privacy_audit = privacy_audit;
                        if let Some(hist) = live_vram_history {
                            snap.vram_history = hist;
                        }
                        if let Some(gpus) = live_gpus {
                            if let Some(first_tot) = gpus.first().map(|g| g.vram_total_mb) {
                                if first_tot > 0 {
                                    snap.hardware.primary_vram_mb = first_tot;
                                }
                            }
                            snap.hardware.gpus = gpus;
                        }
                    }
                    if was_downloading_or_installing_finished {
                        self.state.set_toast("Background task finished.", false);
                    }
                }
                BackendEvent::TurnFinished(res) => {
                    self.state.is_generating = false;
                    match res {
                        Ok(sess) => {
                            self.state.last_turn_error = None;
                            if let Some(ref mut snap_arc) = self.state.snap {
                                let snap = Arc::make_mut(snap_arc);
                                snap.active_session = Some(sess);
                            }
                        }
                        Err(err_msg) => {
                            let structured = crate::app_state::classify_turn_error(&err_msg);
                            self.state.set_toast(structured.title.clone(), true);
                            self.state.last_turn_error = Some(structured);
                        }
                    }
                }
                BackendEvent::ChatRewound {
                    session,
                    prompt_text,
                    attached_files,
                    attachments,
                } => {
                    self.state.is_generating = false;
                    if let Some(ref mut snap_arc) = self.state.snap {
                        let snap = Arc::make_mut(snap_arc);
                        snap.active_session = Some(session);
                    }
                    if !prompt_text.is_empty()
                        || !attached_files.is_empty()
                        || !attachments.is_empty()
                    {
                        self.state.prompt_text = prompt_text;
                        self.state.attached_files = attached_files;
                        self.state.attached_media = attachments;
                    }
                }
                BackendEvent::SessionForked {
                    new_session_id,
                    title: _,
                } => {
                    self.state.is_generating = false;
                    self.backend.select_session(new_session_id);
                    self.state.return_to_workspace();
                }
                BackendEvent::Toast { msg, is_error } => {
                    self.state.set_toast(msg, is_error);
                }
                BackendEvent::FolderPicked { target, path } => {
                    if target == FolderPickTarget::Vault {
                        self.state.vault_dir_draft = path;
                    }
                }
                BackendEvent::FilesPicked(paths) => {
                    let pbs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
                    let ws_root = self
                        .state
                        .snap
                        .as_ref()
                        .map(|s| s.settings.active_workspace_path.trim())
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from);
                    self.backend.ingest_external_attachments(ws_root, pbs);
                    self.state.return_to_workspace();
                }
                BackendEvent::AttachmentsIngested(ingested) => {
                    if let Some(open_dir) = self.state.apply_ingested_attachments(ingested) {
                        self.backend.select_workspace(open_dir);
                    }
                    self.state.return_to_workspace();
                }
                BackendEvent::ClipboardTextForChat(txt) => {
                    self.state.prompt_text.push_str(&txt);
                }
                BackendEvent::ClipboardTextForEditor { rel_path, text } => {
                    if let Some(tab) = self
                        .state
                        .editor_tabs
                        .iter_mut()
                        .find(|t| t.rel_path == rel_path)
                    {
                        tab.content.push_str(&text);
                    }
                }
                BackendEvent::FileLoaded(payload) => {
                    let rel = payload.rel_path.clone();
                    if let Some(pos) = self.state.editor_tabs.iter().position(|t| t.rel_path == rel) {
                        self.state.editor_tabs[pos] = EditorTab::from_payload(payload);
                    } else {
                        self.state.editor_tabs.push(EditorTab::from_payload(payload));
                    }
                    self.state.active_tab_path = Some(rel);
                    self.state.open_stage_tab(StageTab::Editor);
                }
                BackendEvent::HfSearchResults(res) => {
                    self.state.hf_results = res;
                }
                BackendEvent::HfRepoInspected(det) => {
                    self.state.hf_repo_details = Some(det);
                }
                BackendEvent::ProviderVerifyResults(statuses) => {
                    self.state.verify_statuses = statuses;
                }
                BackendEvent::KnowledgeIndexed(st) => {
                    self.state.kb_stats = Some(st);
                }
                BackendEvent::KnowledgeHits(hits) => {
                    self.state.kb_hits = hits;
                }
                BackendEvent::TerminalOutput {
                    cmd,
                    exit_code,
                    output,
                    duration_ms,
                    cwd,
                } => {
                    if !cwd.trim().is_empty() {
                        self.state.terminal_cwd = cwd;
                    }
                    self.state.terminal_output = format!(
                        "$ {cmd}\n\n{output}\n\n[exit {exit_code} in {duration_ms}ms]"
                    );
                }
                BackendEvent::GitDiffLoaded(entries) => {
                    self.state.git_diff_entries = entries;
                    self.state.git_diff_loading = false;
                    if let Some(ref snap) = self.state.snap {
                        self.state.git_diff_loaded_for_ws =
                            snap.settings.active_workspace_path.clone();
                    }
                }
                BackendEvent::McpProbed(probe) => {
                    self.state.mcp_probes.insert(probe.server_id.clone(), probe);
                }
                BackendEvent::AntigravityExported(json_str) => {
                    self.state.agy_export_json = Some(json_str);
                }
                BackendEvent::EntryRenamed { old_rel, new_rel } => {
                    for tab in &mut self.state.editor_tabs {
                        if tab.rel_path == old_rel {
                            tab.rel_path = new_rel.clone();
                        }
                    }
                    if self.state.active_tab_path.as_deref() == Some(&old_rel) {
                        self.state.active_tab_path = Some(new_rel);
                    }
                }
                BackendEvent::EntryDeleted { rel_path } => {
                    self.state.editor_tabs.retain(|t| t.rel_path != rel_path);
                    if self.state.active_tab_path.as_deref() == Some(&rel_path) {
                        self.state.active_tab_path =
                            self.state.editor_tabs.last().map(|t| t.rel_path.clone());
                    }
                }
            }
        }
    }

    fn handle_shortcuts_and_dnd(&mut self, ctx: &egui::Context) {
        let wants_kbd = ctx.wants_keyboard_input();
        let (focused, ctrl_active, has_text_paste, fallback_paste_evt, dropped) = ctx.input(|i| {
            let cmd = i.modifiers.command || i.modifiers.ctrl;
            if cmd && i.key_pressed(egui::Key::B) {
                self.state.show_sidebar = !self.state.show_sidebar;
            }
            if !self.state.show_settings_modal {
                if cmd && i.modifiers.shift && i.key_pressed(egui::Key::E) {
                    self.state.toggle_files_sidebar();
                } else if cmd && i.key_pressed(egui::Key::E) {
                    self.state.toggle_workbench();
                }
                if cmd && i.modifiers.shift && i.key_pressed(egui::Key::W) {
                    self.state.toggle_workspace_focus();
                }
                if cmd && i.modifiers.shift && i.key_pressed(egui::Key::G) {
                    self.state.open_stage_tab(StageTab::Graph);
                }
                if cmd && i.modifiers.shift && i.key_pressed(egui::Key::D) {
                    self.backend.open_daily_note();
                }
                if cmd && i.key_pressed(egui::Key::Backtick) {
                    self.state.show_terminal = !self.state.show_terminal;
                    if self.state.show_terminal {
                        self.state.open_stage_tab(StageTab::Editor);
                    }
                }
            }
            if cmd && i.modifiers.shift && i.key_pressed(egui::Key::F) {
                self.state.show_settings_modal = false;
                self.state.show_sidebar = true;
                self.state.sidebar_tab = SidebarTab::Chats;
                self.state.show_session_filter = true;
            }
            if cmd && i.key_pressed(egui::Key::K) {
                self.state.show_cmd_palette = !self.state.show_cmd_palette;
                if self.state.show_cmd_palette {
                    self.state.close_transient_popovers();
                }
            }
            if cmd && i.key_pressed(egui::Key::Comma) {
                if self.state.show_settings_modal {
                    self.state.show_settings_modal = false;
                } else {
                    self.state.open_settings_hub();
                }
            }
            let question_pressed = !wants_kbd
                && !self.state.show_cmd_palette
                && i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Text(t) if t == "?"));
            if (cmd && i.key_pressed(egui::Key::Slash)) || question_pressed {
                self.state.show_shortcuts_modal = !self.state.show_shortcuts_modal;
            }
            if self.state.show_settings_modal
                && self.state.settings_in_hub
                && self.state.settings_search.trim().is_empty()
                && !wants_kbd
                && !self.state.show_cmd_palette
                && !self.state.show_shortcuts_modal
            {
                if i.key_pressed(egui::Key::Num1) {
                    self.state.open_settings(SettingsTab::PrivacySecurity);
                } else if i.key_pressed(egui::Key::Num2) {
                    self.state.open_models_settings(ModelsSubTab::Providers);
                } else if i.key_pressed(egui::Key::Num3) {
                    self.state.open_settings(SettingsTab::General);
                } else if i.key_pressed(egui::Key::Num4) {
                    self.state.open_models_settings(ModelsSubTab::Vault);
                } else if i.key_pressed(egui::Key::Num5) {
                    self.state.open_agent_settings(AgentSubTab::Autonomy);
                } else if i.key_pressed(egui::Key::Num6) {
                    self.state.open_agent_settings(AgentSubTab::Memory);
                } else if i.key_pressed(egui::Key::Slash) && !cmd {
                    self.state.focus_settings_search_next = true;
                }
            }
            if cmd && i.key_pressed(egui::Key::S) {
                if let Some(ap) = self.state.active_tab_path.clone() {
                    if let Some(tab) = self.state.editor_tabs.iter_mut().find(|t| t.rel_path == ap)
                    {
                        if tab.kind == "text" {
                            let content = tab.content.clone();
                            tab.saved_content = content.clone();
                            self.backend.save_workspace_file(ap, content);
                        }
                    }
                }
            }
            if !self.state.show_settings_modal {
                let stage_editor_active = self.state.show_workbench
                    && self.state.stage_tab == StageTab::Editor
                    && self.state.workspace_focus == WorkspaceFocus::Stage;
                if cmd && !i.modifiers.shift && i.key_pressed(egui::Key::F) {
                    if stage_editor_active {
                        self.state.editor_find_open = !self.state.editor_find_open;
                    } else {
                        let next = !self.state.show_chat_find;
                        self.state.show_chat_find = next;
                        if next {
                            self.state.chat_find_focus_req = true;
                        } else {
                            self.state.chat_find_query.clear();
                            self.state.chat_find_scroll_to_msg = None;
                        }
                    }
                }
                if cmd && i.modifiers.shift && i.key_pressed(egui::Key::M) {
                    if let Some(ref snap) = self.state.snap {
                        let is_orch = snap
                            .active_session
                            .as_ref()
                            .is_some_and(|s| s.mode == harness_store::AgentMode::Orchestrator);
                        let cur_id = if is_orch {
                            snap.settings.orchestrator.planner_model_id.as_str()
                        } else {
                            snap.settings.active_model_id.as_str()
                        };
                        if let Some(next_id) = crate::app_state::next_favorite_model(
                            &snap.settings.favorite_models,
                            cur_id,
                        ) {
                            let disp = crate::app_state::resolve_model_display_name(snap, &next_id);
                            if is_orch {
                                let mut o = snap.settings.orchestrator.clone();
                                o.planner_model_id = next_id;
                                self.backend.save_ui_and_orch(None, Some(o));
                            } else {
                                self.backend.update_settings(move |s| {
                                    s.active_model_id = next_id;
                                });
                            }
                            self.state
                                .set_toast(format!("Switched to favorite model: {disp}"), false);
                        } else {
                            self.state.set_toast(
                                "Star favorite models in the Model Picker first.",
                                false,
                            );
                        }
                    }
                }
            }
            if !self.state.show_settings_modal
                && self.state.show_workbench
                && self.state.stage_tab == StageTab::Editor
                && cmd
                && i.key_pressed(egui::Key::W)
            {
                if let Some(ap) = self.state.active_tab_path.clone() {
                    if let Some(pos) = self
                        .state
                        .editor_tabs
                        .iter()
                        .position(|t| t.rel_path == ap)
                    {
                        if self.state.editor_tabs[pos].is_dirty() {
                            self.state.prompt_modal =
                                crate::app_state::PromptModal::ConfirmCloseDirtyTab {
                                    tab_idx: pos,
                                    rel_path: ap,
                                };
                        } else {
                            self.state.editor_tabs.remove(pos);
                            self.state.active_tab_path =
                                self.state.editor_tabs.last().map(|t| t.rel_path.clone());
                        }
                    }
                }
            }
            if i.key_pressed(egui::Key::Escape) {
                if self.state.show_shortcuts_modal {
                    self.state.show_shortcuts_modal = false;
                } else if self.state.show_onboarding_wizard {
                    self.state.show_onboarding_wizard = false;
                    self.state.onboarding_dismissed_session = true;
                } else if self.state.show_cmd_palette {
                    self.state.show_cmd_palette = false;
                } else if self.state.show_chat_find {
                    self.state.show_chat_find = false;
                    self.state.chat_find_query.clear();
                    self.state.chat_find_scroll_to_msg = None;
                } else if !matches!(self.state.prompt_modal, crate::app_state::PromptModal::None) {
                    self.state.prompt_modal = crate::app_state::PromptModal::None;
                } else if self.state.show_settings_modal
                    && !self.state.settings_in_hub
                    && self.state.settings_search.trim().is_empty()
                {
                    self.state.settings_in_hub = true;
                } else {
                    self.state.close_transient_popovers();
                    self.state.show_settings_modal = false;
                    self.state.dragging_explorer_item = None;
                }
            }

            let ctrl_active = cmd;
            let has_text_paste = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::Paste(s) if !s.is_empty()));
            let key_v_down = ctrl_active && i.key_pressed(egui::Key::V);
            let recent_ctrl = self
                .state
                .last_ctrl_down_at
                .map(|t| t.elapsed() <= std::time::Duration::from_millis(350))
                .unwrap_or(false);
            let key_v_released_after_ctrl = (ctrl_active || recent_ctrl)
                && i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::V,
                            pressed: false,
                            ..
                        }
                    )
                });
            let shift_insert = i.modifiers.shift && i.key_pressed(egui::Key::Insert);
            let empty_paste = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::Paste(s) if s.is_empty()));
            let fallback_paste_evt =
                key_v_down || key_v_released_after_ctrl || shift_insert || empty_paste;

            (
                i.focused,
                ctrl_active,
                has_text_paste,
                fallback_paste_evt,
                i.raw.dropped_files.clone(),
            )
        });

        if ctrl_active {
            self.state.last_ctrl_down_at = Some(std::time::Instant::now());
        }

        // Ctrl+V Screenshot / Image / File paste into Chat
        // Note: egui-winit 0.31 swallows Ctrl+V key-down when clipboard has an image (no text),
        // so we poll Win32 GetAsyncKeyState and combine with key-release/empty-paste fallbacks.
        #[cfg(windows)]
        let win32_ctrl_v = focused && poll_win32_ctrl_v_down();
        #[cfg(not(windows))]
        let win32_ctrl_v = {
            let _ = focused;
            false
        };

        let rising_ctrl_v = win32_ctrl_v && !self.state.ctrl_v_latch;
        if win32_ctrl_v {
            self.state.ctrl_v_latch = true;
            self.state.last_ctrl_down_at = Some(std::time::Instant::now());
        } else {
            // Reset latch only after keys are released so key-release in the next frame won't double-fire.
            if self.state.ctrl_v_latch && !win32_ctrl_v && !fallback_paste_evt {
                self.state.ctrl_v_latch = false;
            }
        }

        let can_paste_in_chat = !self.state.show_settings_modal
            && !self.state.show_cmd_palette
            && (self.state.composer_focused || !wants_kbd);

        if can_paste_in_chat && !has_text_paste && (rising_ctrl_v || (!self.state.ctrl_v_latch && fallback_paste_evt)) {
            if win32_ctrl_v {
                self.state.ctrl_v_latch = true;
            }
            let ws_root = self
                .state
                .snap
                .as_ref()
                .map(|s| s.settings.active_workspace_path.trim())
                .filter(|p| !p.is_empty())
                .map(PathBuf::from);
            self.backend.ingest_clipboard_for_chat(ws_root, false, false);
        }

        // Native OS Drag & Drop onto window (paths AND raw dropped bytes)
        if !dropped.is_empty() {
            let mut paths = Vec::new();
            let mut any_attached = false;
            for df in dropped {
                if let Some(p) = df.path {
                    paths.push(p);
                } else if let Some(bytes) = df.bytes {
                    let fname = if df.name.trim().is_empty() {
                        "dropped-attachment.bin".to_string()
                    } else {
                        df.name.clone()
                    };
                    self.backend.ingest_dropped_bytes(fname, bytes.to_vec());
                    any_attached = true;
                }
            }
            if !paths.is_empty() {
                let ws_root = self
                    .state
                    .snap
                    .as_ref()
                    .map(|s| s.settings.active_workspace_path.trim())
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from);
                self.backend.ingest_external_attachments(ws_root, paths);
                any_attached = true;
            }
            if any_attached {
                self.state.return_to_workspace();
                self.state.show_cmd_palette = false;
                ctx.request_repaint();
            }
        }
    }
}

impl eframe::App for CinderApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_backend_events();
        self.handle_shortcuts_and_dnd(ctx);
        if let Some((suggested_name, code_body)) = ctx.data_mut(|d| {
            d.remove_temp::<(String, String)>(egui::Id::new("cinder_pending_save_code"))
        }) {
            self.backend.save_text_as(suggested_name, code_body);
        }

        if self._demo_guard.is_none() && !self.state.layout_prefs_hydrated {
            if let Some(ref snap) = self.state.snap {
                let u = &snap.settings.ui;
                if let Some(sw) = u.sidebar_width {
                    self.state.sidebar_width = sw.clamp(216.0, 360.0);
                }
                if let Some(st) = u.stage_width {
                    self.state.stage_width = st.clamp(340.0, 1200.0);
                }
                if let Some(th) = u.terminal_height {
                    self.state.terminal_height = th.clamp(110.0, 520.0);
                }
                self.state.editor_line_numbers = u.editor_line_numbers;
                self.state.editor_word_wrap = u.editor_word_wrap;
                self.state.last_saved_layout_sig = (
                    self.state.sidebar_width,
                    self.state.stage_width,
                    self.state.terminal_height,
                    self.state.editor_line_numbers,
                    self.state.editor_word_wrap,
                );
                self.state.layout_prefs_hydrated = true;
            }
        }

        let mut ui_cfg = self
            .state
            .snap
            .as_ref()
            .map(|s| s.settings.ui.clone())
            .unwrap_or_default();
        if let Some(ref t) = self.theme_override {
            ui_cfg.theme = t.clone();
        }
        let theme_key = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            ui_cfg.theme,
            ui_cfg.accent_color,
            ui_cfg.font_scale,
            ui_cfg.code_font_scale,
            ui_cfg.ui_density,
            ui_cfg.ambient_glow,
            ui_cfg.corner_style
        );
        let p = CinderPalette::from_ui(&ui_cfg);
        if theme_key != self.last_applied_theme_key {
            apply_palette(ctx, &p);
            self.last_applied_theme_key = theme_key;
        }
        #[cfg(windows)]
        {
            let dwm_key = [p.border.r(), p.border.g(), p.border.b()];
            if self.last_dwm_border_key != Some(dwm_key) && apply_win32_window_rounding(p.border) {
                self.last_dwm_border_key = Some(dwm_key);
            }
        }

        // Seamless spatial canvas & single top ambient glow painted behind all panels
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        let screen_rect = ctx.screen_rect();
        bg_painter.rect_filled(screen_rect, CornerRadius::ZERO, p.bg);
        if screen_rect.width() > 1.0 && screen_rect.height() > 1.0 {
            paint_spatial_ambient_glow(&bg_painter, screen_rect, &p);
        }

        // Spatial Floating Top Pill Strip (transparent over seamless canvas)
        egui::TopBottomPanel::top("cinder_topbar")
            .exact_height(if cfg!(target_os = "macos") { 50.0 } else { 48.0 })
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                sidebar::render_topbar(ctx, ui, &mut self.state, &self.backend, &p);
            });

        if self.state.show_settings_modal && !self.state.detached_settings {
            egui::CentralPanel::default()
                .frame(Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::ZERO))
                .show(ctx, |ui| {
                    settings::render_settings_content(
                        ctx,
                        ui,
                        &mut self.state,
                        &self.backend,
                        &p,
                    );
                });
        } else {
            let mut sidebar_rect_opt: Option<egui::Rect> = None;
            let mut workbench_rect_opt: Option<egui::Rect> = None;
            let mut chat_rect_opt: Option<egui::Rect> = None;

            // Left Floating Drawer ([Chats | Files])
            if self.state.show_sidebar {
                let sb_resp = egui::SidePanel::left("cinder_left_sidebar")
                    .resizable(true)
                    .default_width(self.state.sidebar_width)
                    .width_range(216.0..=360.0)
                    .show_separator_line(false)
                    .frame(
                        Frame::new()
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin {
                                left: 10,
                                right: 4,
                                top: 2,
                                bottom: 10,
                            }),
                    )
                    .show(ctx, |ui| {
                        floating_drawer_frame(&p).show(ui, |ui| {
                            ui.set_min_size(ui.available_size());
                            sidebar::render_left_sidebar(ui, &mut self.state, &self.backend, &p);
                        });
                    });
                self.state.sidebar_width = sb_resp.response.rect.width().clamp(216.0, 360.0);
                sidebar_rect_opt = Some(sb_resp.response.rect);
            }

            // Spatial Primary Canvas (Zen Chat center OR Stage floating drawer)
            match self.state.workspace_focus {
                WorkspaceFocus::Chat => {
                    if self.state.show_workbench && !self.state.detached_stage {
                        let max_wb_w = (ctx.screen_rect().width() * 0.58).max(460.0);
                        let wb_resp = egui::SidePanel::right("cinder_workbench_stage")
                            .resizable(true)
                            .default_width(self.state.stage_width.clamp(340.0, max_wb_w))
                            .width_range(340.0..=max_wb_w)
                            .show_separator_line(false)
                            .frame(
                                Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .inner_margin(Margin {
                                        left: 4,
                                        right: 10,
                                        top: 2,
                                        bottom: 10,
                                    }),
                            )
                            .show(ctx, |ui| {
                                floating_drawer_frame(&p).show(ui, |ui| {
                                    ui.set_min_size(ui.available_size());
                                    render_coding_stage(ctx, ui, &mut self.state, &self.backend, &p);
                                });
                            });
                        self.state.stage_width = wb_resp.response.rect.width().clamp(340.0, max_wb_w);
                        workbench_rect_opt = Some(wb_resp.response.rect);
                    }

                    let cp_resp = egui::CentralPanel::default()
                        .frame(Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::ZERO))
                        .show(ctx, |ui| {
                            chat::render_chat_column(ctx, ui, &mut self.state, &self.backend, &p);
                        });
                    chat_rect_opt = Some(cp_resp.response.rect);
                }
                WorkspaceFocus::Stage => {
                    if self.state.dock_chat_when_stage_focused {
                        let max_chat_w = (ctx.screen_rect().width() * 0.50).max(380.0);
                        let ch_resp = egui::SidePanel::right("cinder_docked_chat")
                            .resizable(true)
                            .default_width(
                                (ctx.screen_rect().width() * 0.34).clamp(320.0, max_chat_w),
                            )
                            .width_range(300.0..=max_chat_w)
                            .show_separator_line(false)
                            .frame(
                                Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .inner_margin(Margin {
                                        left: 4,
                                        right: 10,
                                        top: 2,
                                        bottom: 10,
                                    }),
                            )
                            .show(ctx, |ui| {
                                floating_drawer_frame(&p).show(ui, |ui| {
                                    ui.set_min_size(ui.available_size());
                                    chat::render_chat_column(
                                        ctx,
                                        ui,
                                        &mut self.state,
                                        &self.backend,
                                        &p,
                                    );
                                });
                            });
                        chat_rect_opt = Some(ch_resp.response.rect);
                    }

                    let left_m = if self.state.show_sidebar { 4 } else { 10 };
                    let right_m = if self.state.dock_chat_when_stage_focused {
                        4
                    } else {
                        10
                    };
                    let wb_resp = egui::CentralPanel::default()
                        .frame(
                            Frame::new()
                                .fill(Color32::TRANSPARENT)
                                .inner_margin(Margin {
                                    left: left_m,
                                    right: right_m,
                                    top: 2,
                                    bottom: 10,
                                }),
                        )
                        .show(ctx, |ui| {
                            paint_spatial_ambient_glow(ui.painter(), ui.max_rect(), &p);
                            floating_drawer_frame(&p).show(ui, |ui| {
                                ui.set_min_size(ui.available_size());
                                render_coding_stage(ctx, ui, &mut self.state, &self.backend, &p);
                            });
                        });
                    workbench_rect_opt = Some(wb_resp.response.rect);
                }
            }

            // In-app File Tree Drag & Drop -> attach to Chat or open in Editor
            if let Some((drag_rel, is_dir)) = self.state.dragging_explorer_item.clone() {
                if let Some(pos) = ctx.pointer_interact_pos().or_else(|| ctx.pointer_hover_pos()) {
                    let over_wb = workbench_rect_opt.map(|r| r.contains(pos)).unwrap_or(false);
                    let over_sb = sidebar_rect_opt.map(|r| r.contains(pos)).unwrap_or(false);
                    let over_chat = chat_rect_opt.map(|r| r.contains(pos)).unwrap_or(false);
                    let tip = if over_wb && !is_dir {
                        format!("Drop to open {drag_rel} in Editor")
                    } else if over_chat || !over_sb {
                        format!("Drop to attach {drag_rel} to Chat")
                    } else {
                        drag_rel.clone()
                    };
                    egui::Area::new(egui::Id::new("cinder_explorer_drag_ghost"))
                        .order(egui::Order::Tooltip)
                        .fixed_pos(pos + egui::vec2(14.0, 14.0))
                        .interactable(false)
                        .show(ctx, |ui| {
                            Frame::new()
                                .fill(p.bg_card)
                                .stroke(Stroke::new(1.0_f32, p.accent))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(10, 5))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new(tip).small().color(p.text));
                                });
                        });
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);

                    if ctx.input(|i| i.pointer.any_released()) {
                        self.state.dragging_explorer_item = None;
                        if over_wb && !is_dir {
                            self.backend.load_workspace_file(drag_rel);
                        } else if over_chat || !over_sb {
                            let ws_root = self
                                .state
                                .snap
                                .as_ref()
                                .map(|s| s.settings.active_workspace_path.clone())
                                .unwrap_or_default();
                            if !ws_root.trim().is_empty() {
                                let abs = drag_rel
                                    .split('/')
                                    .fold(PathBuf::from(&ws_root), |acc, seg| acc.join(seg));
                                self.backend
                                    .ingest_external_attachments(Some(PathBuf::from(&ws_root)), vec![abs]);
                            } else if !self.state.attached_files.iter().any(|f| f == &drag_rel) {
                                self.state.attached_files.push(drag_rel.clone());
                                self.state.set_toast(format!("Attached {drag_rel} to chat."), false);
                            }
                        }
                    }
                } else if ctx.input(|i| !i.pointer.any_down()) {
                    self.state.dragging_explorer_item = None;
                }
            }
        }

        // Unified Telemetry Dashboard drawer (docked)
        chat::token_monitor::render_dashboard_drawer(ctx, &mut self.state, &self.backend, &p);

        // Detached native OS windows sharing Cinder's exact frameless spatial chrome
        if self.state.detached_stage {
            let mut dock_now = false;
            render_detached_window_shell(
                ctx,
                egui::ViewportId::from_hash_of("cinder_detached_stage"),
                "Workbench Stage",
                [920.0, 740.0],
                [520.0, 400.0],
                &p,
                &mut dock_now,
                |vctx, ui| {
                    render_coding_stage(vctx, ui, &mut self.state, &self.backend, &p);
                },
            );
            if dock_now {
                self.state.dock_stage();
            }
        }
        if self.state.detached_settings {
            let mut dock_now = false;
            render_detached_window_shell(
                ctx,
                egui::ViewportId::from_hash_of("cinder_detached_settings"),
                "Control Hub & Model Forge",
                [1040.0, 760.0],
                [640.0, 480.0],
                &p,
                &mut dock_now,
                |vctx, ui| {
                    settings::render_settings_content(
                        vctx,
                        ui,
                        &mut self.state,
                        &self.backend,
                        &p,
                    );
                },
            );
            if dock_now {
                self.state.dock_settings();
            }
        }
        if self.state.detached_monitor {
            let mut dock_now = false;
            if let Some(snap) = self.state.snap.clone() {
                render_detached_window_shell(
                    ctx,
                    egui::ViewportId::from_hash_of("cinder_detached_monitor"),
                    "Telemetry Dashboard",
                    [440.0, 620.0],
                    [360.0, 420.0],
                    &p,
                    &mut dock_now,
                    |_vctx, ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("detached_dashboard_scroll")
                            .animated(false)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                Frame::new()
                                    .inner_margin(Margin::same(12))
                                    .show(ui, |ui| {
                                        chat::token_monitor::render_dashboard_cards(
                                            ui,
                                            &mut self.state,
                                            &self.backend,
                                            &snap,
                                            &p,
                                            true,
                                        );
                                    });
                            });
                    },
                );
            }
            if dock_now {
                self.state.dock_monitor();
            }
        }

        // Command Palette, Prompt Modals, Lightbox, Toasts
        modals::render_modals_and_toasts(ctx, &mut self.state, &self.backend, &p);

        if let Some(target) = markdown::take_clicked_wikilink(ctx) {
            self.state.navigate_to_wikilink(&self.backend, &target);
        }

        if let Some((suggested, code_body)) = markdown::take_open_code_in_stage(ctx) {
            let rel_path = format!("scratch/{suggested}");
            let tab = EditorTab {
                rel_path: rel_path.clone(),
                abs_path: PathBuf::new(),
                kind: "text".into(),
                content: code_body.clone(),
                saved_content: code_body.clone(),
                md_mode: crate::app_state::MarkdownViewMode::Source,
                size_bytes: code_body.len() as u64,
                bytes: Vec::new(),
            };
            if let Some(pos) = self
                .state
                .editor_tabs
                .iter()
                .position(|t| t.rel_path == rel_path)
            {
                self.state.editor_tabs[pos] = tab;
            } else {
                self.state.editor_tabs.push(tab);
            }
            self.state.active_tab_path = Some(rel_path);
            self.state.open_stage_tab(StageTab::Editor);
        }

        if let Some(action) = markdown::take_clicked_file_action(ctx) {
            match action {
                markdown::ClickedFileAction::Open { path, line } => {
                    self.state.pending_editor_jump_line = line.map(|l| (path.clone(), l));
                    if self.state.editor_tabs.iter().any(|t| t.rel_path == path) {
                        self.state.active_tab_path = Some(path);
                        self.state.open_stage_tab(StageTab::Editor);
                    } else {
                        self.backend.load_workspace_file(path);
                    }
                }
                markdown::ClickedFileAction::Reveal { path } => {
                    let ws_root = self
                        .state
                        .snap
                        .as_ref()
                        .map(|s| s.settings.active_workspace_path.clone())
                        .unwrap_or_default();
                    if ws_root.trim().is_empty() {
                        self.state.set_toast("Open a workspace folder first.", true);
                    } else {
                        match harness_tools::resolve_workspace_path(std::path::Path::new(&ws_root), &path) {
                            Ok(abs) => self.backend.reveal_entry(abs),
                            Err(e) => self.state.set_toast(format!("Reveal failed: {e}"), true),
                        }
                    }
                }
                markdown::ClickedFileAction::CopyPath { path } => {
                    crate::theme::copy_to_clipboard(ctx, &path);
                    self.state.set_toast(format!("Copied path: {path}"), false);
                }
            }
        }

        // Native OS Drag-and-Drop Overlay when hovering files over window
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            egui::Area::new(egui::Id::new("cinder_dnd_overlay"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .interactable(false)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(2.0_f32, p.accent))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::symmetric(36, 26))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                let (r, _) = ui.allocate_exact_size(
                                    egui::vec2(48.0, 48.0),
                                    egui::Sense::hover(),
                                );
                                draw_cinder_flame(ui.painter(), r.center(), 18.0, &p);
                                ui.label(
                                    egui::RichText::new("Drop Files or Pictures into Cinder")
                                        .heading()
                                        .strong(),
                                );
                                ui.label(
                                    egui::RichText::new(
                                        "Images route to Vision · PDFs & code attach cleanly",
                                    )
                                    .color(p.muted),
                                );
                            });
                        });
                });
        }

        if self._demo_guard.is_none() && self.state.layout_prefs_hydrated {
            let (raw_w, raw_h, win_min, win_max, close_req) = ctx.input(|i| {
                let vp = i.viewport();
                let r = vp.inner_rect.unwrap_or_else(|| ctx.screen_rect());
                (
                    r.width(),
                    r.height(),
                    vp.minimized.unwrap_or(false),
                    vp.maximized.unwrap_or(false),
                    vp.close_requested(),
                )
            });
            let valid_win_geom = !win_min && raw_w >= 200.0 && raw_h >= 200.0;
            let win_w = raw_w.clamp(800.0, 3840.0);
            let win_h = raw_h.clamp(560.0, 2160.0);
            let cur_layout_sig = (
                self.state.sidebar_width,
                self.state.stage_width,
                self.state.terminal_height,
                self.state.editor_line_numbers,
                self.state.editor_word_wrap,
            );
            let layout_changed = (cur_layout_sig.0 - self.state.last_saved_layout_sig.0).abs() > 1.5
                || (cur_layout_sig.1 - self.state.last_saved_layout_sig.1).abs() > 1.5
                || (cur_layout_sig.2 - self.state.last_saved_layout_sig.2).abs() > 1.5
                || cur_layout_sig.3 != self.state.last_saved_layout_sig.3
                || cur_layout_sig.4 != self.state.last_saved_layout_sig.4;

            let win_sig_id = egui::Id::new("cinder_last_saved_win_geom");
            let prev_win = ctx.data(|d| d.get_temp::<(f32, f32, bool)>(win_sig_id));
            let win_changed = valid_win_geom
                && prev_win.is_some_and(|(pw, ph, pm)| {
                    pm != win_max
                        || (!win_max && ((pw - win_w).abs() > 2.0 || (ph - win_h).abs() > 2.0))
                });
            if valid_win_geom && prev_win.is_none() {
                ctx.data_mut(|d| d.insert_temp(win_sig_id, (win_w, win_h, win_max)));
            }

            if (layout_changed || win_changed) && self.state.layout_save_dirty_since.is_none() {
                self.state.layout_save_dirty_since = Some(std::time::Instant::now());
            }

            let due = self
                .state
                .layout_save_dirty_since
                .is_some_and(|t| t.elapsed() >= std::time::Duration::from_millis(600));
            if due || (close_req && (layout_changed || win_changed || self.state.layout_save_dirty_since.is_some())) {
                self.backend
                    .save_ui_layout_prefs(crate::backend::UiLayoutPrefsPatch {
                        window_width: (valid_win_geom && !win_max).then_some(win_w),
                        window_height: (valid_win_geom && !win_max).then_some(win_h),
                        window_maximized: valid_win_geom.then_some(win_max),
                        sidebar_width: Some(self.state.sidebar_width),
                        stage_width: Some(self.state.stage_width),
                        terminal_height: Some(self.state.terminal_height),
                        editor_line_numbers: Some(self.state.editor_line_numbers),
                        editor_word_wrap: Some(self.state.editor_word_wrap),
                    });
                self.state.last_saved_layout_sig = cur_layout_sig;
                self.state.layout_save_dirty_since = None;
                if valid_win_geom {
                    ctx.data_mut(|d| d.insert_temp(win_sig_id, (win_w, win_h, win_max)));
                }
            }
        }

        handle_frameless_resize_edges(ctx, &p);
        self.process_screenshot(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.backend.shutdown_local_models();
    }
}

fn render_coding_stage(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let art_count = state
        .snap
        .as_ref()
        .and_then(|s| s.active_session.as_ref())
        .map(|s| s.artifacts.len())
        .unwrap_or(0);

    Frame::new()
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if underline_tab(ui, p, state.stage_tab == StageTab::Editor, "Editor").clicked() {
                    state.stage_tab = StageTab::Editor;
                }
                let art_lbl = if art_count > 0 {
                    format!("Artifacts ({art_count})")
                } else {
                    "Artifacts".into()
                };
                if underline_tab(ui, p, state.stage_tab == StageTab::Artifacts, &art_lbl).clicked() {
                    state.stage_tab = StageTab::Artifacts;
                }
                if underline_tab(ui, p, state.stage_tab == StageTab::Diffs, "Diffs").clicked() {
                    state.stage_tab = StageTab::Diffs;
                }
                if underline_tab(ui, p, state.stage_tab == StageTab::Graph, "Graph").clicked() {
                    state.stage_tab = StageTab::Graph;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if !state.detached_stage
                        && icon_button(ui, p, Icon::Close, false, "Close Stage (Ctrl+E)").clicked()
                    {
                        state.close_workbench();
                    }
                    if icon_button(
                        ui,
                        p,
                        Icon::Terminal,
                        state.show_terminal,
                        "Toggle Terminal (Ctrl+`)",
                    )
                    .clicked()
                    {
                        state.show_terminal = !state.show_terminal;
                        if state.show_terminal {
                            state.stage_tab = StageTab::Editor;
                        }
                    }
                    if !state.detached_stage
                        && icon_button(
                            ui,
                            p,
                            Icon::PopOut,
                            false,
                            "Pop Out Stage into its own OS window",
                        )
                        .clicked()
                    {
                        state.detach_stage();
                    }
                    if !state.detached_stage {
                        let is_focused_stage = state.workspace_focus == WorkspaceFocus::Stage;
                        let focus_tip = if is_focused_stage {
                            "Return Chat to center canvas (Ctrl+Shift+W)"
                        } else {
                            "Promote Stage to center canvas (Ctrl+Shift+W)"
                        };
                        if icon_button(
                            ui,
                            p,
                            Icon::WindowMaximize,
                            is_focused_stage,
                            focus_tip,
                        )
                        .clicked()
                        {
                            state.toggle_workspace_focus();
                        }
                        if is_focused_stage
                            && icon_button(
                                ui,
                                p,
                                Icon::PanelRight,
                                state.dock_chat_when_stage_focused,
                                if state.dock_chat_when_stage_focused {
                                    "Hide docked Chat side pane"
                                } else {
                                    "Show docked Chat side pane"
                                },
                            )
                            .clicked()
                        {
                            state.dock_chat_when_stage_focused =
                                !state.dock_chat_when_stage_focused;
                        }
                    }
                });
            });
        });
    let div_y = ui.cursor().top();
    ui.painter()
        .hline(ui.max_rect().x_range(), div_y, Stroke::new(1.0_f32, p.border));

    Frame::new()
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| match state.stage_tab {
            StageTab::Editor => editor::render_editor_view(ctx, ui, state, backend, p),
            StageTab::Artifacts | StageTab::Diffs => {
                inspector::render_inspector_view(ctx, ui, state, backend, p)
            }
            StageTab::Graph => graph::render_graph_view(ctx, ui, state, backend, p),
        });
}

#[allow(clippy::too_many_arguments)]
fn render_detached_window_shell(
    ctx: &egui::Context,
    vp_id: egui::ViewportId,
    title: &str,
    init_size: [f32; 2],
    min_size: [f32; 2],
    p: &CinderPalette,
    dock_requested: &mut bool,
    mut body: impl FnMut(&egui::Context, &mut egui::Ui),
) {
    let builder = egui::ViewportBuilder::default()
        .with_title(format!("Cinder — {title}"))
        .with_inner_size(init_size)
        .with_min_inner_size(min_size);
    #[cfg(target_os = "macos")]
    let mut builder = builder
        .with_decorations(true)
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    #[cfg(not(target_os = "macos"))]
    let mut builder = builder.with_decorations(false).with_transparent(false);
    if let Some(icon) = load_cinder_icon_data() {
        builder = builder.with_icon(Arc::new(icon));
    }

    ctx.show_viewport_immediate(vp_id, builder, |vctx, _class| {
        apply_palette(vctx, p);
        if vctx.input(|i| i.viewport().close_requested()) {
            *dock_requested = true;
            return;
        }
        let screen = vctx.screen_rect();
        // Paint the exact same spatial background & ambient ember glow as the main window
        let bg_painter = vctx.layer_painter(egui::LayerId::background());
        bg_painter.rect_filled(screen, CornerRadius::ZERO, p.bg);
        paint_spatial_ambient_glow(&bg_painter, screen, p);

        // Matching draggable frameless spatial titlebar
        egui::TopBottomPanel::top(egui::Id::new(("detached_topbar", vp_id)))
            .exact_height(42.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(12, 6)),
            )
            .show(vctx, |ui| {
                let bar_rect = ui.max_rect();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    #[cfg(target_os = "macos")]
                    ui.add_space(68.0);
                    let (orb_rect, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    draw_cinder_flame(ui.painter(), orb_rect.center(), 7.5, p);
                    ui.label(
                        egui::RichText::new(title)
                            .strong()
                            .size(p.base_font_size)
                            .color(p.text),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        #[cfg(not(target_os = "macos"))]
                        {
                            if icon_button(ui, p, Icon::Close, false, "Close & Dock Window")
                                .clicked()
                            {
                                *dock_requested = true;
                            }
                            let is_max =
                                vctx.input(|i| i.viewport().maximized.unwrap_or(false));
                            if icon_button(
                                ui,
                                p,
                                Icon::WindowMaximize,
                                is_max,
                                if is_max { "Restore" } else { "Maximize" },
                            )
                            .clicked()
                            {
                                vctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                            }
                            if icon_button(ui, p, Icon::WindowMinimize, false, "Minimize")
                                .clicked()
                            {
                                vctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                            ui.add_space(4.0);
                        }
                        if theme::secondary_button(ui, p, "Dock")
                            .on_hover_text("Dock back into the main Cinder window")
                            .clicked()
                        {
                            *dock_requested = true;
                        }
                    });
                });

                // Drag empty titlebar space to move the window; double-click to toggle maximize
                let drag_resp = ui.interact(
                    bar_rect.shrink2(egui::vec2(140.0, 0.0)),
                    ui.make_persistent_id(("detached_drag", vp_id)),
                    egui::Sense::click_and_drag(),
                );
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag_resp.double_clicked() {
                    let is_max = vctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    vctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                }
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin {
                        left: 10,
                        right: 10,
                        top: 0,
                        bottom: 10,
                    }),
            )
            .show(vctx, |ui| {
                floating_drawer_frame(p).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    body(vctx, ui);
                });
            });

        #[cfg(not(target_os = "macos"))]
        handle_frameless_resize_edges(vctx, p);
    });
}

fn handle_frameless_resize_edges(ctx: &egui::Context, p: &CinderPalette) {
    let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let screen = ctx.screen_rect();
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("cinder_window_border"),
    ))
    .rect_stroke(
        screen,
        if is_maximized {
            CornerRadius::ZERO
        } else {
            CornerRadius::same(8)
        },
        Stroke::new(1.0_f32, p.border),
        egui::StrokeKind::Inside,
    );
    if is_maximized {
        return;
    }

    let edge = 4.0_f32;
    let top_edge = 3.0_f32;
    let corner = 8.0_f32;
    if let Some(pos) = ctx.pointer_hover_pos() {
        let near_l = pos.x <= screen.left() + edge;
        let near_r = pos.x >= screen.right() - edge;
        let near_t = pos.y <= screen.top() + top_edge;
        let near_b = pos.y >= screen.bottom() - edge;
        let in_l_corner = pos.x <= screen.left() + corner;
        let in_r_corner = pos.x >= screen.right() - corner;
        let in_t_corner = pos.y <= screen.top() + corner;
        let in_b_corner = pos.y >= screen.bottom() - corner;

        let dir = if (near_t && in_l_corner) || (near_l && in_t_corner) {
            Some((
                egui::ResizeDirection::NorthWest,
                egui::CursorIcon::ResizeNwSe,
            ))
        } else if (near_t && in_r_corner) || (near_r && in_t_corner) {
            Some((
                egui::ResizeDirection::NorthEast,
                egui::CursorIcon::ResizeNeSw,
            ))
        } else if (near_b && in_l_corner) || (near_l && in_b_corner) {
            Some((
                egui::ResizeDirection::SouthWest,
                egui::CursorIcon::ResizeNeSw,
            ))
        } else if (near_b && in_r_corner) || (near_r && in_b_corner) {
            Some((
                egui::ResizeDirection::SouthEast,
                egui::CursorIcon::ResizeNwSe,
            ))
        } else if near_l {
            Some((
                egui::ResizeDirection::West,
                egui::CursorIcon::ResizeHorizontal,
            ))
        } else if near_r {
            Some((
                egui::ResizeDirection::East,
                egui::CursorIcon::ResizeHorizontal,
            ))
        } else if near_t {
            Some((
                egui::ResizeDirection::North,
                egui::CursorIcon::ResizeVertical,
            ))
        } else if near_b {
            Some((
                egui::ResizeDirection::South,
                egui::CursorIcon::ResizeVertical,
            ))
        } else {
            None
        };

        if let Some((resize_dir, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(resize_dir));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_embedded_cinder_ico_icon() {
        let icon = load_cinder_icon_data().expect("cinder.ico should decode cleanly");
        assert!(icon.width >= 16);
        assert!(icon.height >= 16);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    struct TempDirCleanup(PathBuf);
    impl Drop for TempDirCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn setup_headless(
        preset: demo::DemoPreset,
        theme: &str,
    ) -> (egui::Context, GuiState, Arc<BackendHandle>, CinderPalette, TempDirCleanup) {
        let ctx = egui::Context::default();
        install_system_fonts(&ctx);
        let dir = std::env::temp_dir()
            .join(format!("cinder_headless_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("create headless temp dir");
        let cleanup = TempDirCleanup(dir.clone());
        let backend = BackendHandle::new_for_headless_test(ctx.clone(), &dir);
        let snap = Arc::new(demo::build_demo_snapshot(preset, theme));
        let p = CinderPalette::from_ui(&snap.settings.ui);
        apply_palette(&ctx, &p);
        let mut state = GuiState::new();
        state.sync_from_snapshot(&snap);
        state.snap = Some(snap);
        (ctx, state, backend, p, cleanup)
    }

    #[test]
    fn chat_bubble_hover_produces_zero_layout_shift() {
        let (ctx, mut state, backend, p, _cleanup) =
            setup_headless(demo::DemoPreset::Chat, "cinder_forge");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));

        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(egui::pos2(5.0, 5.0))],
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::TopBottomPanel::top("test_topbar")
                    .exact_height(48.0)
                    .show_separator_line(false)
                    .show(ctx, |ui| {
                        sidebar::render_topbar(ctx, ui, &mut state, &backend, &p);
                    });
                egui::CentralPanel::default().show(ctx, |ui| {
                    chat::render_chat_column(ctx, ui, &mut state, &backend, &p);
                });
            });
        }

        let user_id = egui::Id::new(("test_chat_msg_rect", "demo-msg-user-1"));
        let asst_id = egui::Id::new(("test_chat_msg_rect", "demo-msg-asst-1"));
        let bar_id = egui::Id::new(("test_chat_toolbar_rect", "demo-msg-user-1"));

        let user_rect_idle = ctx
            .data(|d| d.get_temp::<egui::Rect>(user_id))
            .expect("user message rect should be recorded");
        let asst_rect_idle = ctx
            .data(|d| d.get_temp::<egui::Rect>(asst_id))
            .expect("assistant message rect should be recorded");
        let toolbar_idle = ctx
            .data(|d| d.get_temp::<Option<egui::Rect>>(bar_id))
            .flatten();
        assert!(
            toolbar_idle.is_none(),
            "hover toolbar should not render when pointer is away"
        );

        let hover_pos = user_rect_idle.center();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(hover_pos)],
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::TopBottomPanel::top("test_topbar")
                    .exact_height(48.0)
                    .show_separator_line(false)
                    .show(ctx, |ui| {
                        sidebar::render_topbar(ctx, ui, &mut state, &backend, &p);
                    });
                egui::CentralPanel::default().show(ctx, |ui| {
                    chat::render_chat_column(ctx, ui, &mut state, &backend, &p);
                });
            });
        }

        let user_rect_hover = ctx
            .data(|d| d.get_temp::<egui::Rect>(user_id))
            .expect("user message rect should stay recorded on hover");
        let asst_rect_hover = ctx
            .data(|d| d.get_temp::<egui::Rect>(asst_id))
            .expect("assistant message rect should stay recorded on hover");
        let toolbar_hover = ctx
            .data(|d| d.get_temp::<Option<egui::Rect>>(bar_id))
            .flatten();

        assert!(
            (user_rect_hover.top() - user_rect_idle.top()).abs() < 0.5,
            "user bubble top shifted on hover: idle={} vs hover={}",
            user_rect_idle.top(),
            user_rect_hover.top()
        );
        assert!(
            (user_rect_hover.height() - user_rect_idle.height()).abs() < 0.5,
            "user bubble height shifted on hover: idle={} vs hover={}",
            user_rect_idle.height(),
            user_rect_hover.height()
        );
        assert!(
            (asst_rect_hover.top() - asst_rect_idle.top()).abs() < 0.5,
            "assistant message top shifted when user bubble hovered: idle={} vs hover={}",
            asst_rect_idle.top(),
            asst_rect_hover.top()
        );
        assert!(
            toolbar_hover.is_some_and(|r| r.width() > 40.0 && r.height() > 12.0),
            "floating action pill should render on hover, got {toolbar_hover:?}"
        );
    }

    #[test]
    fn bento_control_hub_renders_cleanly_across_viewports_and_themes() {
        let viewports = [(960.0_f32, 640.0_f32), (1280.0, 800.0), (1560.0, 960.0)];
        let themes = [
            "cinder_forge",
            "singularity_obsidian",
            "nordic_slate",
            "paper_light",
        ];

        for &(w, h) in &viewports {
            for &theme in &themes {
                let (ctx, mut state, backend, p, _cleanup) =
                    setup_headless(demo::DemoPreset::Hub, theme);
                state.open_settings_hub();
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
                let mut last_shapes = 0usize;
                for _ in 0..2 {
                    let raw = egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    };
                    let out = ctx.run(raw, |ctx| {
                        egui::TopBottomPanel::top("test_topbar")
                            .exact_height(48.0)
                            .show_separator_line(false)
                            .show(ctx, |ui| {
                                sidebar::render_topbar(ctx, ui, &mut state, &backend, &p);
                            });
                        egui::CentralPanel::default().show(ctx, |ui| {
                            settings::render_settings_content(
                                ctx,
                                ui,
                                &mut state,
                                &backend,
                                &p,
                            );
                        });
                    });
                    last_shapes = out.shapes.len();
                }
                assert!(
                    last_shapes > 10,
                    "hub produced unexpectedly few shapes ({last_shapes}) at {w}x{h} on {theme}"
                );
            }
        }
    }

    #[test]
    fn composer_stays_compact_across_widths() {
        for &(w, h) in &[(960.0_f32, 640.0_f32), (1280.0, 800.0)] {
            let (ctx, mut state, backend, p, _cleanup) =
                setup_headless(demo::DemoPreset::Chat, "cinder_forge");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        chat::render_chat_column(ctx, ui, &mut state, &backend, &p);
                    });
                });
            }
            let rect = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test_composer_rect")))
                .expect("composer rect should be recorded");
            assert!(
                rect.width() >= 300.0,
                "composer collapsed horizontally at {w}x{h}: {rect:?}"
            );
            assert!(
                (55.0..=220.0).contains(&rect.height()),
                "composer height out of compact bounds at {w}x{h}: {rect:?}"
            );
        }
    }
}
