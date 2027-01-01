//! 阅读 commands: a thin layer over `todo_core::ReadingStore`.
//!
//! Fetching a page blocks on the network, so `reading_add` runs on the
//! blocking pool; every other call is a local SQLite read or write.

use crate::sync;
use crate::workspace::WorkspaceState;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager, State};
use todo_core::Capture;
use todo_core::{
    ReadingAnnotation, ReadingAnnotationInput, ReadingArticle, ReadingArticleDetail,
    ReadingExportFormat, ReadingNetworkRoute, ReadingNetworkSettings, ReadingStore, WechatLinkMeta,
};

/// `TODO_READING_STORE` overrides the global directory so tests and the
/// desktop can share a fixture, the same convention the AI feed uses.
///
/// `dirs::home_dir()` is `None` inside the Android sandbox, so on mobile we
/// fall back to the app-private data dir: saving a link needs no project or
/// user-chosen folder, it just lands in the app's own store.
pub fn runtime_reading_store() -> Option<ReadingStore> {
    if let Some(path) = std::env::var_os("TODO_READING_STORE").filter(|value| !value.is_empty()) {
        return Some(ReadingStore::new(std::path::PathBuf::from(path)));
    }
    match ReadingStore::global() {
        Ok(store) => Some(store),
        Err(error) => {
            #[cfg(mobile)]
            if let Some(dir) = crate::mobile_data_dir() {
                return Some(ReadingStore::new(dir.join(".todo").join("reading")));
            }
            eprintln!("reading store unavailable: {error}");
            None
        }
    }
}

pub struct ReadingState {
    pub store: Option<ReadingStore>,
}

impl ReadingState {
    fn store(&self) -> Result<ReadingStore, String> {
        self.store
            .clone()
            .ok_or_else(|| "阅读库不可用：无法确定用户主目录".to_string())
    }

    /// 带图片代理配置的 store：先用显式参数（测试与内部排障），没有则用
    /// 已登录 Pro 设备的令牌。都没有就与默认行为一致——直连失败才退回
    /// weserv，不会把请求转给第三方。
    fn store_with_proxy(
        &self,
        base: Option<String>,
        token: Option<String>,
        auth: &crate::auth::AuthState,
    ) -> Result<ReadingStore, String> {
        let store = self.store()?;
        let explicit = todo_core::ImageProxyConfig {
            base: base.unwrap_or_default(),
            token: token.unwrap_or_default(),
            ..Default::default()
        };
        let proxy = if explicit.is_enabled() {
            explicit
        } else {
            auth.proxy_config().unwrap_or_default()
        };
        Ok(if proxy.is_enabled() {
            store.with_image_proxy(proxy)
        } else {
            store
        })
    }
}

#[tauri::command]
pub fn reading_network_settings(
    state: State<'_, ReadingState>,
) -> Result<ReadingNetworkSettings, String> {
    Ok(state.store()?.network_settings())
}

#[tauri::command]
pub fn reading_save_network_settings(
    state: State<'_, ReadingState>,
    settings: ReadingNetworkSettings,
) -> Result<ReadingNetworkSettings, String> {
    state
        .store()?
        .save_network_settings(settings)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_list(state: State<'_, ReadingState>) -> Result<Vec<ReadingArticle>, String> {
    state.store()?.list().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_change_shelves(
    state: State<'_, ReadingState>,
    change: todo_core::ShelfChange,
) -> Result<Vec<todo_core::ReadingShelf>, String> {
    state
        .store()?
        .change_shelves(change)
        .map_err(|error| error.to_string())
}

/// How many pages are fetched and extracted at the same time. Batch imports
/// queue everything at once; this keeps the phone and the sites from being
/// hammered while every row already shows as「解析中」.
const MAX_PARSE_WORKERS: usize = 3;

static PARSE_GATE: OnceLock<(Mutex<usize>, Condvar)> = OnceLock::new();
// Cold-start deep links may arrive before the WebView knows whether this
// device is online. Persist first; let the first connectivity signal drain.
static PARSE_ENABLED: AtomicBool = AtomicBool::new(false);

fn native_connection_online() -> bool {
    #[cfg(target_os = "android")]
    {
        crate::uri::network_online()
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}
#[tauri::command]
pub async fn reading_network_online() -> bool {
    tauri::async_runtime::spawn_blocking(native_connection_online)
        .await
        .unwrap_or(false)
}

#[tauri::command]
pub fn reading_set_parse_enabled(enabled: bool) {
    PARSE_ENABLED.store(enabled, Ordering::Release);
}

static ACTIVE_PARSES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn parse_gate() -> &'static (Mutex<usize>, Condvar) {
    PARSE_GATE.get_or_init(|| (Mutex::new(0), Condvar::new()))
}

fn acquire_slot() {
    let (lock, cond) = parse_gate();
    let mut active = match lock.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    while *active >= MAX_PARSE_WORKERS {
        active = match cond.wait(active) {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
    }
    *active += 1;
}

fn release_slot() {
    let (lock, cond) = parse_gate();
    let mut active = match lock.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    *active = active.saturating_sub(1);
    cond.notify_one();
}

#[derive(Clone, Serialize)]
pub struct ParsedEvent {
    pub id: String,
    /// `pending`, `ok` or `failed`.
    pub status: &'static str,
    pub error: Option<String>,
}

/// Fetches the body off the UI thread and reports the outcome. The row is
/// already in the library, so a failure only flips its badge — the link stays.
fn spawn_parse(app: AppHandle, store: ReadingStore, id: String) {
    if !PARSE_ENABLED.load(Ordering::Acquire) {
        return;
    }
    let active = ACTIVE_PARSES.get_or_init(|| Mutex::new(HashSet::new()));
    if !active
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(id.clone())
    {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || {
        acquire_slot();
        if !PARSE_ENABLED.load(Ordering::Acquire) || !native_connection_online() {
            release_slot();
            active.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return;
        }
        // Restarted or queued records must not retain a stale proxy hint.
        let hint = if store.queued_route(&id).ok() == Some(ReadingNetworkRoute::Proxy) {
            "正在通过本机代理解析…"
        } else {
            ""
        };
        let _ = store.set_pending_parse_hint(&id, hint);
        let payload = match store.refetch_with_proxy_notice(&id, || {
            let hint = "直连超时，正在通过本机代理重试…";
            let _ = store.set_pending_parse_hint(&id, hint);
            let _ = app.emit(
                "reading://parsed",
                ParsedEvent {
                    id: id.clone(),
                    status: "pending",
                    error: None,
                },
            );
        }) {
            Ok(_) => ParsedEvent {
                id: id.clone(),
                status: "ok",
                error: None,
            },
            Err(_) if !PARSE_ENABLED.load(Ordering::Acquire) || !native_connection_online() => {
                ParsedEvent {
                    id: id.clone(),
                    status: "pending",
                    error: None,
                }
            }
            Err(error) => {
                let message = error.to_string();
                eprintln!("reading parse failed: {id}: {message}");
                let _ = store.mark_failed(&id, &message);
                ParsedEvent {
                    id: id.clone(),
                    status: "failed",
                    error: Some(message),
                }
            }
        };
        release_slot();
        active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&id);
        let _ = app.emit("reading://parsed", payload);
    });
}

/// 「在 Virgo 打开」分享入口的待处理载荷：Rust 已把文章入列，这篇挂在这里等
/// 前端取走并直接打开。冷启动时深链事件可能先于前端监听器到达（Tauri 事件
/// 不缓存），所以除了广播事件还要留一个可查询的槽。
#[derive(Clone, Serialize)]
pub struct ShareOpenPayload {
    pub id: Option<String>,
    pub url: String,
    pub error: Option<String>,
}

static PENDING_SHARE_OPEN: OnceLock<Mutex<Option<ShareOpenPayload>>> = OnceLock::new();

/// 分享深链的两个入口（决策⑨后的账号级分享）：
/// `virgo://reading/open?url=…` → 入列并直接打开这篇；
/// `virgo://reading/save?url=…` → 仅入列（保存到 Virgo，列表里随后可见）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareAction {
    Open,
    Save,
}

/// 解析分享深链，返回动作与目标链接；不是本入口的深链返回 None。
/// （纯函数，单测直接喂样例。）
fn share_deep_link(url: &str) -> Option<(ShareAction, String)> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if parsed.host_str() != Some("reading") {
        return None;
    }
    let action = match parsed.path() {
        "/open" => ShareAction::Open,
        "/save" => ShareAction::Save,
        _ => return None,
    };
    let target = parsed
        .query_pairs()
        .find(|(key, _)| key == "url")
        .map(|(_, value)| value.into_owned())?;
    Some((action, target))
}

/// ShareReceiverActivity 的两个分享入口（virgo://reading/open|save?url=…）：
/// 链接秒回入列（同链去重）+ 后台解析——保存与打开共用同一条本地管线，
/// 推送到 todo-sync 由已登录的自动对账接管，Kotlin 端不再直连服务器。
/// open 模式额外广播 `reading://share-open`（前端切收件箱并打开这篇），
/// save 模式靠 `reading://parsed` 事件刷新列表。返回 false 表示不是本入口。
pub fn handle_share_open(app: &AppHandle, url: &str) -> bool {
    let Some((action, target)) = share_deep_link(url) else {
        return false;
    };
    let payload = match app.try_state::<ReadingState>() {
        Some(state) => match state.store() {
            Ok(store) => match store.add_pending(&target) {
                Ok(detail) => {
                    // Saving from another app updates an already-open inbox even
                    // when no parser may run while offline or paused.
                    let _ = app.emit(
                        "reading://parsed",
                        ParsedEvent {
                            id: detail.article.id.clone(),
                            status: "pending",
                            error: None,
                        },
                    );
                    if detail.article.parse_status == "pending" {
                        spawn_parse(app.clone(), store.clone(), detail.article.id.clone());
                    }
                    ShareOpenPayload {
                        id: Some(detail.article.id),
                        url: detail.article.url,
                        error: None,
                    }
                }
                Err(error) => ShareOpenPayload {
                    id: None,
                    url: target.clone(),
                    error: Some(error.to_string()),
                },
            },
            Err(error) => ShareOpenPayload {
                id: None,
                url: target.clone(),
                error: Some(error),
            },
        },
        None => ShareOpenPayload {
            id: None,
            url: target.clone(),
            error: Some("阅读库不可用：无法确定用户主目录".into()),
        },
    };
    if let Some(error) = &payload.error {
        eprintln!("share open failed: {error} ({})", payload.url);
    }
    if action == ShareAction::Open {
        let slot = PENDING_SHARE_OPEN.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = slot.lock() {
            *guard = Some(payload.clone());
        }
        let _ = app.emit("reading://share-open", payload);
    }
    true
}

/// 挂载后取走待处理的分享载荷（没有返回 None）。与事件二选一命中：热启动走
/// 事件，冷启动走这条兜底。
#[tauri::command]
pub fn reading_take_share_open() -> Option<ShareOpenPayload> {
    let slot = PENDING_SHARE_OPEN.get_or_init(|| Mutex::new(None));
    slot.lock().ok()?.take()
}

/// 读取系统剪贴板纯文本。Android 只允许前台应用读剪贴板（我们正好在前台），
/// 权限被拒或内容不是文本时返回 None，不打断阅读视图。
#[tauri::command]
pub fn reading_clipboard_text(app: AppHandle) -> Option<String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard().read_text().ok()
}

/// 收藏优先：先把链接放进列表（毫秒级，`pending`），正文在后台抓取。
/// 连续添加不会被上一次的抓取阻塞。
#[tauri::command]
pub fn reading_quick_add(
    state: State<'_, ReadingState>,
    auth: State<'_, crate::auth::AuthState>,
    app: AppHandle,
    url: String,
    image_proxy_base: Option<String>,
    image_proxy_token: Option<String>,
    route: Option<ReadingNetworkRoute>,
) -> Result<ReadingArticle, String> {
    let store = state.store_with_proxy(image_proxy_base, image_proxy_token, auth.inner())?;
    let detail = store
        .add_pending_with_route(&url, route.unwrap_or_default())
        .map_err(|error| error.to_string())?;
    if detail.article.parse_status == "pending" {
        spawn_parse(app, store, detail.article.id.clone());
    }
    Ok(detail.article)
}

/// Retries a failed parse: the row goes back to「解析中」immediately.
#[tauri::command]
pub fn reading_retry_parse(
    state: State<'_, ReadingState>,
    auth: State<'_, crate::auth::AuthState>,
    app: AppHandle,
    id: String,
    image_proxy_base: Option<String>,
    image_proxy_token: Option<String>,
    route: Option<ReadingNetworkRoute>,
) -> Result<ReadingArticle, String> {
    let store = state.store_with_proxy(image_proxy_base, image_proxy_token, auth.inner())?;
    store
        .mark_pending_with_route(&id, route)
        .map_err(|error| error.to_string())?;
    let article = store.get(&id).map_err(|error| error.to_string())?.article;
    spawn_parse(app, store, id);
    Ok(article)
}

/// Resumes parses that an app restart cut short, plus failed ones whose
/// backoff has elapsed. Called when the reading view mounts, so「解析中」never
/// sticks forever and a dead link is retried at most [`todo_core::MAX_PARSE_ATTEMPTS`]
/// times instead of on every sync.
#[tauri::command]
pub fn reading_resume_pending(
    state: State<'_, ReadingState>,
    app: AppHandle,
) -> Result<u32, String> {
    let store = state.store()?;
    let ids = resume_candidates(&store, PARSE_ENABLED.load(Ordering::Acquire))?;
    let count = ids.len() as u32;
    for id in ids {
        spawn_parse(app.clone(), store.clone(), id);
    }
    Ok(count)
}

fn resume_candidates(store: &ReadingStore, enabled: bool) -> Result<Vec<String>, String> {
    const RETRY_BUDGET: usize = 3;
    if !enabled {
        return Ok(Vec::new());
    }
    let mut ids = store.pending_ids().map_err(|error| error.to_string())?;
    let due = store
        .due_retry_ids(RETRY_BUDGET)
        .map_err(|error| error.to_string())?;
    for id in due {
        match store.mark_retrying(&id) {
            Ok(()) => ids.push(id),
            Err(error) => eprintln!("reading retry mark failed: {id}: {error}"),
        }
    }
    Ok(ids)
}

#[tauri::command]
pub async fn reading_import_browser(
    state: State<'_, ReadingState>,
    url: String,
    html: String,
) -> Result<ReadingArticleDetail, String> {
    let store = state.store()?;
    tauri::async_runtime::spawn_blocking(move || store.add_browser_html(&url, &html))
        .await
        .map_err(|error| format!("浏览器导入任务中断：{error}"))?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn reading_add(
    state: State<'_, ReadingState>,
    auth: State<'_, crate::auth::AuthState>,
    url: String,
    image_proxy_base: Option<String>,
    image_proxy_token: Option<String>,
    route: Option<ReadingNetworkRoute>,
) -> Result<ReadingArticleDetail, String> {
    let store = state.store_with_proxy(image_proxy_base, image_proxy_token, auth.inner())?;
    tauri::async_runtime::spawn_blocking(move || {
        store.add_with_route(&url, route.unwrap_or_default())
    })
    .await
    .map_err(|error| format!("抓取任务中断：{error}"))?
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_get(
    state: State<'_, ReadingState>,
    id: String,
) -> Result<ReadingArticleDetail, String> {
    let store = state.store()?;
    store.touch(&id).map_err(|error| error.to_string())?;
    store.get(&id).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_progress(
    state: State<'_, ReadingState>,
    id: String,
    percent: u32,
    anchor: Option<String>,
) -> Result<ReadingArticle, String> {
    state
        .store()?
        .set_progress(&id, percent, anchor.as_deref())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_set_read(
    state: State<'_, ReadingState>,
    id: String,
    read: bool,
) -> Result<ReadingArticle, String> {
    state
        .store()?
        .set_read(&id, read)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_remove(state: State<'_, ReadingState>, id: String) -> Result<(), String> {
    state
        .store()?
        .remove(&id)
        .map_err(|error| error.to_string())
}

/// 新增随记（统一收件箱 A′）：Markdown 直存即渲染，标题从正文派生，
/// 不走解析管线。删除复用 `reading_remove`。
#[tauri::command]
pub async fn reading_note_append(
    state: State<'_, ReadingState>,
    markdown: String,
) -> Result<ReadingArticleDetail, String> {
    let store = state.store()?;
    tauri::async_runtime::spawn_blocking(move || store.note_append(&markdown))
        .await
        .map_err(|error| format!("随记保存任务中断：{error}"))?
        .map_err(|error| error.to_string())
}

/// 编辑随记：整篇重渲染并刷新 updated_at（同步冲突裁决用）。
#[tauri::command]
pub fn reading_note_update(
    state: State<'_, ReadingState>,
    id: String,
    markdown: String,
    expected: Option<String>,
    rich: Option<String>,
    expected_rich: Option<String>,
) -> Result<ReadingArticleDetail, String> {
    state
        .store()?
        .note_update_rich(
            &id,
            &markdown,
            expected.as_deref(),
            rich.as_deref(),
            expected_rich.as_deref(),
        )
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_note_rich(
    state: State<'_, ReadingState>,
    id: String,
) -> Result<Option<String>, String> {
    state.store()?.note_rich(&id).map_err(|e| e.to_string())
}

/// Local handwritten marks, separate from text and existing text sync.
#[tauri::command]
pub fn reading_note_ink(state: State<'_, ReadingState>, id: String) -> Result<String, String> {
    state
        .store()?
        .note_ink(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_note_ink_update(
    state: State<'_, ReadingState>,
    id: String,
    ink: String,
    expected: String,
) -> Result<(), String> {
    state
        .store()?
        .note_ink_update(&id, &ink, &expected)
        .map_err(|error| error.to_string())
}

/// 应用内「打开文件」：dialog 选中的本地文件导入统一收件箱。
/// html/md → 文章（readability 提取，拒收则整页净化直通），txt → 随记。
#[tauri::command]
pub async fn reading_import_file(
    state: State<'_, ReadingState>,
    path: String,
) -> Result<ReadingArticleDetail, String> {
    let store = state.store()?;
    tauri::async_runtime::spawn_blocking(move || {
        // Android 上选择器给的是 content:// URI，先物化成缓存里的真实文件。
        let source = crate::uri::materialize(&path)?;
        let result = store
            .import_local_file(&source.path.to_string_lossy())
            .map_err(|error| error.to_string());
        if source.temporary {
            let _ = std::fs::remove_file(&source.path);
        }
        result
    })
    .await
    .map_err(|error| format!("文件导入任务中断：{error}"))?
}

#[derive(Debug, Deserialize)]
pub struct AnnotationPayload {
    pub id: String,
    pub article_id: String,
    pub quote: String,
    pub start: u32,
    pub end: u32,
    #[serde(default)]
    pub note: String,
}

#[tauri::command]
pub fn reading_annotation_upsert(
    state: State<'_, ReadingState>,
    annotation: AnnotationPayload,
) -> Result<ReadingAnnotation, String> {
    state
        .store()?
        .upsert_annotation(ReadingAnnotationInput {
            id: annotation.id,
            article_id: annotation.article_id,
            quote: annotation.quote,
            start: annotation.start,
            end: annotation.end,
            note: annotation.note,
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_annotation_delete(state: State<'_, ReadingState>, id: String) -> Result<(), String> {
    state
        .store()?
        .delete_annotation(&id)
        .map_err(|error| error.to_string())
}

// ── Reading Context (Phase 6) ────────────────────────────────────────────────

#[tauri::command]
pub fn reading_update_context(
    state: State<'_, ReadingState>,
    id: String,
    context: todo_core::ReadingContextInput,
) -> Result<ReadingArticleDetail, String> {
    state
        .store()?
        .update_context(&id, &context)
        .map_err(|error| error.to_string())
}

/// Re-fetches source metadata and body. User context is structurally
/// untouched: the Rust UPDATE never mentions those columns.
#[tauri::command]
pub async fn reading_refetch(
    state: State<'_, ReadingState>,
    id: String,
    route: Option<ReadingNetworkRoute>,
) -> Result<ReadingArticleDetail, String> {
    let store = state.store()?;
    tauri::async_runtime::spawn_blocking(move || match route {
        Some(route) => store.refetch_with_route(&id, route, || {}),
        None => store.refetch(&id),
    })
    .await
    .map_err(|error| format!("重新解析任务中断：{error}"))?
    .map_err(|error| error.to_string())
}

/// Expands an X（推特）串文 on demand: fetches the whole thread and merges the
/// follow-up tweets into the stored body. Deliberately NOT part of parsing —
/// it costs an extra request and most tweets have no thread, so it only runs
/// when the user asks for it. A tweet with no thread leaves the article as-is.
#[tauri::command]
pub async fn reading_expand_thread(
    state: State<'_, ReadingState>,
    id: String,
) -> Result<ReadingArticleDetail, String> {
    let store = state.store()?;
    tauri::async_runtime::spawn_blocking(move || store.expand_thread(&id))
        .await
        .map_err(|error| format!("展开串文任务中断：{error}"))?
        .map_err(|error| error.to_string())
}

/// 点正文里的微信文章内链时，先解析出「公众号名 + 标题」给确认弹窗展示。
/// 只读不落库；抓取走阻塞池，避免卡住 UI 线程。
#[tauri::command]
pub async fn reading_resolve_wechat_link(url: String) -> Result<WechatLinkMeta, String> {
    tauri::async_runtime::spawn_blocking(move || todo_core::resolve_wechat_link(&url))
        .await
        .map_err(|error| format!("解析任务中断：{error}"))?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_link_project(
    state: State<'_, ReadingState>,
    id: String,
    project_ref: String,
    label: String,
) -> Result<ReadingArticleDetail, String> {
    state
        .store()?
        .link_project(&id, &project_ref, &label)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_unlink_project(
    state: State<'_, ReadingState>,
    id: String,
    project_ref: String,
) -> Result<ReadingArticleDetail, String> {
    state
        .store()?
        .unlink_project(&id, &project_ref)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_link_task(
    state: State<'_, ReadingState>,
    id: String,
    task_ref: String,
    label: String,
) -> Result<ReadingArticleDetail, String> {
    state
        .store()?
        .link_task(&id, &task_ref, &label)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_unlink_task(
    state: State<'_, ReadingState>,
    id: String,
    task_ref: String,
) -> Result<ReadingArticleDetail, String> {
    state
        .store()?
        .unlink_task(&id, &task_ref)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_export_reference(
    state: State<'_, ReadingState>,
    id: String,
) -> Result<String, String> {
    state
        .store()?
        .export_reference(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reading_export_project_index(
    _state: State<'_, WorkspaceState>,
    project_ref: String,
) -> Result<String, String> {
    // The index projection lives in the reading store; the project_ref is the
    // workspace registry ID, kept as an opaque string on the reading side.
    let reading = crate::reading::runtime_reading_store()
        .ok_or_else(|| "阅读库不可用：无法确定用户主目录".to_string())?;
    reading
        .export_project_index(&project_ref)
        .map_err(|error| error.to_string())
}

/// 另存为 HTML / Markdown：正文与图片写进用户选的目录下一个「包裹目录」
/// （正文 + img/ 同居一处）。`prefix` / `suffix` 是前端从设置解析出的命名
/// 前后缀（产品后缀 / 仅标题 / 自定义）；远程兜底图的下载会走网络，放在
/// blocking pool，避免卡住 UI 线程。
#[tauri::command]
pub async fn reading_export_article(
    state: State<'_, ReadingState>,
    id: String,
    format: ReadingExportFormat,
    dir: String,
    prefix: Option<String>,
    suffix: Option<String>,
    route: Option<ReadingNetworkRoute>,
) -> Result<todo_core::ReadingExportResult, String> {
    if dir.trim().is_empty() {
        return Err("保存目录为空".to_string());
    }
    let store = state.store()?;
    let dir = std::path::PathBuf::from(dir);
    let naming = todo_core::ReadingExportNaming {
        prefix: prefix.unwrap_or_default(),
        suffix: suffix.unwrap_or_default(),
    };
    tauri::async_runtime::spawn_blocking(move || {
        store.export_article_with_route(&id, format, &dir, &naming, route.unwrap_or_default())
    })
    .await
    .map_err(|error| format!("另存为任务中断：{error}"))?
    .map_err(|error| error.to_string())
}

/// Android 另存为：不弹 Tauri 目录选择器。Kotlin 侧先让用户选「下载目录」或
/// 「其他目录」，导出仍写进应用私有暂存目录（正文 + img/），再由插件发布到
/// MediaStore 下载集合或 SAF 树，最后清掉暂存目录。
#[derive(Debug, Clone, Serialize)]
pub struct MobileExportResult {
    pub path: String,
    pub dir: String,
    pub images: u32,
    pub network_warning: Option<String>,
    pub uri: Option<String>,
    pub receipt_id: Option<String>,
}

#[cfg(target_os = "android")]
fn export_staging_dir() -> Result<std::path::PathBuf, String> {
    let base = crate::mobile_data_dir().ok_or_else(|| "无法确定应用数据目录".to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let dir = base
        .join("exports-staging")
        .join(format!("{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|error| format!("创建导出暂存目录失败：{error}"))?;
    Ok(dir)
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn reading_export_article_mobile(
    state: State<'_, ReadingState>,
    id: String,
    format: ReadingExportFormat,
    destination: String,
    prefix: Option<String>,
    suffix: Option<String>,
    route: Option<ReadingNetworkRoute>,
) -> Result<MobileExportResult, String> {
    let target = match destination.as_str() {
        "downloads" => crate::uri::ExportTarget::Downloads,
        "tree" => crate::uri::choose_export_target()
            .await?
            .ok_or_else(|| "已取消保存".to_string())?,
        _ => return Err("无效的保存目标".to_string()),
    };
    let store = state.store()?;
    let naming = todo_core::ReadingExportNaming {
        prefix: prefix.unwrap_or_default(),
        suffix: suffix.unwrap_or_default(),
    };
    let receipt_article = (format == ReadingExportFormat::Html).then(|| id.clone());
    let staging = export_staging_dir()?;
    let export_dir = staging.join("bundle");
    let outcome = async {
        let exported = tauri::async_runtime::spawn_blocking(move || {
            store.export_article_with_route(
                &id,
                format,
                &export_dir,
                &naming,
                route.unwrap_or_default(),
            )
        })
        .await
        .map_err(|error| format!("另存为任务中断：{error}"))?
        .map_err(|error| error.to_string())?;
        let published = match target {
            crate::uri::ExportTarget::Downloads => {
                crate::uri::publish_download(&exported.dir, "Virgo", receipt_article.as_deref())
                    .await?
            }
            crate::uri::ExportTarget::Tree { uri, .. } => {
                crate::uri::publish_tree(&uri, &exported.dir, receipt_article.as_deref()).await?
            }
        };
        Ok::<MobileExportResult, String>(MobileExportResult {
            path: published.path,
            dir: published.dir,
            images: exported.images,
            network_warning: exported.network_warning,
            uri: published.uri,
            receipt_id: published.receipt_id,
        })
    }
    .await;
    let _ = std::fs::remove_dir_all(&staging);
    outcome
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn reading_export_article_mobile(
    _state: State<'_, ReadingState>,
    _id: String,
    _format: ReadingExportFormat,
    _destination: String,
    _prefix: Option<String>,
    _suffix: Option<String>,
    _route: Option<ReadingNetworkRoute>,
) -> Result<MobileExportResult, String> {
    Err("另存到手机下载目录只在 Android 上可用".to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn reading_open_exported_mobile(uri: String) -> Result<(), String> {
    crate::uri::open_document(&uri).await
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn reading_open_exported_mobile(_uri: String) -> Result<(), String> {
    Err("打开手机文件只在 Android 上可用".to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn reading_copy_saved_location(path: String, uri: String) -> Result<(), String> {
    crate::uri::copy_saved_location(&path, &uri).await
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn reading_copy_saved_location(_path: String, _uri: String) -> Result<(), String> {
    Err("复制 Android 保存位置只在 Android 上可用".to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn reading_share_saved_article(id: String, receipt_id: String) -> Result<(), String> {
    crate::uri::share_saved_article(&id, &receipt_id).await
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn reading_share_saved_article(_id: String, _receipt_id: String) -> Result<(), String> {
    Err("分享 Android 文章包只在 Android 上可用".to_string())
}

/// 全量对账：本地阅读库 ↔ todo-sync 服务器。网络往返阻塞，走 blocking pool。
/// 进度经 `reading://sync-progress` 推给界面；同一时刻只允许一轮。
#[tauri::command]
pub async fn reading_sync_now(
    state: State<'_, ReadingState>,
    app: AppHandle,
    base: String,
    token: String,
) -> Result<sync::SyncReport, String> {
    let store = state.store()?;
    tauri::async_runtime::spawn_blocking(move || {
        sync::run_with_progress(&store, &base, &token, &|progress| {
            let _ = app.emit("reading://sync-progress", progress);
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

/// 请求取消正在进行的同步：当前这一篇处理完后停下，已完成的条目保留。
#[tauri::command]
pub fn reading_sync_cancel() -> bool {
    sync::cancel();
    true
}

// ── 随记分拣桥（统一收件箱 A′）────────────────────────────────────────
// CaptureView 分拣面板与全局速记窗的数据源从 inbox.md 切到阅读库随记
// （kind='note'）；Capture 结构保持不变，前端桥（desktop.ts）无需改动。

/// 收件箱随记 → 旧 Capture 形状（id/created_at/text 契约不变）。
fn note_to_capture(detail: &ReadingArticleDetail) -> Capture {
    let created_at = chrono::DateTime::from_timestamp_millis(detail.article.added_at)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    Capture {
        id: detail.article.id.clone(),
        created_at,
        text: detail.markdown.clone().unwrap_or_default(),
    }
}

/// 分拣列表：只含未分拣的随记（saved_reason 带 triaged 前缀的留档条目隐藏）。
pub fn capture_notes(state: &ReadingState) -> Result<Vec<Capture>, String> {
    let notes = state
        .store()?
        .list_notes()
        .map_err(|error| error.to_string())?;
    Ok(notes
        .iter()
        .filter(|detail| !detail.context.saved_reason.starts_with("triaged"))
        .map(note_to_capture)
        .collect())
}

/// 全局速记 / 分拣面板新增：文本直存为阅读库随记。
pub fn capture_append_note(
    state: &ReadingState,
    text: &str,
) -> Result<(Capture, Vec<Capture>), String> {
    let store = state.store()?;
    let detail = store.note_append(text).map_err(|error| error.to_string())?;
    let capture = note_to_capture(&detail);
    let captures = capture_notes(state)?;
    Ok((capture, captures))
}

/// 删除随记（分拣面板删除按钮）。
pub fn capture_delete_note(state: &ReadingState, id: &str) -> Result<Vec<Capture>, String> {
    state
        .store()?
        .remove(id)
        .map_err(|error| error.to_string())?;
    capture_notes(state)
}

/// 分拣取稿：Markdown 即任务正文；非随记条目明确报错。
pub fn capture_note_text(state: &ReadingState, id: &str) -> Result<String, String> {
    let detail = state.store()?.get(id).map_err(|error| error.to_string())?;
    if detail.article.kind != "note" {
        return Err(format!("该条目不是随记: {id}"));
    }
    Ok(detail.markdown.unwrap_or_default())
}

pub fn mark_note_triaged(state: &ReadingState, id: &str, destination: &str) -> Result<(), String> {
    state
        .store()?
        .mark_note_triaged(id, destination)
        .map_err(|error| error.to_string())
}

/// inbox.md 一次性迁移（设计稿 §2）：逐条转为阅读库随记，成功后原文件
/// 改名 `inbox.md.migrated-<时间戳>` 留档。幂等：文件不存在返回 0 条。
pub fn migrate_capture_inbox(state: &ReadingState) -> Result<(usize, String), String> {
    let path = todo_core::global_capture_path().map_err(|error| error.to_string())?;
    migrate_capture_inbox_at(state, &path)
}

/// 指定路径的迁移主体：测试用临时目录，命令走全局路径。
pub fn migrate_capture_inbox_at(
    state: &ReadingState,
    path: &std::path::Path,
) -> Result<(usize, String), String> {
    if !path.exists() {
        return Ok((0, String::new()));
    }
    let items = todo_core::parse_capture_file(path).map_err(|error| error.to_string())?;
    let store = state.store()?;
    for item in &items {
        store
            .note_append_with_title(&item.text, None)
            .map_err(|error| error.to_string())?;
    }
    let archived = path.with_extension(format!(
        "md.migrated-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S")
    ));
    std::fs::rename(path, &archived).map_err(|error| format!("迁移后改名失败：{error}"))?;
    Ok((items.len(), archived.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_queue_survives_relaunch_without_spending_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().to_path_buf());
        let url = "https://example.invalid/offline-note";
        let one = store
            .add_pending_with_route(url, ReadingNetworkRoute::Proxy)
            .unwrap()
            .article
            .id;
        let again = store.add_pending(url).unwrap().article.id;
        assert_eq!(one, again);
        assert!(resume_candidates(&store, false).unwrap().is_empty());
        drop(store);
        let reopened = ReadingStore::new(dir.path().to_path_buf());
        assert_eq!(reopened.get(&one).unwrap().article.parse_status, "pending");
        assert_eq!(
            reopened.queued_route(&one).unwrap(),
            ReadingNetworkRoute::Proxy
        );
        assert!(reopened.due_retry_ids(4).unwrap().is_empty());
        assert_eq!(resume_candidates(&reopened, true).unwrap(), vec![one]);
    }

    // The only network endpoint used by this test is a local fixture proxy.
    // A saved link is first read back while offline, then actually extracted.
    #[test]
    fn resumed_offline_link_reaches_reader_and_keeps_id() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        store
            .save_network_settings(ReadingNetworkSettings {
                timeout_secs: 3,
                proxy_on_timeout: false,
                proxy_url: proxy,
            })
            .unwrap();
        let url = "http://virgo-offline-fixture.test/article";
        let id = store
            .add_pending_with_route(url, ReadingNetworkRoute::Proxy)
            .unwrap()
            .article
            .id;
        assert!(resume_candidates(&store, false).unwrap().is_empty());
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        let worker = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            loop {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let mut request = [0u8; 2048];
                        let n = socket.read(&mut request).unwrap();
                        assert!(String::from_utf8_lossy(&request[..n])
                            .contains("virgo-offline-fixture.test/article"));
                        let html="<html><head><title>Offline fixture</title></head><body><article><h1>Offline fixture</h1><p>A durable note is made available to its reader after connectivity returns. This article was downloaded through a loopback fixture, not the public Internet.</p></article></body></html>";
                        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",html.len(),html).unwrap();
                        break;
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && started.elapsed() < Duration::from_secs(5) =>
                    {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("fixture did not receive expected fetch: {e}"),
                }
            }
        });
        drop(store);
        let reopened = ReadingStore::new(dir.path());
        assert_eq!(
            resume_candidates(&reopened, true).unwrap(),
            vec![id.clone()]
        );
        reopened.refetch_with_proxy_notice(&id, || {}).unwrap();
        worker.join().unwrap();
        let persisted = ReadingStore::new(dir.path()).get(&id).unwrap();
        assert_eq!(persisted.article.parse_status, "ok");
        assert_eq!(persisted.article.id, id);
        assert!(persisted.content_html.contains("durable note"));
        assert!(reopened.pending_ids().unwrap().is_empty());
    }

    // Tauri's own IPC dispatch/serde + real temporary SQLite. The MockRuntime
    // does not launch a native WebView or call application setup/plugins.
    // No global profile, clipboard, credentials or network are touched.
    #[test]
    fn note_ipc_isolated_cas_and_restart() {
        use serde_json::{json, Value};
        use tauri::ipc::{CallbackFn, InvokeBody};
        use tauri::webview::InvokeRequest;
        use tauri::{
            test::{mock_builder, mock_context, noop_assets, MockRuntime},
            App, WebviewWindowBuilder,
        };

        fn app(store: ReadingStore) -> App<MockRuntime> {
            mock_builder()
                .manage(ReadingState { store: Some(store) })
                .invoke_handler(tauri::generate_handler![
                    reading_note_append,
                    reading_get,
                    reading_note_update,
                    reading_note_rich,
                    reading_note_ink,
                    reading_note_ink_update
                ])
                .build(mock_context(noop_assets()))
                .unwrap()
        }
        fn invoke(
            window: &tauri::WebviewWindow<MockRuntime>,
            cmd: &str,
            body: Value,
        ) -> Result<Value, Value> {
            tauri::test::get_ipc_response(
                window,
                InvokeRequest {
                    cmd: cmd.into(),
                    callback: CallbackFn(0),
                    error: CallbackFn(1),
                    url: "tauri://localhost".parse().unwrap(),
                    body: InvokeBody::Json(body),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.to_string(),
                },
            )
            .map(|response| response.deserialize::<Value>().unwrap())
        }
        let temp = tempfile::tempdir().unwrap();
        let original = "# 原始\n\n- [ ] 待办\n";
        let next = "# 原始\n\n- [ ] 待办\n\n新段\n";
        let ink = r#"{"version":2,"strokes":[{"tool":"pen","width":5,"points":[[1,2],[4,6]]}]}"#;
        let instance = app(ReadingStore::new(temp.path()));
        let window = WebviewWindowBuilder::new(&instance, "main", Default::default())
            .build()
            .unwrap();
        let created = invoke(&window, "reading_note_append", json!({"markdown":original})).unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        assert_eq!(created["markdown"], original);
        assert_eq!(
            invoke(&window, "reading_note_rich", json!({"id":id})).unwrap(),
            Value::Null
        );
        let rich = json!({"version":1,"markdown":next,"original":original,
            "blocks":[{"type":"block","id":"p1","flavour":"affine:paragraph","version":1,
                "props":{"type":"text","text":{"$blocksuite:internal:text$":true,"delta":[{"insert":"新段"}]},"collapsed":false},"children":[]},
                {"type":"block","id":"p2","flavour":"affine:paragraph","version":1,
                "props":{"type":"text","text":{"$blocksuite:internal:text$":true,"delta":[]},"collapsed":false},"children":[]}]
        }).to_string();
        let saved = invoke(
            &window,
            "reading_note_update",
            json!({
                "id":id,"markdown":next,"expected":original,"rich":rich,"expectedRich":null
            }),
        )
        .unwrap();
        assert_eq!(saved["markdown"], next);
        invoke(
            &window,
            "reading_note_ink_update",
            json!({"id":id,"ink":ink,"expected":"[]"}),
        )
        .unwrap();
        let revised = rich.replace("p2", "p3");
        // Projection unchanged; stale rich token alone still rejects a second writer.
        assert!(invoke(
            &window,
            "reading_note_update",
            json!({
                "id":id,"markdown":next,"expected":next,"rich":revised,"expectedRich":null
            })
        )
        .is_err());
        assert!(invoke(
            &window,
            "reading_note_update",
            json!({
                "id":id,"markdown":"old writer","expected":next
            })
        )
        .is_err());
        invoke(
            &window,
            "reading_note_update",
            json!({
                "id":id,"markdown":next,"expected":next,"rich":revised,"expectedRich":rich
            }),
        )
        .unwrap();
        drop(window);
        drop(instance);
        let restarted = app(ReadingStore::new(temp.path()));
        let window = WebviewWindowBuilder::new(&restarted, "main", Default::default())
            .build()
            .unwrap();
        assert_eq!(
            invoke(&window, "reading_get", json!({"id":id})).unwrap()["markdown"],
            next
        );
        assert_eq!(
            invoke(&window, "reading_note_rich", json!({"id":id})).unwrap(),
            revised
        );
        assert_eq!(
            invoke(&window, "reading_note_ink", json!({"id":id})).unwrap(),
            ink
        );
    }

    #[test]
    fn share_deep_link_parses_open_and_save() {
        // 打开入口（「在 Virgo 打开」）：query 里带分享的链接。
        let (action, target) =
            share_deep_link("virgo://reading/open?url=https%3A%2F%2Fmp.weixin.qq.com%2Fs%2Fabc")
                .unwrap();
        assert_eq!(action, ShareAction::Open);
        assert_eq!(target, "https://mp.weixin.qq.com/s/abc");
        // 保存入口（「保存到 Virgo」）。
        let (action, target) = share_deep_link(
            "virgo://reading/save?url=https%3A%2F%2Fexample.com%2Fa%3Fb%3D1%26c%3D2",
        )
        .unwrap();
        assert_eq!(action, ShareAction::Save);
        assert_eq!(target, "https://example.com/a?b=1&c=2");
        // 非 reading 宿主 / 未知路径 / 缺 url 参数 / 非 URL 都不是本入口。
        assert!(share_deep_link("virgo://auth?ticket=x").is_none());
        assert!(share_deep_link("virgo://reading/other?url=x").is_none());
        assert!(share_deep_link("virgo://reading/open").is_none());
        assert!(share_deep_link("not a url").is_none());
    }
}
