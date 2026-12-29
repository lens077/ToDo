pub mod auth;
pub mod ops;
pub mod reading;

use reading::ReadingState;
mod preferences;
pub mod sync;
mod sync_watch;
pub mod uri;
mod watch;
mod workspace;

use serde::Serialize;
use std::{
    fmt::Display,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, State};
#[cfg(desktop)]
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use todo_core::{
    AiRecord, AiStore, Capture, ColumnSetupOptions, ColumnSetupPreview, ColumnSetupSelection,
    DesktopBackend, DesktopIntent, ProjectSnapshot, TriageResult,
};
use watch::{TargetFileWatcher, WatchSignal};

struct AppState {
    ops: ops::DesktopOps,
    watcher: Mutex<Option<TargetFileWatcher>>,
    /// Watches the AI feed store so the AI view refreshes when the CLI writes.
    /// Independent of the project watcher: the store is global.
    ai_watcher: Mutex<Option<TargetFileWatcher>>,
    status: Mutex<DesktopStatus>,
    /// `None` when the home directory is unavailable; the desktop then simply
    /// forgets the project between launches.
    preferences_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DesktopStatus {
    pub startup_ms: Option<u64>,
    pub shortcut_status: ShortcutStatus,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ShortcutStatus {
    Pending,
    Registered,
    Error { message: String },
}

#[derive(Debug, Serialize)]
pub struct CaptureAppendResponse {
    pub capture: Capture,
    pub captures: Vec<Capture>,
}

#[derive(Debug, Serialize)]
pub struct CaptureTriageResponse {
    pub result: TriageResult,
    pub snapshot: CommandValue<ProjectSnapshot>,
    pub captures: CommandValue<Vec<Capture>>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CommandValue<T> {
    Available { value: T },
    Unavailable { message: String },
}

impl<T> CommandValue<T> {
    pub fn from_result<E: Display>(result: Result<T, E>) -> Self {
        match result {
            Ok(value) => Self::Available { value },
            Err(error) => Self::Unavailable {
                message: error.to_string(),
            },
        }
    }
}

#[tauri::command]
fn open_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<ProjectSnapshot, String> {
    let snapshot = state.ops.open_project(&path)?;
    let project = PathBuf::from(&snapshot.project_path);
    start_watcher(&app, &state, project.clone())?;
    preferences::remember_project(state.preferences_path.as_deref(), &project);
    Ok(snapshot)
}

/// Explicit creation of TODO.md in a chosen directory (onboarding-spec §3.1):
/// the desktop never creates files silently — the user picks the directory in
/// the dialog and presses the button that says what will be written. Template
/// must stay identical to `todo init`'s (crates/todo-cli/src/main.rs).
const TODO_MD_TEMPLATE: &str = "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n  - {id: doing, name: Doing}\n  - {id: done, name: Done, type: done}\n---\n\n# Project tasks\n\n## Todo\n\n## Doing\n\n## Done\n";

#[tauri::command]
fn create_todo_md(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    dir: String,
) -> Result<ProjectSnapshot, String> {
    let todo = PathBuf::from(&dir).join("TODO.md");
    if todo.exists() {
        return Err(
            "该目录已有 TODO.md：直接选择这个项目即可；要接管现有清单请用 `todo init --adopt`。"
                .into(),
        );
    }
    std::fs::write(&todo, TODO_MD_TEMPLATE)
        .map_err(|error| format!("TODO.md 无法创建：{error}"))?;
    let snapshot = state.ops.open_project(&dir)?;
    let project = PathBuf::from(&snapshot.project_path);
    start_watcher(&app, &state, project.clone())?;
    preferences::remember_project(state.preferences_path.as_deref(), &project);
    Ok(snapshot)
}

/// Android 选择项目目录：SAF 选目录，复制到应用私有目录后返回真实路径。
/// 副本导入是决策⑧的约定：编辑落在副本，不回写手机原目录。
#[cfg(target_os = "android")]
#[tauri::command]
async fn android_pick_project_dir() -> Result<Option<String>, String> {
    Ok(crate::uri::pick_project_directory(false, "")
        .await?
        .map(|project| project.path))
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn android_pick_project_dir() -> Result<Option<String>, String> {
    Err("目录导入只在 Android 上可用".to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn android_open_project_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<ProjectSnapshot>, String> {
    let Some(project) = crate::uri::pick_project_directory(false, "").await? else {
        return Ok(None);
    };
    let snapshot = state.ops.open_project(&project.path)?;
    let path = PathBuf::from(&snapshot.project_path);
    start_watcher(&app, &state, path.clone())?;
    preferences::remember_project(state.preferences_path.as_deref(), &path);
    Ok(Some(snapshot))
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn android_open_project_dir(
    _app: tauri::AppHandle,
    _state: State<'_, AppState>,
) -> Result<Option<ProjectSnapshot>, String> {
    Err("目录导入只在 Android 上可用".to_string())
}

/// Android 创建项目：先在用户所选目录写 TODO.md（显式点击才执行），再复制
/// 为应用内副本打开。这样「创建」这条承诺仍落在用户选的目录，同时后续读写
/// 走真实路径。
#[cfg(target_os = "android")]
#[tauri::command]
async fn android_create_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<ProjectSnapshot>, String> {
    let Some(project) = crate::uri::pick_project_directory(true, TODO_MD_TEMPLATE).await? else {
        return Ok(None);
    };
    let snapshot = state.ops.open_project(&project.path)?;
    let path = PathBuf::from(&snapshot.project_path);
    start_watcher(&app, &state, path.clone())?;
    preferences::remember_project(state.preferences_path.as_deref(), &path);
    Ok(Some(snapshot))
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn android_create_project(
    _app: tauri::AppHandle,
    _state: State<'_, AppState>,
) -> Result<Option<ProjectSnapshot>, String> {
    Err("目录导入只在 Android 上可用".to_string())
}

/// Reopens the project from the previous launch, if it is still a task file.
///
/// Failure is deliberately silent: a moved repository or a file that no longer
/// parses must not block startup. The user sees the ordinary "choose a project"
/// state and can pick again; the stale entry is replaced on the next open.
fn reopen_last_project(app: &tauri::AppHandle, state: &State<'_, AppState>) {
    let Some(path) = state.preferences_path.as_deref() else {
        return;
    };
    let Some(last) = preferences::read(path).last_project else {
        return;
    };
    let Some(last) = last.to_str() else { return };
    match state.ops.open_project(last) {
        Ok(snapshot) => {
            let _ = start_watcher(app, state, PathBuf::from(&snapshot.project_path));
        }
        #[cfg(debug_assertions)]
        Err(error) => eprintln!("last project {last} not reopened: {error}"),
        #[cfg(not(debug_assertions))]
        Err(_) => {}
    }
}

/// Opens a registered project by its stable registry ID. The path comes from
/// the workspace registry, so a moved project must be re-linked first (the
/// registry reports `missing` and the UI offers re-linking).
#[tauri::command]
fn workspace_open_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_state: State<'_, workspace::WorkspaceState>,
    project_id: String,
) -> Result<ProjectSnapshot, String> {
    let store = workspace_state
        .store
        .clone()
        .ok_or_else(|| "工作空间注册表不可用：无法确定用户主目录".to_string())?;
    let connection = store.list_projects().map_err(|error| error.to_string())?;
    let project = connection
        .into_iter()
        .find(|project| project.id == project_id)
        .ok_or_else(|| format!("注册项目不存在: {project_id}"))?;
    if project.path_status != "reachable" {
        return Err(format!(
            "项目目录不可达：{}。请重新关联目录。",
            project.root_path
        ));
    }
    let snapshot = state.ops.open_project(&project.root_path)?;
    let project_path = PathBuf::from(&snapshot.project_path);
    start_watcher(&app, &state, project_path.clone())?;
    preferences::remember_project(state.preferences_path.as_deref(), &project_path);
    let _ = store.touch_project(&project_id);
    Ok(snapshot)
}

#[tauri::command]
fn snapshot(state: State<'_, AppState>) -> Result<ProjectSnapshot, String> {
    state.ops.snapshot()
}

#[tauri::command]
fn contract_check(state: State<'_, AppState>) -> Result<todo_core::ContractCheckReport, String> {
    state.ops.contract_check()
}

#[tauri::command]
fn mutate(state: State<'_, AppState>, intent: DesktopIntent) -> Result<ProjectSnapshot, String> {
    state.ops.mutate(intent)
}

#[tauri::command]
fn project_snapshot(
    state: State<'_, AppState>,
    source_path: Option<String>,
    loose_sources: Option<Vec<String>>,
) -> Result<ProjectSnapshot, String> {
    state
        .ops
        .project_snapshot_loose(source_path.as_deref(), &loose_sources.unwrap_or_default())
}

#[tauri::command]
fn project_mutate(
    state: State<'_, AppState>,
    source_path: Option<String>,
    intent: DesktopIntent,
    project_path: Option<String>,
) -> Result<ProjectSnapshot, String> {
    state
        .ops
        .project_mutate_for(source_path.as_deref(), intent, project_path.as_deref())
}

#[tauri::command]
fn preview_adopt(
    state: State<'_, AppState>,
    source_path: String,
    loose: Option<bool>,
) -> Result<todo_core::AdoptionPreview, String> {
    state
        .ops
        .preview_adopt_with(&source_path, loose.unwrap_or(false))
}

#[tauri::command]
fn apply_adopt(
    state: State<'_, AppState>,
    source_path: String,
    base_hash: String,
    project_path: Option<String>,
    loose: Option<bool>,
) -> Result<ProjectSnapshot, String> {
    state.ops.apply_adopt_for(
        &source_path,
        &base_hash,
        project_path.as_deref(),
        loose.unwrap_or(false),
    )
}

#[tauri::command]
fn column_setup_options(
    state: State<'_, AppState>,
    source_path: String,
    expected_project_path: String,
) -> Result<ColumnSetupOptions, String> {
    state
        .ops
        .column_setup_options(&source_path, &expected_project_path)
}

#[tauri::command]
fn preview_columns(
    state: State<'_, AppState>,
    source_path: String,
    selection: ColumnSetupSelection,
    expected_project_path: String,
) -> Result<ColumnSetupPreview, String> {
    state
        .ops
        .preview_columns(&source_path, &selection, &expected_project_path)
}

#[tauri::command]
fn apply_columns(
    state: State<'_, AppState>,
    source_path: String,
    base_hash: String,
    selection: ColumnSetupSelection,
    expected_project_path: String,
) -> Result<ProjectSnapshot, String> {
    state
        .ops
        .apply_columns(&source_path, &base_hash, &selection, &expected_project_path)
}

#[tauri::command]
// 随记分拣面板与全局速记的数据源已切到阅读库随记（kind='note'，A′ 收件箱）；
// Capture 形状不变，前端桥无需改动。
fn capture_list(state: State<'_, ReadingState>) -> Result<Vec<Capture>, String> {
    reading::capture_notes(&state)
}

#[tauri::command]
fn capture_append(
    state: State<'_, ReadingState>,
    text: String,
) -> Result<CaptureAppendResponse, String> {
    let (capture, captures) = reading::capture_append_note(&state, &text)?;
    Ok(CaptureAppendResponse { capture, captures })
}

#[tauri::command]
fn capture_delete(state: State<'_, ReadingState>, id: String) -> Result<Vec<Capture>, String> {
    reading::capture_delete_note(&state, &id)
}

#[tauri::command]
fn capture_triage(
    reading: State<'_, ReadingState>,
    app: State<'_, AppState>,
    id: String,
    column: Option<String>,
    source_path: Option<String>,
    project_path: Option<String>,
) -> Result<CaptureTriageResponse, String> {
    let text = reading::capture_note_text(&reading, &id)?;
    let result = app.ops.triage_note_for(
        &text,
        column.as_deref(),
        source_path.as_deref(),
        project_path.as_deref(),
    )?;
    // 原话留档（设计稿 §6）：分拣面板据此隐藏，收件箱仍可见。
    let _ = reading::mark_note_triaged(&reading, &id, column.as_deref().unwrap_or("已分拣"));
    Ok(CaptureTriageResponse {
        result,
        snapshot: app.ops.snapshot_value(),
        captures: CommandValue::from_result(reading::capture_notes(&reading)),
    })
}

#[derive(Debug, Serialize)]
pub struct InboxMigrationReport {
    pub migrated: usize,
    pub archived_to: String,
}

/// inbox.md 一次性迁移：随记事实源并入阅读库（设计稿 §2），原文件改名留档。
#[tauri::command]
fn capture_migrate_inbox(state: State<'_, ReadingState>) -> Result<InboxMigrationReport, String> {
    let (migrated, archived_to) = reading::migrate_capture_inbox(&state)?;
    Ok(InboxMigrationReport {
        migrated,
        archived_to,
    })
}

#[tauri::command]
fn scan_repository(
    state: State<'_, AppState>,
    markdown: bool,
    comments: bool,
    import_into: Option<String>,
    source_path: Option<String>,
) -> Result<ops::ScanPreview, String> {
    state.ops.scan_repository_source(
        markdown,
        comments,
        import_into.as_deref(),
        source_path.as_deref(),
    )
}

#[tauri::command]
fn apply_rewrite(
    state: State<'_, AppState>,
    proposed: String,
    base_hash: String,
    op: String,
    source_path: Option<String>,
    project_path: Option<String>,
) -> Result<ProjectSnapshot, String> {
    state.ops.apply_rewrite_for(
        &proposed,
        &base_hash,
        &op,
        source_path.as_deref(),
        project_path.as_deref(),
    )
}

#[tauri::command]
fn history_list(
    state: State<'_, AppState>,
    source_path: Option<String>,
) -> Result<Vec<todo_core::HistoryEntry>, String> {
    state.ops.history_list_source(source_path.as_deref())
}

#[tauri::command]
fn history_preview(
    state: State<'_, AppState>,
    version: u64,
    source_path: Option<String>,
) -> Result<ops::ProposedRewrite, String> {
    state
        .ops
        .history_preview_source(version, source_path.as_deref())
}

#[tauri::command]
fn alignment_prompt(state: State<'_, AppState>) -> String {
    state.ops.alignment_prompt()
}

#[tauri::command]
fn alignment_review(
    state: State<'_, AppState>,
    raw: String,
    source_path: Option<String>,
) -> Result<todo_core::AlignmentReview, String> {
    state
        .ops
        .alignment_review_source(&raw, source_path.as_deref())
}

#[tauri::command]
fn ai_list(
    state: State<'_, AppState>,
    workspace: Option<String>,
) -> Result<ops::AiListResponse, String> {
    state.ops.ai_list(workspace.as_deref())
}

#[tauri::command]
fn ai_ack(
    state: State<'_, AppState>,
    source: String,
    session: String,
    confirm_digest: Option<String>,
) -> Result<AiRecord, String> {
    state
        .ops
        .ai_ack(&source, &session, confirm_digest.as_deref())
}

#[tauri::command]
fn ai_remove(
    state: State<'_, AppState>,
    source: String,
    session: String,
) -> Result<AiRecord, String> {
    state.ops.ai_remove(&source, &session)
}

#[tauri::command]
fn ai_link(
    state: State<'_, AppState>,
    source: String,
    session: String,
    task_id: String,
) -> Result<AiRecord, String> {
    state.ops.ai_link(&source, &session, &task_id)
}

#[tauri::command]
fn ai_to_task(
    state: State<'_, AppState>,
    source: String,
    session: String,
    column: Option<String>,
    source_path: Option<String>,
    project_path: Option<String>,
) -> Result<ops::AiToTaskResponse, String> {
    state.ops.ai_to_task(
        &source,
        &session,
        column.as_deref(),
        source_path.as_deref(),
        project_path.as_deref(),
    )
}

/// Opens an `http`/`https` URL in the system browser.
///
/// Only web URLs are accepted: the AI feed contract restricts `open_url` to
/// those, and a `file:` or custom scheme handed to the OS opener would run
/// whatever is registered for it.
///
/// Android 没有可 spawn 的 `open`/`xdg-open`（此前落到 `xdg-open` 直接报
/// 「无法打开浏览器」，真机上「在浏览器打开」点了没反应），走 opener 插件的
/// ACTION_VIEW Intent——与 auth 登录回跳同一套 [`crate::auth::open_browser`]。
#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    parse_web_url(&url)?;
    crate::auth::open_browser(&app, &url)
}

/// Opens a file the reader exported (「另存为 HTML / Markdown」) with the OS
/// default app, so the saved article can be checked immediately.
///
/// The path arrives from the renderer, so it is restricted the same way
/// [`open_external`] restricts URLs: only the two extensions `export_article`
/// writes, only existing regular files. That way a page cannot use this to
/// launch arbitrary payloads via whatever handler is registered for them.
/// Windows goes through `explorer` rather than `cmd start`: the save
/// directory is user-chosen, and cmd would interpret shell metacharacters in
/// it. `explorer` may exit non-zero on success, so only the spawn is checked.
#[tauri::command]
fn open_exported_file(path: String) -> Result<(), String> {
    let file_path = std::path::PathBuf::from(&path);
    let extension = file_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    if !matches!(extension.as_deref(), Some("html" | "md")) {
        return Err("只能打开另存为导出的 .html / .md 文件".into());
    }
    let meta = std::fs::metadata(&file_path).map_err(|error| format!("文件不存在：{error}"))?;
    if !meta.is_file() {
        return Err("路径不是文件".into());
    }
    let mut command = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg(&file_path);
        command
    } else if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("explorer");
        command.arg(&file_path);
        command
    } else {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(&file_path);
        command
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开文件：{error}"))
}

/// Reveals a reader-export wrapper directory (「打开目录」) in the system file
/// manager. Restricted to existing directories — same reasoning as
/// [`open_exported_file`]: the path arrives from the renderer. `explorer` may
/// exit non-zero on success, so only the spawn is checked.
#[tauri::command]
fn open_exported_dir(path: String) -> Result<(), String> {
    let dir_path = std::path::PathBuf::from(&path);
    let meta = std::fs::metadata(&dir_path).map_err(|error| format!("目录不存在：{error}"))?;
    if !meta.is_dir() {
        return Err("路径不是目录".into());
    }
    let mut command = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg(&dir_path);
        command
    } else if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("explorer");
        command.arg(&dir_path);
        command
    } else {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(&dir_path);
        command
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开目录：{error}"))
}

/// The label of the one window 「复用同一窗口」 keeps for the agent host.
///
/// It is not in `capabilities/default.json`, so a page loaded into it gets no
/// IPC permission: with an external URL the runtime resolves commands against
/// the remote origin, and no capability grants that origin anything.
const SESSION_WINDOW_LABEL: &str = "dsh-session";

/// Opens a session link in ToDo's own `dsh-session` window.
///
/// The window is created on first use and navigated on every later call, so
/// switching sessions never adds a tab. The URL rules are those of
/// [`open_external`]: web URLs only.
#[tauri::command]
fn open_session_window(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let target = parse_web_url(&url)?;
    if let Some(window) = app.get_webview_window(SESSION_WINDOW_LABEL) {
        window.navigate(target).map_err(|error| error.to_string())?;
        // `unminimize` is a desktop-only window API; on mobile the window is
        // always foregrounded by the system when opened.
        #[cfg(desktop)]
        if window.is_minimized().unwrap_or(false) {
            window.unminimize().map_err(|error| error.to_string())?;
        }
        window.show().map_err(|error| error.to_string())?;
        window.set_focus().map_err(|error| error.to_string())?;
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(
        &app,
        SESSION_WINDOW_LABEL,
        tauri::WebviewUrl::External(target),
    )
    .title("DSH 会话")
    .inner_size(1280.0, 860.0)
    .build()
    .map(|_| ())
    .map_err(|error| format!("无法打开会话窗口：{error}"))
}

/// Accepts only absolute `http`/`https` URLs with a host.
fn parse_web_url(url: &str) -> Result<tauri::Url, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("只能打开 http/https 链接".into());
    }
    let parsed = tauri::Url::parse(url).map_err(|error| format!("链接无效：{error}"))?;
    if parsed.host_str().is_none() {
        return Err("链接缺少主机名".into());
    }
    Ok(parsed)
}

/// Windows `start` 的命令行：整条原样交给 `cmd /C`，URL 加引号，`"` 转义
/// 成 `%22`。单独抽出来是为了能在家/CI 上断言 `&` 没有被拆开。
#[cfg(any(target_os = "windows", test))]
fn windows_start_command_line(url: &str) -> String {
    format!("/C start \"\" \"{}\"", url.replace('"', "%22"))
}

pub(crate) fn open_web_url(url: &str) -> Result<(), String> {
    parse_web_url(url)?;
    // Windows 上 `cmd /C start` 会重新解析命令行：URL 里的 `&` 被当成命令
    // 分隔符，回跳只剩 `?client=loopback`（port/state 丢失），服务端于是报
    // `bad_client: loopback 端口不合法`。这里用 raw_arg 原样送整条命令行，
    // 并给 URL 加引号；`"` 先转义成 %22，避免破坏引号配对。
    #[cfg(target_os = "windows")]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("cmd");
        command.raw_arg(windows_start_command_line(url));
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开浏览器：{error}"))
}

fn intelligence_root(path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_file() {
        path.parent().map(Path::to_path_buf).unwrap_or(path)
    } else {
        path
    }
}

#[tauri::command]
fn intelligence_audit(
    project_path: String,
    full: bool,
) -> Result<todo_core::AuditExecution, String> {
    let store = todo_core::IntelligenceStore::global().map_err(|error| error.to_string())?;
    let context = todo_core::AuditContext::for_root(intelligence_root(&project_path))
        .with_scope(if full {
            todo_core::AuditScope::Full
        } else {
            todo_core::AuditScope::Incremental
        })
        .with_trigger(todo_core::AuditTrigger::Manual);
    todo_core::run_audit_context(&store, &context).map_err(|error| error.to_string())
}

#[tauri::command]
fn intelligence_history(
    project_path: String,
    limit: u32,
) -> Result<Vec<todo_core::AuditRunSummary>, String> {
    let store = todo_core::IntelligenceStore::global().map_err(|error| error.to_string())?;
    store.open().map_err(|error| error.to_string())?;
    let project = todo_core::IntelligenceProject::discover(&intelligence_root(&project_path))
        .map_err(|error| error.to_string())?;
    todo_core::list_audit_runs(&store, &project.project_key, limit)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn intelligence_show(run_id: String) -> Result<Option<todo_core::AuditRunDetail>, String> {
    let store = todo_core::IntelligenceStore::global().map_err(|error| error.to_string())?;
    store.open().map_err(|error| error.to_string())?;
    todo_core::get_audit_run(&store, &run_id).map_err(|error| error.to_string())
}

#[tauri::command]
fn intelligence_findings(
    project_path: String,
    status: Option<String>,
) -> Result<Vec<todo_core::AuditFinding>, String> {
    let store = todo_core::IntelligenceStore::global().map_err(|error| error.to_string())?;
    store.open().map_err(|error| error.to_string())?;
    let project = todo_core::IntelligenceProject::discover(&intelligence_root(&project_path))
        .map_err(|error| error.to_string())?;
    todo_core::list_findings(&store, &project.project_key, status.as_deref(), 500)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn intelligence_standards(project_path: String) -> Result<todo_core::StandardsBundle, String> {
    let profile = todo_core::load_profile(&intelligence_root(&project_path))
        .map_err(|error| error.to_string())?;
    todo_core::build_standards_bundle(&profile).map_err(|error| error.to_string())
}

#[tauri::command]
fn intelligence_roadmap(project_path: String) -> Result<Option<todo_core::Roadmap>, String> {
    todo_core::load_roadmap(&intelligence_root(&project_path)).map_err(|error| error.to_string())
}

#[tauri::command]
fn intelligence_model(project_path: String) -> Result<Option<todo_core::ModelGraph>, String> {
    let store = todo_core::IntelligenceStore::global().map_err(|error| error.to_string())?;
    store.open().map_err(|error| error.to_string())?;
    let project = todo_core::IntelligenceProject::discover(&intelligence_root(&project_path))
        .map_err(|error| error.to_string())?;
    todo_core::load_model(&store, &project.project_key).map_err(|error| error.to_string())
}

#[tauri::command]
fn desktop_status(state: State<'_, AppState>) -> Result<DesktopStatus, String> {
    let status = state
        .status
        .lock()
        .map(|status| status.clone())
        .map_err(|_| "desktop status lock is poisoned".to_string())?;
    #[cfg(debug_assertions)]
    eprintln!(
        "desktop_status startup_ms={:?} shortcut_status={:?}",
        status.startup_ms, status.shortcut_status
    );
    Ok(status)
}

/// Shows the desktop quick-capture window. Only reachable through the
/// global-shortcut handler, which is desktop-only.
#[cfg(desktop)]
fn show_capture_window(app: &tauri::AppHandle) -> Result<u64, String> {
    let started = Instant::now();
    let window = app
        .get_webview_window("capture")
        .ok_or_else(|| "capture window is unavailable".to_string())?;
    window.show().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())?;
    Ok(started.elapsed().as_micros().min(u64::MAX as u128) as u64)
}

fn start_watcher(
    app: &tauri::AppHandle,
    state: &State<'_, AppState>,
    path: PathBuf,
) -> Result<(), String> {
    let backend = state.ops.backend.clone();
    let handle = app.clone();
    let watcher =
        TargetFileWatcher::spawn(
            path,
            Duration::from_millis(100),
            move |signal| match signal {
                WatchSignal::Reload => match backend
                    .lock()
                    .map_err(|_| "desktop backend lock is poisoned".to_string())
                    .and_then(|backend| backend.snapshot().map_err(|error| error.to_string()))
                {
                    Ok(snapshot) => {
                        let _ = handle.emit("desktop://snapshot-changed", snapshot);
                    }
                    Err(error) => {
                        let _ = handle.emit("desktop://snapshot-error", error);
                    }
                },
                WatchSignal::Error(error) => {
                    let _ = handle.emit(
                        "desktop://snapshot-error",
                        format!("TODO.md watcher error: {error}"),
                    );
                }
            },
        )
        .map_err(|error| format!("failed to watch TODO.md parent directory: {error}"))?;
    *state
        .watcher
        .lock()
        .map_err(|_| "desktop watcher lock is poisoned".to_string())? = Some(watcher);
    Ok(())
}

/// Watches the AI store's directory and tells the webview when it changes.
///
/// The directory may not exist before the first `todo ai upsert`; it is created
/// here so the watch can be registered now rather than polled for later. A
/// failure is reported once and the view then refreshes only on its own reads.
fn start_ai_watcher(app: &tauri::AppHandle, state: &State<'_, AppState>, store_path: &Path) {
    let Some(parent) = store_path.parent() else {
        return;
    };
    let Some(file_name) = store_path.file_name() else {
        return;
    };
    let watched = std::fs::create_dir_all(parent)
        .and_then(|_| std::fs::canonicalize(parent))
        .map(|parent| parent.join(file_name));
    let target = match watched {
        Ok(target) => target,
        Err(error) => {
            eprintln!(
                "AI store directory {} not watched: {error}",
                parent.display()
            );
            return;
        }
    };
    let handle = app.clone();
    let watcher =
        TargetFileWatcher::spawn(
            target,
            Duration::from_millis(150),
            move |signal| match signal {
                WatchSignal::Reload => {
                    let _ = handle.emit("desktop://ai-changed", ());
                }
                WatchSignal::Error(error) => eprintln!("AI store watcher error: {error}"),
            },
        );
    match watcher {
        Ok(watcher) => {
            if let Ok(mut slot) = state.ai_watcher.lock() {
                *slot = Some(watcher);
            }
        }
        Err(error) => eprintln!("AI store not watched: {error}"),
    }
}

fn status_after_setup(elapsed: Duration, shortcut_result: Result<(), String>) -> DesktopStatus {
    DesktopStatus {
        startup_ms: Some(elapsed.as_millis().min(u64::MAX as u128) as u64),
        shortcut_status: match shortcut_result {
            Ok(()) => ShortcutStatus::Registered,
            Err(message) => ShortcutStatus::Error { message },
        },
    }
}

/// First writable app-private directory on mobile: `$HOME` when the Android
/// runtime sets it, otherwise `TMPDIR` (the app cache dir set by
/// `ActivityThread`). Returns `None` only if neither resolves, matching the
/// desktop error path.
#[cfg(mobile)]
fn mobile_writable_dir() -> Option<PathBuf> {
    resolve_mobile_writable_dir(
        std::env::var_os("HOME").map(PathBuf::from),
        std::env::var_os("TMPDIR").map(PathBuf::from),
    )
}

/// Pure core of [`mobile_writable_dir`], so the precedence rules are testable on
/// any host. Only the mobile build calls it outside tests.
/// `$HOME` wins when it resolves to a directory; otherwise `$TMPDIR` is
/// used as-is (it need not exist — it is the app cache dir the runtime set).
#[cfg_attr(not(mobile), allow(dead_code))]
fn resolve_mobile_writable_dir(home: Option<PathBuf>, tmpdir: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(home) = home.filter(|path| path.is_dir()) {
        return Some(home);
    }
    tmpdir
}

/// Directory that should hold long-lived app data on mobile. `TMPDIR` points
/// at `…/cache`, a sibling of `…/files`; the system may clear the cache, so
/// prefer `files` and only fall back to the cache when it is missing.
#[cfg(mobile)]
pub(crate) fn mobile_data_dir() -> Option<PathBuf> {
    resolve_mobile_data_dir(
        std::env::var_os("TMPDIR").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// Pure core of [`mobile_data_dir`].
///
/// `files` is preferred over the cache because the system may clear the cache
/// between launches; `$HOME` is the last resort. This ordering is the whole point of
/// the fix (09809ff): picking the cache would lose the user's library on restart.
/// Only the mobile build calls it outside tests.
#[cfg_attr(not(mobile), allow(dead_code))]
fn resolve_mobile_data_dir(tmpdir: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(files) = tmpdir
        .as_ref()
        .and_then(|cache| cache.parent())
        .map(|parent| parent.join("files"))
        .filter(|files| files.is_dir())
    {
        return Some(files);
    }
    resolve_mobile_writable_dir(home, tmpdir)
}

/// 账号信息与设备密钥的落盘目录：与 `desktop.json` 同处 `~/.todo`，移动端
/// 是应用私有目录。取不到时退到临时目录——登录仍可用，只是重启后要重新登录。
fn auth_data_dir() -> PathBuf {
    if let Some(path) = preferences::default_path() {
        if let Some(parent) = path.parent() {
            return parent.to_path_buf();
        }
    }
    #[cfg(mobile)]
    if let Some(dir) = mobile_data_dir() {
        return dir.join(".todo");
    }
    std::env::temp_dir().join("virgo-auth")
}

/// Android 的 SAF 读取桥：`content://` 选中文档由 Kotlin 侧读成字节。
#[cfg(target_os = "android")]
fn uri_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("virgo-uri")
        .setup(|_app, api| {
            let handle = api.register_android_plugin("com.sumery.virgo", "UriPlugin")?;
            crate::uri::install(handle);
            Ok(())
        })
        .build()
}

/// Android 的 Keystore 桥：设备私钥由 Keystore 里的 AES 密钥加密后落盘。
/// 桌面端不注册这个插件（私钥直接进系统钥匙串）。
#[cfg(target_os = "android")]
fn keystore_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("virgo-keystore")
        .setup(|_app, api| {
            let handle = api.register_android_plugin("com.sumery.virgo", "KeystorePlugin")?;
            auth::install_keystore(handle);
            Ok(())
        })
        .build()
}

/// The AI feed store: `TODO_AI_STORE` overrides the global path, the same
/// convention the CLI uses so tests and the desktop can share a fixture.
fn runtime_ai_store(lock_timeout: Duration) -> Option<AiStore> {
    if let Some(path) = std::env::var_os("TODO_AI_STORE").filter(|value| !value.is_empty()) {
        return Some(AiStore::new(PathBuf::from(path), lock_timeout));
    }
    match AiStore::global(lock_timeout) {
        Ok(store) => Some(store),
        Err(error) => {
            eprintln!("AI feed store unavailable: {error}");
            None
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let started = Instant::now();
    // Android 沙箱里没有 `dirs::home_dir()`，工作空间注册表会因此不可用
    // （界面上表现为「工作空间注册表不可用：无法确定用户主目录」，项目选择
    // 与导入入口一并失效）。启动前把注册表目录指到应用私有目录。
    #[cfg(mobile)]
    if std::env::var_os("TODO_WORKSPACE_STORE").is_none() {
        if let Some(dir) = mobile_data_dir() {
            std::env::set_var("TODO_WORKSPACE_STORE", dir.join(".todo").join("workspace"));
        }
    }
    let ai_store = runtime_ai_store(Duration::from_secs(2));
    let ai_store_path = ai_store.as_ref().map(|store| store.path().to_path_buf());
    let mut ops = ops::DesktopOps::new(DesktopBackend::default());
    if let Some(store) = ai_store {
        ops = ops.with_ai_store(store);
    }
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init());
    // Android 的 Keystore 桥只在移动端注册；桌面端私钥进系统钥匙串。
    #[cfg(target_os = "android")]
    let builder = builder.plugin(keystore_plugin()).plugin(uri_plugin());
    // The global-shortcut plugin is desktop-only; on mobile it compiles to an
    // empty stub with none of these types exported.
    #[cfg(desktop)]
    let builder = builder.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, _shortcut, event| {
                if event.state() == ShortcutState::Pressed {
                    match show_capture_window(app) {
                        #[cfg(debug_assertions)]
                        Ok(elapsed_us) => {
                            eprintln!("capture_shortcut_dispatch_us={elapsed_us}");
                        }
                        #[cfg(not(debug_assertions))]
                        Ok(_) => {}
                        Err(error) => {
                            let _ = app.emit("desktop://shortcut-error", error);
                        }
                    }
                }
            })
            .build(),
    );
    builder
        .manage(reading::ReadingState {
            store: reading::runtime_reading_store(),
        })
        .manage(workspace::WorkspaceState {
            store: workspace::runtime_workspace_store(),
        })
        .manage(sync_watch::SyncWatchState::default())
        .manage(auth::AuthState::new(&auth_data_dir()))
        .manage(AppState {
            ops,
            watcher: Mutex::new(None),
            ai_watcher: Mutex::new(None),
            status: Mutex::new(DesktopStatus {
                startup_ms: None,
                shortcut_status: ShortcutStatus::Pending,
            }),
            preferences_path: preferences::default_path(),
        })
        .invoke_handler(tauri::generate_handler![
            auth::auth_status,
            auth::auth_sync_credentials,
            auth::auth_start_login,
            auth::auth_refresh,
            auth::auth_unbind,
            open_project,
            android_pick_project_dir,
            android_open_project_dir,
            android_create_project,
            create_todo_md,
            snapshot,
            mutate,
            project_snapshot,
            project_mutate,
            preview_adopt,
            apply_adopt,
            column_setup_options,
            preview_columns,
            apply_columns,
            capture_list,
            capture_append,
            capture_migrate_inbox,
            capture_delete,
            capture_triage,
            scan_repository,
            contract_check,
            apply_rewrite,
            intelligence_audit,
            intelligence_history,
            intelligence_show,
            intelligence_findings,
            intelligence_standards,
            intelligence_roadmap,
            intelligence_model,
            history_list,
            history_preview,
            alignment_prompt,
            alignment_review,
            ai_list,
            ai_ack,
            ai_remove,
            ai_link,
            ai_to_task,
            open_external,
            open_exported_file,
            open_exported_dir,
            open_session_window,
            desktop_status,
            reading::reading_list,
            reading::reading_sync_now,
            reading::reading_sync_cancel,
            reading::reading_quick_add,
            reading::reading_retry_parse,
            reading::reading_resume_pending,
            reading::reading_clipboard_text,
            sync_watch::reading_sync_watch_start,
            sync_watch::reading_sync_watch_stop,
            sync_watch::reading_sync_watch_status,
            reading::reading_import_browser,
            reading::reading_add,
            reading::reading_get,
            reading::reading_progress,
            reading::reading_set_read,
            reading::reading_remove,
            reading::reading_note_append,
            reading::reading_note_update,
            reading::reading_import_file,
            reading::reading_annotation_upsert,
            reading::reading_annotation_delete,
            reading::reading_update_context,
            reading::reading_refetch,
            reading::reading_expand_thread,
            reading::reading_resolve_wechat_link,
            reading::reading_take_share_open,
            reading::reading_link_project,
            reading::reading_unlink_project,
            reading::reading_link_task,
            reading::reading_unlink_task,
            reading::reading_export_reference,
            reading::reading_export_project_index,
            reading::reading_export_article,
            reading::reading_export_article_mobile,
            reading::reading_open_exported_mobile,
            workspace::workspace_list,
            workspace::workspace_create,
            workspace::workspace_rename,
            workspace::workspace_delete,
            workspace::workspace_add_project,
            workspace::workspace_remove_project,
            workspace::workspace_relink_project,
            workspace::workspace_delete_project,
            workspace::project_profile_get,
            workspace::project_profile_set,
            workspace::environment_get,
            workspace::environment_scan,
            workspace::environment_set_declared,
            workspace::knowledge_scan,
            workspace::knowledge_list,
            workspace::knowledge_confirm,
            workspace::knowledge_read,
            workspace::knowledge_search,
            workspace::knowledge_save,
            workspace::knowledge_save_frontmatter,
            workspace::knowledge_preview,
            workspace::knowledge_history,
            workspace::knowledge_history_diff,
            workspace::knowledge_restore,
            workspace::session_begin,
            workspace::session_finish,
            workspace::session_interrupt,
            workspace::session_list,
            workspace::session_resume,
            workspace::overview_summary,
            workspace_open_project
        ])
        .setup(move |app| {
            #[cfg(desktop)]
            let registration = {
                let shortcut = if cfg!(target_os = "macos") {
                    Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Space)
                } else {
                    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Space)
                };
                let registration = app.global_shortcut().register(shortcut).map_err(|error| {
                    // 冲突是最常见的失败原因（输入法、截图、其他常驻工具都会
                    // 抢 ⌘⇧Space / Ctrl+Shift+Space）；把原因透传给侧栏状态。
                    format!("全局快捷键 ⌘⇧Space 注册失败，可能已被其他应用占用：{error}")
                });
                if let Err(error) = &registration {
                    let _ = app.emit("desktop://shortcut-error", error.clone());
                }
                registration
            };
            #[cfg(mobile)]
            let registration: Result<(), String> = Err("全局快捷键仅在桌面端可用".to_string());
            let status = status_after_setup(started.elapsed(), registration);
            let startup_ms = status.startup_ms.unwrap_or_default();
            *app.state::<AppState>()
                .status
                .lock()
                .map_err(|_| std::io::Error::other("desktop status lock is poisoned"))? = status;
            #[cfg(debug_assertions)]
            {
                let path_resolver = app.path();
                if let Ok(data_dir) = path_resolver.app_data_dir() {
                    eprintln!("tauri-debug app_data_dir={}", data_dir.display());
                }
                if let Ok(cache_dir) = path_resolver.app_cache_dir() {
                    eprintln!("tauri-debug app_cache_dir={}", cache_dir.display());
                }
                if let Ok(local_data) = path_resolver.app_local_data_dir() {
                    eprintln!("tauri-debug app_local_data_dir={}", local_data.display());
                }
            }
            let handle = app.handle().clone();
            // Android：登录完成后浏览器回跳 `virgo://auth?ticket=`，这里接住
            // 并激活设备。桌面端走 loopback 监听，不经过这条链路。
            #[cfg(mobile)]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let deep_link_handle = handle.clone();
                app.deep_link().on_open_url(move |event| {
                    for url in event.urls() {
                        // 「在 Virgo 打开」分享入口（virgo://reading/open?url=…）
                        // 先于 auth 路由；非本入口的链接继续交给 auth 过滤。
                        if reading::handle_share_open(&deep_link_handle, url.as_str()) {
                            continue;
                        }
                        auth::handle_deep_link(&deep_link_handle, url.as_str());
                    }
                });
            }
            reopen_last_project(&handle, &app.state::<AppState>());
            if let Some(path) = &ai_store_path {
                start_ai_watcher(&handle, &app.state::<AppState>(), path);
            }
            // 重启后令牌不在内存里：由后台线程补签，设置页与抓图随即恢复。
            auth::spawn_refresh_loop(handle.clone());
            let _ = app.emit("desktop://ready", startup_ms);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("desktop runtime failed")
}

#[cfg(test)]
mod mobile_dir_tests {
    use super::*;

    /// `$HOME` wins when it exists; `$TMPDIR` is only a fallback.
    ///
    /// This is the 552f47a invariant: store resolution must never fail while a
    /// writable app-private directory exists, and it must not prefer the cache.
    #[test]
    fn home_wins_over_tmpdir_when_it_exists() {
        let home = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let resolved = resolve_mobile_writable_dir(
            Some(home.path().to_path_buf()),
            Some(tmp.path().to_path_buf()),
        );
        assert_eq!(resolved.as_deref(), Some(home.path()));
    }

    /// A `$HOME` that does not exist is skipped, not returned.
    #[test]
    fn a_missing_home_falls_through_to_tmpdir() {
        let tmp = tempfile::tempdir().unwrap();
        let resolved = resolve_mobile_writable_dir(
            Some(PathBuf::from("/nonexistent/home/for/tests")),
            Some(tmp.path().to_path_buf()),
        );
        assert_eq!(resolved.as_deref(), Some(tmp.path()));
    }

    /// With nothing resolvable the result is `None` — never a panic.
    #[test]
    fn no_environment_resolves_to_none() {
        assert!(resolve_mobile_writable_dir(None, None).is_none());
        assert!(resolve_mobile_data_dir(None, None).is_none());
    }

    /// `…/cache` resolves to its sibling `…/files` when that exists.
    ///
    /// This is the 09809ff ordering: the cache may be cleared between launches, so
    /// long-lived data must go to `files`.
    #[test]
    fn cache_prefers_the_sibling_files_directory() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let files = root.path().join("files");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&files).unwrap();

        let resolved = resolve_mobile_data_dir(Some(cache), None);
        assert_eq!(resolved.as_deref(), Some(files.as_path()));
    }

    /// When `files` is absent the cache itself is used rather than nothing.
    #[test]
    fn missing_files_falls_back_to_the_cache() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();

        let resolved = resolve_mobile_data_dir(Some(cache.clone()), None);
        assert_eq!(resolved.as_deref(), Some(cache.as_path()));
    }

    /// `$HOME` is the last resort when `$TMPDIR` yields no `files` sibling.
    #[test]
    fn home_is_the_last_resort() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let home = tempfile::tempdir().unwrap();

        let resolved = resolve_mobile_data_dir(Some(cache), Some(home.path().to_path_buf()));
        assert_eq!(resolved.as_deref(), Some(home.path()));
    }

    /// Resolution never panics for any combination of present/absent inputs.
    #[test]
    fn resolution_never_panics() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let cases = [
            (None, None),
            (Some(tmp.path().to_path_buf()), None),
            (None, Some(home.path().to_path_buf())),
            (
                Some(tmp.path().to_path_buf()),
                Some(home.path().to_path_buf()),
            ),
            (Some(PathBuf::from("")), Some(PathBuf::from(""))),
        ];
        for (tmpdir, home) in cases {
            let _ = resolve_mobile_writable_dir(home.clone(), tmpdir.clone());
            let _ = resolve_mobile_data_dir(tmpdir, home);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_webview_uses_html_drag_and_drop() {
        let config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let main = config
            .app
            .windows
            .iter()
            .find(|window| window.label == "main")
            .expect("main window must be configured");
        assert!(
            !main.drag_drop_enabled,
            "task cards use HTML drag-and-drop, not Tauri's native file-drop handler"
        );
    }

    #[test]
    fn only_web_urls_reach_the_system_opener() {
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "todo://x",
            "",
            "http://",
            "http://[::1",
        ] {
            assert!(open_web_url(url).is_err(), "{url:?} must be refused");
            assert!(parse_web_url(url).is_err(), "{url:?} must be refused");
        }
        let parsed = parse_web_url("http://127.0.0.1:3080/?session=s_8f2a").unwrap();
        assert_eq!(parsed.host_str(), Some("127.0.0.1"));
        assert_eq!(parsed.query(), Some("session=s_8f2a"));
    }

    #[test]
    fn windows_start_command_line_keeps_query_ampersands() {
        // cmd 会把未加引号的 `&` 当命令分隔符，导致回跳参数被截断。
        let line = windows_start_command_line(
            "https://virgo-auth.apikv.com/auth/login?client=loopback&port=50123&state=abc",
        );
        assert!(line.starts_with("/C start \"\" \""));
        assert!(
            line.contains("&port=50123&state=abc"),
            "query must stay intact: {line}"
        );
        let escaped = windows_start_command_line("https://h/?x=\"y\"");
        assert!(escaped.contains("%22"), "quotes must be escaped: {escaped}");
    }

    #[test]
    fn session_window_gets_no_ipc_capability() {
        // The session window shows a remote page. Keep it out of every
        // capability so that page can never invoke a command.
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let windows = capability["windows"].as_array().unwrap();
        assert!(
            !windows.iter().any(|window| window == SESSION_WINDOW_LABEL),
            "{SESSION_WINDOW_LABEL} must not be granted capabilities"
        );
        assert!(
            capability.get("remote").is_none(),
            "no remote origin may use the IPC"
        );
        let config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert!(
            !config.app.with_global_tauri,
            "withGlobalTauri would expose the IPC object to remote pages"
        );
    }

    #[test]
    fn setup_status_persists_success_and_error_details() {
        assert_eq!(
            status_after_setup(Duration::from_millis(37), Ok(())),
            DesktopStatus {
                startup_ms: Some(37),
                shortcut_status: ShortcutStatus::Registered,
            }
        );
        let failed = status_after_setup(
            Duration::from_millis(41),
            Err("shortcut already registered".into()),
        );
        assert_eq!(failed.startup_ms, Some(41));
        assert_eq!(
            failed.shortcut_status,
            ShortcutStatus::Error {
                message: "shortcut already registered".into()
            }
        );
        let serialized = serde_json::to_value(failed).unwrap();
        assert_eq!(serialized["startup_ms"], 41);
        assert_eq!(serialized["shortcut_status"]["status"], "error");
    }
}
