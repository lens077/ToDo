//! virgo-sync: the todo-sync server library.
//!
//! 鉴权只认 virgo-auth 签发的账号令牌（Ed25519 验签，见 [`token`]），共享
//! 静态 token 已退役。数据按账号（sub）分库：每个 sub 一个独立 `ReadingStore`
//! 目录，SSE 变更广播也按 sub 过滤——多账号各同步各的，互不可见。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::{
    extract::{Extension, Path as AxumPath, Request, State},
    http::{header, HeaderMap, StatusCode},
    response::{
        sse::{KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::Deserialize;
use serde_json::json;
use todo_core::{ReadingArticleDetail, ReadingContextInput, ReadingStore};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt};
use tower_http::services::{ServeDir, ServeFile};

mod rate_limit;
pub mod token;
pub use token::{Claims, TokenError, TokenVerifier};

/// 中间件验签成功后注入请求扩展的账号标识。
#[derive(Clone, Debug)]
pub struct AuthSub(pub String);

/// Shared server state: one reading library per account (sub) plus the change
/// broadcaster that SSE subscribers listen on.
pub struct SyncState {
    root: PathBuf,
    limits: rate_limit::SyncLimits,
    events: tokio::sync::broadcast::Sender<String>,
}

impl SyncState {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            limits: rate_limit::SyncLimits::default(),
            events: tokio::sync::broadcast::channel(64).0,
        }
    }

    /// 账号库目录：`<root>/library/<base64url(sub)>/`。Casdoor sub 可能带
    /// `/`、`|` 等字符，不能直接当路径段；base64url 无填充编码既安全又
    /// 确定性（同一 sub 永远映射到同一目录）。
    fn sub_dir(sub: &str) -> String {
        URL_SAFE_NO_PAD.encode(sub.as_bytes())
    }

    /// The store is a lightweight directory/config handle. Do not retain an
    /// unbounded map of every account seen by this process.
    pub fn store(&self, sub: &str) -> Arc<ReadingStore> {
        Arc::new(ReadingStore::new(
            self.root.join("library").join(Self::sub_dir(sub)),
        ))
    }

    fn broadcast(&self, sub: &str) {
        // A send error only means no subscriber is listening; that is fine.
        let _ = self.events.send(sub.to_string());
    }
}

pub fn build_router(
    state: Arc<SyncState>,
    verifier: Arc<TokenVerifier>,
    web_dir: Option<&Path>,
) -> Router {
    // The API is token-gated; the static web client is not (it ships no
    // data — but its pasted-token flow predates account auth and no longer
    // works against this server; see TODO c2tfxz T3 for its migration).
    let auth_state = state.clone();
    let api = Router::new()
        .route("/healthz", get(healthz))
        .route("/articles", get(list_articles))
        .route("/articles/{id}", get(get_article).delete(remove_article))
        .route("/articles/{id}/context", post(put_context))
        .route("/articles/{id}/progress", post(put_progress))
        .route("/articles/{id}/read", post(put_read))
        .route("/articles/{id}/refetch", post(refetch_article))
        .route("/links", post(save_link))
        .route("/stream", get(stream))
        // 图片按账号隔离：实际读取在 serve_image 里按 sub 解析到
        // library/<b64(sub)>/images/<file>。
        .route("/images/{*path}", get(serve_image))
        .layer(axum::middleware::from_fn(
            move |headers: HeaderMap, req: axum::extract::Request, next: axum::middleware::Next| {
                authorize(headers, req, next, verifier.clone(), auth_state.clone())
            },
        ))
        .with_state(state);
    let mut app = Router::new().merge(api);
    if let Some(dir) = web_dir {
        let index = dir.join("index.html");
        // SPA fallback: unknown paths render the client, which routes
        // client-side.
        app = app.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)));
    }
    app
}

/// Bearer-token gate: 验 virgo-auth 账号令牌，成功把 sub 注入扩展。
/// `/healthz` stays open for k8s probes.
async fn authorize(
    headers: HeaderMap,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
    verifier: Arc<TokenVerifier>,
    state: Arc<SyncState>,
) -> Response {
    if req.uri().path() == "/healthz" {
        return next.run(req).await;
    }
    if let Err(limit) = state.limits.try_ingress() {
        return limit.into_response();
    }
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim);
    let Some(bearer) = bearer.filter(|value| !value.is_empty()) else {
        return unauthorized("缺少 Bearer 令牌");
    };
    match verifier.verify(bearer) {
        Ok(claims) => {
            let permit =
                match state
                    .limits
                    .try_request(claims.sub(), req.method(), req.uri().path())
                {
                    Ok(permit) => permit,
                    Err(limit) => return limit.into_response(),
                };
            req.extensions_mut()
                .insert(AuthSub(claims.sub().to_string()));
            permit.run(next.run(req)).await
        }
        Err(error) => unauthorized(&error.to_string()),
    }
}

fn unauthorized(message: &str) -> Response {
    (StatusCode::UNAUTHORIZED, format!("{message}\n")).into_response()
}

/// Maps `todo-core` errors onto HTTP: missing articles are 404, client
/// mistakes are 422, everything else is a 500 with the error text (single
/// user per library, no error hiding).
enum ApiError {
    Core(todo_core::Error),
    BadRequest(String),
    Join(String),
    Limited(rate_limit::Limited),
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }
}

impl From<todo_core::Error> for ApiError {
    fn from(error: todo_core::Error) -> Self {
        Self::Core(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            Self::Core(error) => {
                let status = match &error {
                    todo_core::Error::ReadingArticleNotFound(_) => StatusCode::NOT_FOUND,
                    _ => StatusCode::INTERNAL_SERVER_ERROR,
                };
                (status, error.to_string()).into_response()
            }
            Self::BadRequest(message) => {
                (StatusCode::UNPROCESSABLE_ENTITY, message).into_response()
            }
            Self::Join(message) => (StatusCode::INTERNAL_SERVER_ERROR, message).into_response(),
            Self::Limited(limit) => limit.into_response(),
        }
    }
}

/// Runs a blocking `ReadingStore` call on the blocking pool.
async fn blocking<T, F>(f: F) -> Result<T, ApiError>
where
    F: FnOnce() -> todo_core::Result<T> + Send + 'static,
    T: Send + 'static,
{
    let joined = rate_limit::spawn_blocking(f)
        .await
        .map_err(|error| ApiError::Join(error.to_string()))?;
    Ok(joined?)
}

async fn healthz() -> &'static str {
    "ok\n"
}

async fn list_articles(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let store = state.store(&sub.0);
    let articles = blocking(move || store.list()).await?;
    Ok(Json(json!({
        "articles": articles,
        "syncCapabilities": { "createOnlyLinks": true, "addedAtOnCreate": true }
    })))
}

async fn get_article(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ReadingArticleDetail>, ApiError> {
    let store = state.store(&sub.0);
    Ok(Json(blocking(move || store.get(&id)).await?))
}

#[derive(Deserialize)]
struct SaveLinkInput {
    url: String,
    #[serde(default)]
    context: Option<ContextInput>,
    /// 来源设备的保存时间（毫秒）。同步上行带上它，stub 不再被重置成
    /// 「同步时刻」；已存在的条目不会自动改时间。
    #[serde(rename = "addedAt", default)]
    added_at: Option<i64>,
}

/// Partial context: clients only send what they have. Missing fields are
/// stored as empty, which is what `ReadingContextInput` treats as unset.
#[derive(Deserialize, Default)]
struct ContextInput {
    saved_reason: Option<String>,
    focus_questions: Option<String>,
    revisit_condition: Option<String>,
    personal_notes: Option<String>,
    revisit_type: Option<String>,
}

impl From<ContextInput> for ReadingContextInput {
    fn from(input: ContextInput) -> Self {
        let empty = String::new;
        Self {
            saved_reason: input.saved_reason.unwrap_or_else(empty),
            focus_questions: input.focus_questions.unwrap_or_else(empty),
            revisit_condition: input.revisit_condition.unwrap_or_else(empty),
            personal_notes: input.personal_notes.unwrap_or_else(empty),
            revisit_type: input.revisit_type.unwrap_or_else(empty),
        }
    }
}

/// Quick save: enter the library as a stub immediately (收藏优先), parse in
/// the background. The client gets a millisecond response; the SSE ping tells
/// it to refresh once parsing lands.
async fn save_link(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    Json(input): Json<SaveLinkInput>,
) -> Result<(StatusCode, Json<ReadingArticleDetail>), ApiError> {
    let url = input.url.trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ApiError::bad_request("只接受 http/https 链接"));
    }
    let store = state.store(&sub.0);
    // 合理界：不早于 0、不晚于当前时间 + 1 分钟（设备时钟漂移容差）。
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let added_at = input
        .added_at
        .filter(|value| *value > 0)
        .map(|value| value.min(now + 60_000));
    let context = input.context.map(ReadingContextInput::from);
    let (detail, created) = blocking(move || store.add_sync_stub(&url, added_at, context)).await?;
    if !created {
        // Existing links are an idempotent acknowledgement. In particular
        // an old client may still post on timestamp mismatch; don't replay
        // parsing or overwrite the account's authored context.
        return Ok((StatusCode::OK, Json(detail)));
    }
    let id = detail.article.id.clone();
    let detail;
    match state.limits.try_refetch(&sub.0, &id) {
        Ok(ticket) => {
            let store = state.store(&sub.0);
            let pending_id = id.clone();
            detail = blocking(move || {
                store.mark_pending(&pending_id)?;
                store.get(&pending_id)
            })
            .await?;
            state.broadcast(&sub.0);
            let background = state.clone();
            let sub = sub.0.clone();
            let store = state.store(&sub);
            tokio::spawn(async move {
                if matches!(
                    ticket
                        .run(move || {
                            match store.refetch(&id) {
                                Ok(_) => Ok(()),
                                Err(error) => store.mark_failed(&id, &error.to_string()),
                            }
                        })
                        .await,
                    Ok(Ok(()))
                ) {
                    background.broadcast(&sub);
                }
            });
        }
        Err(_) => {
            let store = state.store(&sub.0);
            detail = blocking(move || {
                store.mark_failed(&id, "服务器解析队列已满，可稍后手动重试")?;
                store.get(&id)
            })
            .await?;
            state.broadcast(&sub.0);
        }
    }
    Ok((StatusCode::CREATED, Json(detail)))
}

/// Triggers a reparse. The network work happens on the blocking pool; the
/// response arrives when the (re)parse finished.
async fn refetch_article(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ReadingArticleDetail>, ApiError> {
    let store = state.store(&sub.0);
    let ticket = state
        .limits
        .try_refetch_now(&sub.0, &id)
        .map_err(ApiError::Limited)?;
    let detail = ticket
        .run(move || store.refetch(&id))
        .await
        .map_err(|error| ApiError::Join(error.to_string()))??;
    state.broadcast(&sub.0);
    Ok(Json(detail))
}

async fn put_context(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    AxumPath(id): AxumPath<String>,
    Json(context): Json<ContextInput>,
) -> Result<Json<ReadingArticleDetail>, ApiError> {
    let store = state.store(&sub.0);
    let detail = blocking(move || store.update_context(&id, &context.into())).await?;
    state.broadcast(&sub.0);
    Ok(Json(detail))
}

#[derive(Deserialize)]
struct ProgressInput {
    percent: u32,
    #[serde(default)]
    anchor: Option<String>,
}

async fn put_progress(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<ProgressInput>,
) -> Result<Json<todo_core::ReadingArticle>, ApiError> {
    let store = state.store(&sub.0);
    let article =
        blocking(move || store.set_progress(&id, input.percent, input.anchor.as_deref())).await?;
    state.broadcast(&sub.0);
    Ok(Json(article))
}

#[derive(Deserialize)]
struct ReadInput {
    read: bool,
}

async fn put_read(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<ReadInput>,
) -> Result<Json<todo_core::ReadingArticle>, ApiError> {
    let store = state.store(&sub.0);
    let article = blocking(move || store.set_read(&id, input.read)).await?;
    state.broadcast(&sub.0);
    Ok(Json(article))
}

async fn remove_article(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    AxumPath(id): AxumPath<String>,
) -> Result<StatusCode, ApiError> {
    let store = state.store(&sub.0);
    blocking(move || store.remove(&id)).await?;
    state.broadcast(&sub.0);
    Ok(StatusCode::NO_CONTENT)
}

/// SSE stream: one `change` event per mutation **of this account**. Clients
/// treat any event as "refetch everything" — the sync model is full-state
/// reconciliation, and events from other accounts never wake this stream.
async fn stream(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
) -> Sse<impl Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>> {
    let sub = sub.0;
    let receiver = state.events.subscribe();
    let events = BroadcastStream::new(receiver).filter_map(move |item| match item {
        Ok(payload) if payload == sub => Some(Ok(axum::response::sse::Event::default()
            .event("change")
            .data("1"))),
        _ => None,
    });
    Sse::new(events).keep_alive(KeepAlive::default())
}

/// 图片按账号出：路径形如 `/images/<file>`（或 `images/<子目录>/<file>`），
/// 实际文件在该账号库的 `images/` 下。文件名只放行保守字符，杜绝穿越。
async fn serve_image(
    State(state): State<Arc<SyncState>>,
    Extension(sub): Extension<AuthSub>,
    AxumPath(path): AxumPath<String>,
    request: Request,
) -> Response {
    let Some(relative) = safe_image_path(&path) else {
        return (StatusCode::BAD_REQUEST, "非法图片路径\n").into_response();
    };
    let full = state.store(&sub.0).root().join("images").join(&relative);
    match ServeFile::new(full).try_call(request).await {
        Ok(response) => {
            let mut response = response.into_response();
            if response.status().is_success() {
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    header::HeaderValue::from_static(mime_for(&relative)),
                );
            }
            response
        }
        Err(_) => (StatusCode::NOT_FOUND, "图片不存在\n").into_response(),
    }
}

/// 只放行 `[A-Za-z0-9._-]` 的路径段（不以 `.` 开头），拒绝 `..`、空段与
/// 其他字符；图片名来自内容哈希，够用且不可能逃出 images 目录。
fn safe_image_path(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for segment in path.split('/') {
        // `..` 直接拒绝（400），空段与 `.` 跳过；其余以 `.` 开头的段（隐藏
        // 文件）也不放行——图片名来自内容哈希，永远用不到。
        if segment == ".." {
            return None;
        }
        if segment.is_empty() || segment.starts_with('.') {
            continue;
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return None;
        }
        out.push(segment);
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

// axum 里同时用 Query 与多提取器时保留导入；占位以避免未使用告警。
#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use ed25519_dalek::Signer as _;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    type TestRequest = axum::http::Request<Body>;

    fn test_signing() -> ed25519_dalek::SigningKey {
        ed25519_dalek::SigningKey::from_bytes(&[42u8; 32])
    }

    fn test_verifier() -> (Arc<TokenVerifier>, ed25519_dalek::SigningKey) {
        let signing = test_signing();
        let verifier = Arc::new(
            TokenVerifier::from_base64(&URL_SAFE_NO_PAD.encode(signing.verifying_key().to_bytes()))
                .expect("pubkey"),
        );
        (verifier, signing)
    }

    /// 与 Go `Issue` 相同的形状签测试令牌。
    fn test_token(signing: &ed25519_dalek::SigningKey, sub: &str) -> String {
        let payload = serde_json::json!({
            "sub": sub,
            "dk": "abcd1234abcd1234",
            "plan": "pro",
            "exp": now_secs() + 3600,
            "iat": now_secs(),
        });
        let payload_bytes = serde_json::to_vec(&payload).expect("json");
        let sig = signing.sign(&payload_bytes);
        URL_SAFE_NO_PAD.encode(payload_bytes) + "." + &URL_SAFE_NO_PAD.encode(sig.to_bytes())
    }

    fn now_secs() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0)
    }

    fn test_state() -> Arc<SyncState> {
        let root = tempfile::tempdir().expect("tempdir");
        Arc::new(SyncState::new(root.path()))
    }

    async fn send(
        app: Router,
        method: &'static str,
        uri: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut request = axum::http::Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let request: TestRequest = request
            .body(Body::from(
                body.map(|value| value.to_string()).unwrap_or_default(),
            ))
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let value = if bytes.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
        };
        (status, value)
    }

    #[tokio::test]
    async fn rejects_requests_without_bearer_token() {
        let (verifier, _) = test_verifier();
        let app = build_router(test_state(), verifier, None);
        let (status, _) = send(app, "GET", "/articles", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn healthz_is_open() {
        let (verifier, _) = test_verifier();
        let app = build_router(test_state(), verifier, None);
        let (status, _) = send(app, "GET", "/healthz", None, None).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn wrong_token_is_unauthorized() {
        let (verifier, _) = test_verifier();
        let app = build_router(test_state(), verifier, None);
        let (status, _) = send(app, "GET", "/articles", Some("nope"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn save_list_update_delete_flow() {
        let state = test_state();
        let (verifier, signing) = test_verifier();
        let app = build_router(state, verifier, None);
        let token = test_token(&signing, "user-1");

        // Quick save with a note: stub created, no parsing, context saved.
        let (status, saved) = send(
            app.clone(),
            "POST",
            "/links",
            Some(&token),
            Some(serde_json::json!({
                "url": "https://example.com/article",
                "context": { "personal_notes": "读一下第 3 节" }
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "save failed: {saved}");
        let id = saved["id"].as_str().expect("id").to_string();

        let (_, listed) = send(app.clone(), "GET", "/articles", Some(&token), None).await;
        let articles = listed["articles"].as_array().expect("articles");
        assert_eq!(articles.len(), 1);
        assert_eq!(articles[0]["url"], "https://example.com/article");

        // Update the note through the context endpoint.
        let (status, updated) = send(
            app.clone(),
            "POST",
            &format!("/articles/{id}/context"),
            Some(&token),
            Some(serde_json::json!({ "personal_notes": "改备注" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(updated["context"]["personal_notes"], "改备注");

        // Delete, then the library is empty again.
        let request = axum::http::Request::builder()
            .method("DELETE")
            .uri(format!("/articles/{id}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let (_, listed) = send(app, "GET", "/articles", Some(&token), None).await;
        assert_eq!(listed["articles"].as_array().expect("articles").len(), 0);
    }

    #[tokio::test]
    async fn accounts_are_isolated_by_sub() {
        let state = test_state();
        let (verifier, signing) = test_verifier();
        let app = build_router(state, verifier, None);
        let alice = test_token(&signing, "alice");
        let bob = test_token(&signing, "bob");

        // Alice 存一条；Bob 的库必须是空的，反之亦然。
        let (status, _) = send(
            app.clone(),
            "POST",
            "/links",
            Some(&alice),
            Some(serde_json::json!({ "url": "https://example.com/a" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let (_, listed) = send(app.clone(), "GET", "/articles", Some(&alice), None).await;
        assert_eq!(listed["articles"].as_array().expect("articles").len(), 1);
        let (_, listed) = send(app.clone(), "GET", "/articles", Some(&bob), None).await;
        assert_eq!(listed["articles"].as_array().expect("articles").len(), 0);

        // Alice 的文章对 Bob 是 404：跨账号不可见。
        let (status, _) = send(app, "GET", "/articles/nope", Some(&bob), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn sub_with_path_characters_never_escapes_the_library_root() {
        let root = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(SyncState::new(root.path()));
        // 恶意 sub 不会变成路径段：base64url 编码里没有 `/` 与 `..`。
        let store = state.store("../../etc");
        let expected = root
            .path()
            .join("library")
            .join(SyncState::sub_dir("../../etc"));
        assert_eq!(store.root(), expected);
        assert!(expected.starts_with(root.path()));
        assert!(!SyncState::sub_dir("../../etc").contains('/'));
    }

    #[tokio::test]
    async fn save_rejects_non_http_urls() {
        let (verifier, signing) = test_verifier();
        let app = build_router(test_state(), verifier, None);
        let (status, _) = send(
            app,
            "POST",
            "/links",
            Some(&test_token(&signing, "user-1")),
            Some(serde_json::json!({ "url": "file:///etc/passwd" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn unknown_article_is_404() {
        let (verifier, signing) = test_verifier();
        let app = build_router(test_state(), verifier, None);
        let (status, _) = send(
            app,
            "GET",
            "/articles/nope",
            Some(&test_token(&signing, "user-1")),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn duplicate_post_is_noop_including_context_date_and_sse() {
        let state = test_state();
        let store = state.store("user-1");
        let (saved, _) = store
            .add_sync_stub(
                "https://example.com/idem",
                Some(2000),
                Some(ReadingContextInput {
                    personal_notes: "server current".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        let mut receiver = state.events.subscribe();
        let (verifier, signing) = test_verifier();
        let token = test_token(&signing, "user-1");
        let app = build_router(state, verifier, None);
        for timestamp in [1000, 3000] {
            let (status, detail) = send(app.clone(), "POST", "/links", Some(&token),
                Some(json!({"url":saved.article.url,"addedAt":timestamp,"context":{"personal_notes":"stale device"}}))).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(detail["id"], saved.article.id);
            assert_eq!(detail["added_at"], 2000);
            assert_eq!(detail["context"]["personal_notes"], "server current");
        }
        assert!(
            receiver.try_recv().is_err(),
            "duplicate POST must not queue parse or broadcast"
        );
        let (_, manifest) = send(app, "GET", "/articles", Some(&token), None).await;
        assert_eq!(manifest["syncCapabilities"]["createOnlyLinks"], true);
        assert_eq!(manifest["articles"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn full_parse_queue_keeps_saved_failed_stub_and_duplicate_is_noop() {
        let state = test_state();
        let mut tickets = Vec::new();
        for n in 0..200 {
            match state.limits.try_refetch("user-1", &format!("queued-{n}")) {
                Ok(ticket) => tickets.push(ticket),
                Err(_) => break,
            }
        }
        assert!(!tickets.is_empty() && tickets.len() < 200);
        let mut receiver = state.events.subscribe();
        let (verifier, signing) = test_verifier();
        let token = test_token(&signing, "user-1");
        let app = build_router(state, verifier, None);
        let (status, saved) = send(
            app.clone(),
            "POST",
            "/links",
            Some(&token),
            Some(json!({"url":"https://example.com/full-queue","addedAt":2345})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(saved["parse_status"], "failed");
        assert!(saved["parse_error"].as_str().unwrap().contains("队列已满"));
        assert_eq!(saved["added_at"], 2345);
        assert!(receiver.try_recv().is_ok());
        assert!(receiver.try_recv().is_err());
        let (status, saved_again) = send(
            app.clone(),
            "POST",
            "/links",
            Some(&token),
            Some(json!({"url":"https://example.com/full-queue","addedAt":1234})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(saved_again["id"], saved["id"]);
        assert_eq!(saved_again["added_at"], 2345);
        assert!(receiver.try_recv().is_err());
        let (_, manifest) = send(app, "GET", "/articles", Some(&token), None).await;
        assert_eq!(manifest["articles"].as_array().unwrap().len(), 1);
        drop(tickets);
    }

    #[tokio::test]
    async fn manifest_limit_is_shared_by_account_and_has_retry_after() {
        let state = test_state();
        let (verifier, signing) = test_verifier();
        let app = build_router(state, verifier, None);
        let alice = test_token(&signing, "alice");
        let bob = test_token(&signing, "bob");
        let mut limited = false;
        for _ in 0..12 {
            let request = axum::http::Request::builder()
                .uri("/articles")
                .header(header::AUTHORIZATION, format!("Bearer {alice}"))
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            if response.status() == StatusCode::TOO_MANY_REQUESTS {
                let wait = response
                    .headers()
                    .get(header::RETRY_AFTER)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .parse::<u64>()
                    .unwrap();
                assert!(wait > 0);
                limited = true;
                break;
            }
            assert_eq!(response.status(), StatusCode::OK);
        }
        assert!(limited);
        assert_eq!(
            send(app.clone(), "GET", "/articles", Some(&bob), None)
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            send(app, "GET", "/healthz", None, None).await.0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn mutations_notify_sse_subscribers() {
        let state = test_state();
        let mut receiver = state.events.subscribe();
        let (verifier, signing) = test_verifier();
        let app = build_router(state, verifier, None);
        let (_, _) = send(
            app,
            "POST",
            "/links",
            Some(&test_token(&signing, "user-1")),
            Some(serde_json::json!({ "url": "https://example.com/b" })),
        )
        .await;
        assert!(receiver.try_recv().is_ok(), "expected a change broadcast");
    }

    #[tokio::test]
    async fn web_client_serves_without_token_and_api_stays_gated() {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::write(root.path().join("index.html"), "<html>sync-web</html>").expect("write");
        let (verifier, _) = test_verifier();
        let app = build_router(test_state(), verifier, Some(root.path()));

        // Static client loads without a token.
        let (status, page) = send(app.clone(), "GET", "/", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page, serde_json::Value::Null); // body is html, json parse yields null

        // SPA fallback: an unknown path renders the client too.
        let (status, _) = send(app.clone(), "GET", "/anything", None, None).await;
        assert_eq!(status, StatusCode::OK);

        // The API behind it stays token-gated.
        let (status, _) = send(app, "GET", "/articles", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn images_are_scoped_to_the_account_and_traversal_is_refused() {
        let state = test_state();
        let (verifier, signing) = test_verifier();
        let app = build_router(state.clone(), verifier, None);
        let alice = test_token(&signing, "alice");
        let bob = test_token(&signing, "bob");

        // 在 Alice 的库里放一张图。
        let image = state
            .store("alice")
            .root()
            .join("images")
            .join("abc123.jpg");
        std::fs::create_dir_all(image.parent().expect("dir")).expect("mkdir");
        std::fs::write(&image, b"jpeg-bytes").expect("write");

        // 无 token → 401；Bob 读 Alice 的图 → 404；Alice → 200 + 正确类型。
        let (status, _) = send(app.clone(), "GET", "/images/abc123.jpg", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, body) = send(app.clone(), "GET", "/images/abc123.jpg", Some(&bob), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body, serde_json::Value::Null);
        let request = axum::http::Request::builder()
            .method("GET")
            .uri("/images/abc123.jpg")
            .header(header::AUTHORIZATION, format!("Bearer {alice}"))
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE),
            Some(&header::HeaderValue::from_static("image/jpeg"))
        );

        // 穿越路径一律 400，不出 images 目录。
        let (status, _) = send(
            app,
            "GET",
            "/images/..%2F..%2Fsecret.txt",
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
