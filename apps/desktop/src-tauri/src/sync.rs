//! 桌面阅读库 ↔ todo-sync 服务器全量对账（v2）。
//!
//! 同步只搬运数据，不再解析：服务器已经解析好的正文和图片由
//! `GET /articles/{id}` 一次性取回，经 `ReadingStore::save_pulled` 直接落库，
//! 客户端不会为了「同步」再去抓原站。解析只发生在本机新添加的链接上，失败后
//! 按退避重试（见 `todo_core::ReadingStore::mark_failed`）。
//!
//! 对账仍以 URL 为唯一键：本地有、服务器没有的上行（只传 URL + 上下文，正文
//! 由服务器解析）；服务器有、本地没有的下行；本地已有正文的条目不再重复拉取。
//! 已有条目的备注/进度互不覆盖（v1 冲突策略：创建时随行，之后各自独立）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use todo_core::{
    PullInterruption, PullOutcome, ReadingArticle, ReadingArticleDetail, ReadingStore,
};

/// 单实例闸门：SSE 对账、手动对账、启动补推共用同一条路径。先到先跑，后来者
/// 直接跳过，避免同一批文章被并发拉取。
static SYNC_LOCK: Mutex<()> = Mutex::new(());
/// 取消标记：界面上的「取消」让当前这一轮在下一个安全点停下。
static CANCEL: AtomicBool = AtomicBool::new(false);
// Shared by manual sync and the SSE worker; a manual invocation must not
// bypass the same server's Retry-After cooldown. Scope remains this library.
static RETRY_NOT_BEFORE: Mutex<Option<(String, Instant, u32)>> = Mutex::new(None);
/// 下行详情的并发数。图片复制在 `save_pulled` 内部另有自己的并发池
/// （`MAX_IMAGE_WORKERS`），这里只把「请求-等正文」的网络往返重叠起来。
const MAX_PULL_WORKERS: usize = 4;

pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

fn cancelled() -> bool {
    CANCEL.load(Ordering::SeqCst)
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SyncReport {
    pub pulled: usize,
    pub pushed: usize,
    /// 已有一轮同步在跑，本轮没有做事。
    pub skipped: bool,
    /// 本轮在完成前被取消。
    pub cancelled: bool,
    pub errors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_secs: Option<u64>,
    pub auth_rejected: bool,
}

/// 进度：界面只显示当前阶段和“第几篇/共几篇”，不做百分比承诺。
#[derive(Clone, Debug, Default, Serialize)]
pub struct SyncProgress {
    /// `reconcile` | `push` | `pull` | `done`
    pub stage: &'static str,
    /// 已处理的条数（从 0 开始）。
    pub done: usize,
    pub total: usize,
    /// 正在处理的条目标题或地址。
    pub label: String,
}

#[derive(Deserialize)]
struct ServerList {
    articles: Vec<ReadingArticle>,
    #[serde(default, rename = "syncCapabilities")]
    capabilities: SyncCapabilities,
}

#[derive(Default, Deserialize)]
struct SyncCapabilities {
    #[serde(default, rename = "createOnlyLinks")]
    create_only_links: bool,
}

pub(crate) fn retry_after(response: &reqwest::blocking::Response) -> u64 {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value.parse::<u64>().ok().or_else(|| {
                chrono::DateTime::parse_from_rfc2822(value)
                    .ok()
                    .map(|when| (when.timestamp() - chrono::Utc::now().timestamp()).max(1) as u64)
            })
        })
        .unwrap_or(60)
        .clamp(1, 86_400)
}

fn record_rate_limit(report: &mut SyncReport, base: &str, wait: u64) {
    let deadline = Instant::now() + Duration::from_secs(wait);
    let mut current = RETRY_NOT_BEFORE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let not_before = current
        .as_ref()
        .filter(|(origin, _, _)| origin == base)
        .map_or(deadline, |(_, previous, _)| (*previous).max(deadline));
    let attempts = current
        .as_ref()
        .filter(|(origin, _, _)| origin == base)
        .map_or(0, |(_, _, attempts)| *attempts);
    *current = Some((base.to_string(), not_before, attempts));
    report.retry_after_secs = Some(wait);
    report.errors.push(format!("服务器限流，{wait} 秒后重试"));
}

fn cooldown_remaining(base: &str) -> Option<u64> {
    let current = RETRY_NOT_BEFORE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    current
        .as_ref()
        .filter(|(origin, _, _)| origin == base)
        .and_then(|(_, deadline, _)| deadline.checked_duration_since(Instant::now()))
        .map(|remaining| remaining.as_secs().saturating_add(1))
}

fn record_transient_failure(report: &mut SyncReport, base: &str, reason: impl Into<String>) {
    let mut current = RETRY_NOT_BEFORE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let attempts = current
        .as_ref()
        .filter(|(origin, _, _)| origin == base)
        .map_or(0, |(_, _, attempts)| *attempts);
    let wait = (5u64 << attempts.min(4)).min(60);
    *current = Some((
        base.to_owned(),
        Instant::now() + Duration::from_secs(wait),
        attempts.saturating_add(1),
    ));
    report.retry_after_secs = Some(wait);
    report
        .errors
        .push(format!("{}；{wait} 秒后重试", reason.into()));
}

fn auth_status(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN
}
fn record_auth_rejected(report: &mut SyncReport) {
    report.auth_rejected = true;
    report
        .errors
        .push("服务器拒绝凭据，请更新登录信息后重试".into());
}
fn reset_retry(base: &str) {
    let mut state = RETRY_NOT_BEFORE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if state.as_ref().is_some_and(|(origin, _, _)| origin == base) {
        *state = None;
    }
}

fn fetch_manifest(
    client: &reqwest::blocking::Client,
    base: &str,
    token: &str,
    report: &mut SyncReport,
) -> Result<Option<ServerList>, String> {
    let response = match client
        .get(format!("{base}/articles"))
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
        .send()
    {
        Ok(response) => response,
        Err(error) => {
            record_transient_failure(report, base, format!("连接服务器失败：{error}"));
            return Ok(None);
        }
    };
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        record_rate_limit(report, base, retry_after(&response));
        return Ok(None);
    }
    if auth_status(response.status()) {
        record_auth_rejected(report);
        return Ok(None);
    }
    if response.status().is_server_error() {
        record_transient_failure(
            report,
            base,
            format!("服务器暂不可用：{}", response.status()),
        );
        return Ok(None);
    }
    response
        .error_for_status()
        .map_err(|error| format!("服务器拒绝访问（检查 token）：{error}"))?
        .json()
        .map(Some)
        .map_err(|error| error.to_string())
}

// The existing URL-based article sync API has no note revision protocol.
// Do not transmit local note identifiers/context or fetch remote note URLs.
fn article_sync_eligible(article: &ReadingArticle) -> bool {
    article.kind != "note" && !article.url.starts_with("note://")
}

fn context_json(input: &todo_core::ReadingContext) -> serde_json::Value {
    serde_json::json!({
        "saved_reason": input.saved_reason,
        "focus_questions": input.focus_questions,
        "revisit_condition": input.revisit_condition,
        "personal_notes": input.personal_notes,
        "revisit_type": input.revisit_type,
    })
}

pub fn run(store: &ReadingStore, base: &str, token: &str) -> Result<SyncReport, String> {
    run_with_progress(store, base, token, &|_| {})
}

/// 与 [`run`] 相同，但在阶段切换和每篇下行前后回调进度；下行是并发的，
/// 回调可能从多个 worker 线程触发（`F` 需为 `Sync`）。
pub fn run_with_progress<F>(
    store: &ReadingStore,
    base: &str,
    token: &str,
    on_progress: &F,
) -> Result<SyncReport, String>
where
    F: Fn(SyncProgress) + Sync + ?Sized,
{
    let _guard = match SYNC_LOCK.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::WouldBlock) => {
            return Ok(SyncReport {
                skipped: true,
                ..SyncReport::default()
            })
        }
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
    };
    CANCEL.store(false, Ordering::SeqCst);
    let base = base.trim().trim_end_matches('/');
    if let Some(wait) = cooldown_remaining(base) {
        return Ok(SyncReport {
            retry_after_secs: Some(wait),
            errors: vec![format!("服务器暂缓同步，{wait} 秒后重试")],
            ..SyncReport::default()
        });
    }

    let client = todo_core::http_client_builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let mut report = SyncReport::default();

    on_progress(SyncProgress {
        stage: "reconcile",
        done: 0,
        total: 0,
        label: "读取服务器清单".into(),
    });
    if cancelled() {
        report.cancelled = true;
        return Ok(report);
    }
    let Some(server_list) = fetch_manifest(&client, base, token, &mut report)? else {
        return Ok(report);
    };
    if cancelled() {
        report.cancelled = true;
        return Ok(report);
    }
    let create_only = server_list.capabilities.create_only_links;
    let mut server: HashMap<String, ReadingArticle> = server_list
        .articles
        .into_iter()
        .filter(article_sync_eligible)
        .map(|article| (article.url.clone(), article))
        .collect();

    let local_list = store.list().map_err(|error| error.to_string())?;
    let local: HashMap<String, ReadingArticle> = local_list
        .into_iter()
        .filter(article_sync_eligible)
        .map(|article| (article.url.clone(), article))
        .collect();

    // Distinct devices may legitimately have different save times. Missing URL
    // alone warrants a POST; timestamp mismatch is never a repair signal.
    let mut local_only: Vec<&ReadingArticle> = local
        .values()
        .filter(|article| !server.contains_key(&article.url))
        .collect();
    let mut posted = false;
    local_only.sort_by_key(|article| std::cmp::Reverse(article.added_at));
    for (index, article) in local_only.iter().enumerate() {
        if cancelled() {
            report.cancelled = true;
            break;
        }
        on_progress(SyncProgress {
            stage: "push",
            done: index,
            total: local_only.len(),
            label: article.url.clone(),
        });
        if cancelled() {
            report.cancelled = true;
            return Ok(report);
        }
        let url = &article.url;
        let detail = match store.get(&article.id) {
            Ok(detail) => detail,
            Err(error) => {
                report.errors.push(format!("读取本地 {url}：{error}"));
                continue;
            }
        };
        // A legacy server may race another device and blindly overwrite
        // context on duplicate creation. Only send creation context when the
        // manifest explicitly promises atomic create-only semantics.
        let mut body = serde_json::json!({ "url": url, "addedAt": detail.article.added_at });
        if create_only {
            body["context"] = context_json(&detail.context);
        }
        let outcome = client
            .post(format!("{base}/links"))
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
            .json(&body)
            .send();
        match outcome {
            Ok(response) if response.status().is_success() => {
                posted = true;
                if !create_only || response.status() == reqwest::StatusCode::CREATED {
                    report.pushed += 1;
                }
            }
            Ok(response) if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                record_rate_limit(&mut report, base, retry_after(&response));
                return Ok(report);
            }
            Ok(response) if auth_status(response.status()) => {
                record_auth_rejected(&mut report);
                return Ok(report);
            }
            Ok(response) if response.status().is_server_error() => {
                record_transient_failure(
                    &mut report,
                    base,
                    format!("上行 {url}：{}", response.status()),
                );
                return Ok(report);
            }
            Ok(response) => {
                report
                    .errors
                    .push(format!("上行 {url}：{}", response.status()));
            }
            Err(error) => {
                record_transient_failure(&mut report, base, format!("上行 {url}：{error}"));
                return Ok(report);
            }
        }
    }

    if cancelled() || report.cancelled {
        report.cancelled = true;
        return Ok(report);
    }
    // An acknowledged push invalidates the manifest used to plan it.
    // Fetch once, not once per article. Local parsing can also finish during
    // either phase, so use a fresh local snapshot before planning the pull.
    if posted {
        let Some(latest) = fetch_manifest(&client, base, token, &mut report)? else {
            return Ok(report);
        };
        server = latest
            .articles
            .into_iter()
            .filter(article_sync_eligible)
            .map(|article| (article.url.clone(), article))
            .collect();
    }
    if cancelled() {
        report.cancelled = true;
        return Ok(report);
    }
    let local: HashMap<String, ReadingArticle> = store
        .list()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(article_sync_eligible)
        .map(|article| (article.url.clone(), article))
        .collect();
    let mut pending: Vec<&ReadingArticle> = server
        .values()
        .filter(|article| match local.get(&article.url) {
            None => true,
            Some(existing) => {
                existing.word_count == 0 && existing.parse_status != "ok" && article.word_count > 0
            }
        })
        .collect();
    pending.sort_by_key(|article| std::cmp::Reverse(article.added_at));

    let pulled = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let rate_limited = AtomicU64::new(0);
    let disconnected = AtomicBool::new(false);
    let auth_rejected = AtomicBool::new(false);
    let pull_errors = Mutex::new(Vec::new());
    let workers = pending.len().min(MAX_PULL_WORKERS);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if cancelled() {
                    stopped.store(true, Ordering::SeqCst);
                    return;
                }
                if rate_limited.load(Ordering::Acquire) > 0
                    || disconnected.load(Ordering::Acquire)
                    || auth_rejected.load(Ordering::Acquire)
                {
                    return;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(article) = pending.get(index) else {
                    return;
                };
                let url = &article.url;
                on_progress(SyncProgress {
                    stage: "pull",
                    done: completed.load(Ordering::Relaxed),
                    total: pending.len(),
                    label: if article.title.is_empty() {
                        article.url.clone()
                    } else {
                        article.title.clone()
                    },
                });
                if cancelled() {
                    stopped.store(true, Ordering::SeqCst);
                    return;
                }
                if rate_limited.load(Ordering::Acquire) > 0
                    || disconnected.load(Ordering::Acquire)
                    || auth_rejected.load(Ordering::Acquire)
                {
                    return;
                }
                let detail: ReadingArticleDetail = match client
                    .get(format!("{base}/articles/{}", article.id))
                    .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
                    .send()
                {
                    Ok(response) if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                        rate_limited.fetch_max(retry_after(&response), Ordering::AcqRel);
                        return;
                    }
                    Ok(response) if auth_status(response.status()) => {
                        auth_rejected.store(true, Ordering::Release);
                        return;
                    }
                    Ok(response) if response.status().is_server_error() => {
                        disconnected.store(true, Ordering::Release);
                        pull_errors
                            .lock()
                            .unwrap()
                            .push(format!("下行 {url}：{}", response.status()));
                        return;
                    }
                    Ok(response) => match response.error_for_status() {
                        Ok(response) => match response.json() {
                            Ok(detail) => detail,
                            Err(error) => {
                                pull_errors
                                    .lock()
                                    .unwrap()
                                    .push(format!("下行 {url}：{error}"));
                                continue;
                            }
                        },
                        Err(error) => {
                            pull_errors.lock().unwrap().push(format!(
                                "下行 {url}：{}",
                                error.status().unwrap_or_default()
                            ));
                            continue;
                        }
                    },
                    Err(error) => {
                        disconnected.store(true, Ordering::Release);
                        pull_errors
                            .lock()
                            .unwrap()
                            .push(format!("下行 {url}：{error}"));
                        return;
                    }
                };
                if cancelled() {
                    stopped.store(true, Ordering::SeqCst);
                    return;
                }
                match store.save_pulled_with_outcome(&detail, base, Some(token)) {
                    Ok(PullOutcome::Applied(_, true)) => {
                        pulled.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(PullOutcome::Applied(_, false)) => {}
                    Ok(PullOutcome::Interrupted(reason)) => {
                        match reason {
                            PullInterruption::RateLimited(delay) => {
                                rate_limited.fetch_max(delay, Ordering::AcqRel);
                            }
                            PullInterruption::AuthRejected => {
                                auth_rejected.store(true, Ordering::Release);
                            }
                            PullInterruption::Disconnected => {
                                disconnected.store(true, Ordering::Release);
                            }
                        }
                        return;
                    }
                    Err(error) => {
                        pull_errors
                            .lock()
                            .unwrap()
                            .push(format!("入库 {url}：{error}"));
                        continue;
                    }
                }
                completed.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    report.pulled = pulled.load(Ordering::Relaxed);
    report.cancelled = stopped.load(Ordering::SeqCst);
    report.errors.extend(pull_errors.into_inner().unwrap());
    let retry = rate_limited.load(Ordering::Acquire);
    if auth_rejected.load(Ordering::Acquire) {
        record_auth_rejected(&mut report);
    } else if retry > 0 {
        record_rate_limit(&mut report, base, retry);
    } else if disconnected.load(Ordering::Acquire) {
        record_transient_failure(&mut report, base, "下行连接中断或服务器暂不可用");
    } else if report.errors.is_empty() && !report.cancelled {
        reset_retry(base);
    }

    if !report.cancelled && !report.auth_rejected && report.retry_after_secs.is_none() {
        on_progress(SyncProgress {
            stage: "done",
            done: pending.len(),
            total: pending.len(),
            label: String::new(),
        });
    }

    if report.errors.len() > 5 {
        report.errors.truncate(5);
        report.errors.push("……（其余错误已省略）".to_string());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `run` 共用进程级 `SYNC_LOCK`（生产语义是「同一时刻只跑一轮同步」）。
    /// 测试并行执行时，另一个测试占着闸门会让这一轮合法地返回 `skipped`，
    /// 断言就随机失败；这里用测试级互斥把同模块的同步用例串起来。
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn test_serial() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn a_second_sync_is_skipped_while_one_is_running() {
        let _serial = test_serial();
        let guard = SYNC_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        // 先到的那轮还占着闸门：这一轮必须直接返回，不碰网络。
        let report = run(&store, "http://127.0.0.1:9", "token").unwrap();
        assert!(report.skipped);
        assert_eq!(report.pulled, 0);
        assert_eq!(report.pushed, 0);
        drop(guard);
    }

    #[test]
    fn sync_local_note_never_leaves_device() {
        use std::io::{Read, Write};
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        let note = store.note_append("# 本机私有\n\n不发送").unwrap();
        let mut remote_note = server_article_json(99);
        remote_note["kind"] = serde_json::json!("note");
        remote_note["url"] = serde_json::json!("note://not-local");
        let body = serde_json::json!({"articles":[remote_note]}).to_string();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0; 1];
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
                assert!(request.len() < 16384);
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
            assert!(String::from_utf8(request)
                .unwrap()
                .starts_with("GET /articles "));
            // Drop the synthetic listener: if the client tries a second request,
            // its report must contain an error, which the test rejects.
        });
        let report = run(&store, &format!("http://{address}"), "synthetic-token").unwrap();
        server.join().unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!((report.pushed, report.pulled), (0, 0));
        assert_eq!(store.get(&note.article.id).unwrap().markdown, note.markdown);
        assert_eq!(store.list().unwrap().len(), 1);
    }

    // Deterministic finite local HTTP script: every expected request is
    // observed, including JSON body, without contacting an original article.
    fn scripted_server(
        steps: Vec<(String, String, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (expected, status, body) in steps {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error)
                            if error.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(5))
                        }
                        Err(error) => panic!("missing HTTP request {expected}: {error}"),
                    }
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut bytes = Vec::new();
                loop {
                    let mut buffer = [0u8; 4096];
                    let len = stream.read(&mut buffer).unwrap();
                    assert!(len > 0);
                    bytes.extend_from_slice(&buffer[..len]);
                    if let Some(split) = bytes.windows(4).position(|x| x == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&bytes[..split]);
                        let content_len = head
                            .lines()
                            .find_map(|line| {
                                let (key, value) = line.split_once(':')?;
                                if key.eq_ignore_ascii_case("content-length") {
                                    value.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        if bytes.len() >= split + 4 + content_len {
                            break;
                        }
                    }
                }
                let request = String::from_utf8(bytes).unwrap();
                assert!(
                    request.starts_with(&expected),
                    "unexpected HTTP request: {request}"
                );
                requests.push(request);
                let extra = if status.starts_with("429") {
                    "Retry-After: 9\r\n"
                } else {
                    ""
                };
                write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
            requests
        });
        (base, worker)
    }

    fn stub_json(index: usize, timestamp: i64) -> serde_json::Value {
        let mut item = server_article_json(index);
        item["added_at"] = timestamp.into();
        item["word_count"] = 0.into();
        item["parse_status"] = "failed".into();
        item
    }
    fn manifest_json(rows: Vec<serde_json::Value>, capable: bool) -> String {
        let mut manifest = serde_json::json!({"articles":rows});
        if capable {
            manifest["syncCapabilities"] =
                serde_json::json!({"createOnlyLinks":true,"addedAtOnCreate":true});
        }
        manifest.to_string()
    }
    fn step(request: &str, status: &str, body: String) -> (String, String, String) {
        (request.into(), status.into(), body)
    }

    #[test]
    fn legacy_server_ignoring_added_at_converges_without_reposting_or_context() {
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let existing = store
            .add_failed_with("https://example.com/pull/0", Some(2000))
            .unwrap();
        let new = store
            .add_failed_with("https://example.com/pull/1", Some(3000))
            .unwrap();
        store
            .update_context(
                &new.article.id,
                &todo_core::ReadingContextInput {
                    personal_notes: "本机备注".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let old = manifest_json(vec![stub_json(0, 1000)], false);
        let current = manifest_json(vec![stub_json(0, 1000), stub_json(1, 9999)], false);
        let (base, worker) = scripted_server(vec![
            step("GET /articles ", "200 OK", old),
            step("POST /links ", "201 Created", "{}".into()),
            step("GET /articles ", "200 OK", current.clone()),
            step("GET /articles ", "200 OK", current),
        ]);
        let first = run(&store, &base, "token").unwrap();
        assert_eq!((first.pushed, first.pulled), (1, 0));
        assert!(first.errors.is_empty(), "{:?}", first.errors);
        let second = run(&store, &base, "token").unwrap();
        assert_eq!((second.pushed, second.pulled), (0, 0));
        let requests = worker.join().unwrap();
        let (_, body) = requests[1].split_once("\r\n\r\n").unwrap();
        let payload: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(payload["url"], new.article.url);
        assert_eq!(payload["addedAt"], 3000);
        assert!(
            payload.get("context").is_none(),
            "old server cannot safely accept create-only context"
        );
        assert_eq!(
            store.get(&existing.article.id).unwrap().article.added_at,
            2000
        );
        let new = store.get(&new.article.id).unwrap();
        assert_eq!(new.article.added_at, 3000);
        assert_eq!(new.context.personal_notes, "本机备注");
    }

    #[test]
    fn capable_server_fresh_manifest_after_push_fills_stub_without_rewriting_time() {
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let local = store
            .add_failed_with("https://example.com/pull/0", Some(3210))
            .unwrap();
        let full = manifest_json(vec![server_article_json(0)], true);
        let (base, worker) = scripted_server(vec![
            step("GET /articles ", "200 OK", manifest_json(vec![], true)),
            step("POST /links ", "201 Created", "{}".into()),
            step("GET /articles ", "200 OK", full.clone()),
            step(
                "GET /articles/srv00000 ",
                "200 OK",
                server_detail_json(0).to_string(),
            ),
            step("GET /articles ", "200 OK", full),
        ]);
        let first = run(&store, &base, "token").unwrap();
        assert_eq!((first.pushed, first.pulled), (1, 1), "{:?}", first.errors);
        let second = run(&store, &base, "token").unwrap();
        assert_eq!((second.pushed, second.pulled), (0, 0));
        let requests = worker.join().unwrap();
        let payload: serde_json::Value =
            serde_json::from_str(requests[1].split_once("\r\n\r\n").unwrap().1).unwrap();
        assert!(payload.get("context").is_some());
        let filled = store.get(&local.article.id).unwrap();
        assert_eq!(filled.article.added_at, 3210);
        assert!(filled.article.word_count > 0);
    }

    #[test]
    fn manifest_429_defers_manual_retry_without_another_request() {
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let (base, worker) = scripted_server(vec![step(
            "GET /articles ",
            "429 Too Many Requests",
            "{}".into(),
        )]);
        let report = run(&store, &base, "token").unwrap();
        assert_eq!(report.retry_after_secs, Some(9));
        worker.join().unwrap();
        let retry = run(&store, &base, "token").unwrap();
        assert!(retry.retry_after_secs.unwrap() >= 8);
        assert_eq!((retry.pushed, retry.pulled), (0, 0));
        reset_retry(&base);
    }

    #[test]
    fn image_429_stops_round_without_committing_partial_body() {
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let mut detail = server_detail_json(0);
        detail["content_html"] = r#"<p>完整正文</p><img src="images/1.jpg">"#.into();
        let (base, worker) = scripted_server(vec![
            step(
                "GET /articles ",
                "200 OK",
                manifest_json(vec![server_article_json(0)], true),
            ),
            step("GET /articles/srv00000 ", "200 OK", detail.to_string()),
            step(
                "GET /images/srv00000/1.jpg ",
                "429 Too Many Requests",
                "{}".into(),
            ),
        ]);
        let report = run(&store, &base, "token").unwrap();
        assert_eq!(report.retry_after_secs, Some(9));
        assert_eq!(report.pulled, 0);
        assert!(store.list().unwrap().is_empty());
        worker.join().unwrap();
        assert!(
            run(&store, &base, "token")
                .unwrap()
                .retry_after_secs
                .unwrap()
                >= 8
        );
        reset_retry(&base);
    }

    #[test]
    fn server_failure_stops_push_batch_and_backs_off() {
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        for index in 0..3 {
            store
                .add_failed_with(
                    &format!("https://example.com/pull/{index}"),
                    Some(index as i64 + 1),
                )
                .unwrap();
        }
        let (base, worker) = scripted_server(vec![
            step("GET /articles ", "200 OK", manifest_json(vec![], false)),
            step("POST /links ", "503 Unavailable", "{}".into()),
        ]);
        let report = run(&store, &base, "token").unwrap();
        assert_eq!(report.retry_after_secs, Some(5));
        assert_eq!(report.pushed, 0);
        worker.join().unwrap();
        let retry = run(&store, &base, "token").unwrap();
        assert!(retry.retry_after_secs.unwrap() >= 4);
        reset_retry(&base);
    }

    #[test]
    fn invalid_credentials_do_not_schedule_transient_retry() {
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let (base, worker) = scripted_server(vec![step(
            "GET /articles ",
            "401 Unauthorized",
            "{}".into(),
        )]);
        let report = run(&store, &base, "token").unwrap();
        assert!(report.auth_rejected);
        assert!(report.retry_after_secs.is_none());
        assert_eq!((report.pushed, report.pulled), (0, 0));
        worker.join().unwrap();
    }

    #[test]
    fn cancellation_before_manifest_avoids_network() {
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let report = run_with_progress(&store, "http://127.0.0.1:9", "token", &|progress| {
            if progress.stage == "reconcile" {
                cancel();
            }
        })
        .unwrap();
        assert!(report.cancelled);
        assert!(report.errors.is_empty());
        assert_eq!((report.pushed, report.pulled), (0, 0));
    }

    fn server_article_json(index: usize) -> serde_json::Value {
        serde_json::json!({
            "id": format!("srv{index:05}"),
            "url": format!("https://example.com/pull/{index}"),
            "title": format!("并发 {index}"),
            "site_name": "example",
            "excerpt": "",
            "byline": null,
            "cover_path": null,
            "word_count": 100,
            "reading_minutes": 1,
            "added_at": 1_700_000_000_000i64 + index as i64,
            "last_opened_at": null,
            "progress_percent": 0,
            "progress_anchor": null,
            "read_at": null,
            "annotation_count": 0,
            "parse_status": "ok",
            "parse_error": ""
        })
    }

    fn server_detail_json(index: usize) -> serde_json::Value {
        serde_json::json!({
            "id": format!("srv{index:05}"),
            "url": format!("https://example.com/pull/{index}"),
            "title": format!("并发 {index}"),
            "site_name": "example",
            "excerpt": "",
            "byline": null,
            "cover_path": null,
            "word_count": 100,
            "reading_minutes": 1,
            "added_at": 1_700_000_000_000i64 + index as i64,
            "last_opened_at": null,
            "progress_percent": 0,
            "progress_anchor": null,
            "read_at": null,
            "annotation_count": 0,
            "parse_status": "ok",
            "parse_error": "",
            "content_html": format!("<p>正文 {index}</p>"),
            "markdown": null,
            "image_dir": "",
            "annotations": []
        })
    }

    /// 并发下拉：worker 池必须把每篇详情拉且只拉一次，第二轮零变更。
    #[test]
    fn concurrent_pull_fetches_each_detail_exactly_once() {
        use std::io::{Read, Write};

        let _serial = test_serial();
        const COUNT: usize = 6;
        let detail_hits: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut buffer = [0u8; 2048];
                let Ok(read) = stream.read(&mut buffer) else {
                    return;
                };
                let request = String::from_utf8_lossy(&buffer[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let (status, body) = if path == "/articles" {
                    let items: Vec<String> = (0..COUNT)
                        .map(|index| server_article_json(index).to_string())
                        .collect();
                    ("200 OK", format!(r#"{{"articles":[{}]}}"#, items.join(",")))
                } else if let Some(id) = path.strip_prefix("/articles/") {
                    match id.trim_start_matches("srv").parse::<usize>() {
                        Ok(index) => {
                            detail_hits.fetch_add(1, Ordering::Relaxed);
                            ("200 OK", server_detail_json(index).to_string())
                        }
                        Err(_) => ("404 Not Found", r#"{"error":"not found"}"#.to_string()),
                    }
                } else {
                    ("404 Not Found", r#"{"error":"not found"}"#.to_string())
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        let base = format!("http://{address}");

        let cold = run(&store, &base, "token").unwrap();
        assert_eq!(cold.pulled, COUNT, "冷同步应拉完全部：{:?}", cold.errors);
        assert_eq!(cold.errors.len(), 0);
        assert_eq!(
            detail_hits.load(Ordering::Relaxed),
            COUNT,
            "每篇详情拉且只拉一次"
        );
        let rows = store.list().unwrap();
        assert_eq!(rows.len(), COUNT);
        assert!(rows
            .iter()
            .all(|row| row.word_count > 0 && row.parse_status == "ok"));

        let warm = run(&store, &base, "token").unwrap();
        assert_eq!(warm.pulled, 0, "第二轮不该再下行");
        assert_eq!(
            detail_hits.load(Ordering::Relaxed),
            COUNT,
            "第二轮零详情请求"
        );
    }

    /// 对着真实服务器跑两轮：第一轮把远端库拉进空目录，第二轮应该零变更且
    /// 在秒级完成。默认忽略，验收时用环境变量打开：
    ///
    /// ```text
    /// TODO_SYNC_BASE=https://todo-sync.apikv.com TODO_SYNC_TOKEN=*** \
    ///   cargo test -p todo-desktop live_sync_reuses_server_bodies -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore]
    fn live_sync_reuses_server_bodies() {
        let (Ok(base), Ok(token)) = (
            std::env::var("TODO_SYNC_BASE"),
            std::env::var("TODO_SYNC_TOKEN"),
        ) else {
            eprintln!("TODO_SYNC_BASE / TODO_SYNC_TOKEN 未设置，跳过");
            return;
        };
        if base.trim().is_empty() || token.trim().is_empty() {
            eprintln!("TODO_SYNC_BASE / TODO_SYNC_TOKEN 为空，跳过");
            return;
        }
        let _serial = test_serial();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));

        let started = std::time::Instant::now();
        let cold = run(&store, &base, &token).unwrap();
        let cold_elapsed = started.elapsed();

        let started = std::time::Instant::now();
        let warm = run(&store, &base, &token).unwrap();
        let warm_elapsed = started.elapsed();
        println!(
            "cold: {cold_elapsed:?} pulled={} pushed={} errors={:?}",
            cold.pulled, cold.pushed, cold.errors
        );
        println!(
            "warm: {warm_elapsed:?} pulled={} pushed={} errors={:?}",
            warm.pulled, warm.pushed, warm.errors
        );

        assert_eq!(warm.pulled, 0, "第二轮不该再下行");
        assert_eq!(warm.pushed, 0, "第二轮不该再上行");
        assert!(
            warm_elapsed < Duration::from_secs(5),
            "无变更的同步耗时 {warm_elapsed:?}，应在一秒级"
        );
        assert_eq!(warm.errors.len(), 0, "第二轮不该有错误");
    }
}
