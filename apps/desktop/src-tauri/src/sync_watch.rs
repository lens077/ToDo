//! SSE 驱动的自动对账与离线重试（v1.1）。
//!
//! 服务器 `GET /stream` 在每次变更后推一个 `change` 事件。这里保持一条长连接：
//! 连上（或重连上）先跑一次全量对账——离线期间本地写入的条目就是在这个时刻
//! 被推上服务器的，所以不需要额外的写入队列；之后的事件合并为尾沿对账。
//!
//! 连不上时按 5s → 10s → … → 60s 退避重试，并把状态推给界面。对账本身仍是
//! `sync::run` 的全量模型，重复执行是幂等的。

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::sync;

/// 重连退避的起点与上限。
const BACKOFF_START: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// 两次对账之间的最小间隔：服务器「保存 + 后台解析完成」会在毫秒级连推两个
/// 事件，合并为一次尾沿对账，而不是丢弃最后一次通知。
const MIN_SYNC_GAP: Duration = Duration::from_secs(1);
const STOP_POLL: Duration = Duration::from_millis(250);

/// 自动同步的连接状态，事件名 `reading://link`。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    /// 没有配置服务器 / token。
    Idle,
    Connecting,
    Online,
    Offline,
}

#[derive(Clone, Debug, Serialize)]
pub struct LinkStatus {
    pub state: LinkState,
    /// 离线时距离下次重试的秒数；在线时为 0。
    pub retry_in: u64,
    pub error: Option<String>,
}

impl Default for LinkStatus {
    fn default() -> Self {
        Self {
            state: LinkState::Idle,
            retry_in: 0,
            error: None,
        }
    }
}

#[derive(Clone)]
struct Config {
    base: String,
    token: String,
}

/// 自动同步的共享状态：代次用来让旧线程在新配置生效后自行退出。
pub struct SyncWatchState {
    generation: Arc<AtomicU64>,
    status: Arc<Mutex<LinkStatus>>,
}

impl Default for SyncWatchState {
    fn default() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            status: Arc::new(Mutex::new(LinkStatus::default())),
        }
    }
}

fn backoff_next(current: Duration) -> Duration {
    (current * 2).min(BACKOFF_MAX)
}

fn is_change_event(line: &str) -> bool {
    line.starts_with("data:")
}

/// 启动（或按新配置重启）自动同步。前端在配置完整时调用；重复调用是安全的，
/// 旧线程会在下一次检查代次时退出。
#[tauri::command]
pub fn reading_sync_watch_start(
    state: State<'_, SyncWatchState>,
    app: AppHandle,
    base: String,
    token: String,
) -> Result<(), String> {
    let base = base.trim().trim_end_matches('/').to_string();
    let token = token.trim().to_string();
    if base.is_empty() || token.is_empty() {
        return Err("需要服务器地址和 token".to_string());
    }

    let mine = state.generation.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut status = state
            .status
            .lock()
            .map_err(|_| "sync status lock is poisoned".to_string())?;
        *status = LinkStatus {
            state: LinkState::Connecting,
            retry_in: 0,
            error: None,
        };
    }
    let _ = app.emit(
        "reading://link",
        LinkStatus {
            state: LinkState::Connecting,
            retry_in: 0,
            error: None,
        },
    );

    let generation = state.generation.clone();
    let status = state.status.clone();
    let config = Config { base, token };
    std::thread::Builder::new()
        .name("todo-sync-watch".to_string())
        .spawn(move || run(app, config, generation, mine, status))
        .map_err(|error| format!("无法启动同步线程：{error}"))?;
    Ok(())
}

/// 停止自动同步（界面断开配置时调用）。
#[tauri::command]
pub fn reading_sync_watch_stop(state: State<'_, SyncWatchState>) -> Result<(), String> {
    state.generation.fetch_add(1, Ordering::SeqCst);
    let mut status = state
        .status
        .lock()
        .map_err(|_| "sync status lock is poisoned".to_string())?;
    *status = LinkStatus::default();
    Ok(())
}

#[tauri::command]
pub fn reading_sync_watch_status(state: State<'_, SyncWatchState>) -> Result<LinkStatus, String> {
    state
        .status
        .lock()
        .map(|status| status.clone())
        .map_err(|_| "sync status lock is poisoned".to_string())
}

fn publish(app: &AppHandle, status: &Arc<Mutex<LinkStatus>>, next: LinkStatus) {
    let _ = app.emit("reading://link", next.clone());
    if let Ok(mut current) = status.lock() {
        *current = next;
    }
}

fn stale(generation: &Arc<AtomicU64>, mine: u64) -> bool {
    generation.load(Ordering::SeqCst) != mine
}

/// A one-slot channel keeps a single dirty notification while reconciliation is
/// running. Multiple changes carry no additional information: each run reads the
/// entire latest server state.
fn request_reconcile(changes: &SyncSender<()>) -> bool {
    match changes.try_send(()) {
        Ok(()) | Err(TrySendError::Full(())) => true,
        Err(TrySendError::Disconnected(())) => false,
    }
}

struct ReconcileSchedule {
    pending: bool,
    not_before: Instant,
}

impl ReconcileSchedule {
    fn new(now: Instant) -> Self {
        Self {
            pending: false,
            not_before: now,
        }
    }

    fn request(&mut self) {
        self.pending = true;
    }

    fn take_due(&mut self, now: Instant) -> bool {
        if !self.pending || now < self.not_before {
            return false;
        }
        self.pending = false;
        true
    }

    fn finished(&mut self, now: Instant, busy: bool) {
        self.not_before = now + MIN_SYNC_GAP;
        // A busy sync did not read the server at all; it must not consume the
        // notification. Retry after the normal throttle rather than spin.
        self.pending |= busy;
    }

    fn rate_limited(&mut self, now: Instant, delay: Duration) {
        self.not_before = now + delay.max(MIN_SYNC_GAP);
        self.pending = true;
    }

    fn wait(&self, now: Instant) -> Duration {
        if self.pending {
            self.not_before
                .saturating_duration_since(now)
                .min(STOP_POLL)
        } else {
            STOP_POLL
        }
    }
}

/// Keep the timer separate from the blocking SSE read. An idle stream must not
/// postpone the last change indefinitely, and stop/restart must retire pending
/// work even when no new event arrives.
fn reconcile_pending<F>(
    changes: Receiver<()>,
    generation: &Arc<AtomicU64>,
    mine: u64,
    mut reconcile: F,
) where
    F: FnMut() -> (bool, Option<Duration>, bool),
{
    let mut schedule = ReconcileSchedule::new(Instant::now());
    loop {
        if stale(generation, mine) {
            return;
        }
        match changes.try_recv() {
            Ok(()) => schedule.request(),
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }
        if schedule.take_due(Instant::now()) {
            if stale(generation, mine) {
                return;
            }
            let (busy, retry_after, auth_rejected) = reconcile();
            if auth_rejected {
                return;
            }
            if let Some(delay) = retry_after {
                schedule.rate_limited(Instant::now(), delay);
            } else {
                schedule.finished(Instant::now(), busy);
            }
            continue;
        }
        match changes.recv_timeout(schedule.wait(Instant::now())) {
            Ok(()) => schedule.request(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn run(
    app: AppHandle,
    config: Config,
    generation: Arc<AtomicU64>,
    mine: u64,
    status: Arc<Mutex<LinkStatus>>,
) {
    let client = match todo_core::http_client_builder()
        .connect_timeout(Duration::from_secs(10))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            publish(
                &app,
                &status,
                LinkStatus {
                    state: LinkState::Offline,
                    retry_in: BACKOFF_MAX.as_secs(),
                    error: Some(error.to_string()),
                },
            );
            return;
        }
    };
    // The SSE reader only sends change notifications; reconciliations have a
    // dedicated, generation-bound worker with a trailing timer.
    let (changes, pending) = mpsc::sync_channel(1);
    let worker_app = app.clone();
    let worker_config = config.clone();
    let worker_generation = generation.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("todo-sync-reconcile".to_string())
        .spawn(move || {
            reconcile_pending(pending, &worker_generation, mine, || {
                reconcile(&worker_app, &worker_config)
            })
        })
    {
        publish(
            &app,
            &status,
            LinkStatus {
                state: LinkState::Offline,
                retry_in: BACKOFF_MAX.as_secs(),
                error: Some(error.to_string()),
            },
        );
        return;
    }
    let mut backoff = BACKOFF_START;

    loop {
        if stale(&generation, mine) {
            return;
        }
        let response = client
            .get(format!("{}/stream", config.base))
            .header(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {}", config.token),
            )
            .send();

        match response {
            Ok(response) if response.status().is_success() => {
                backoff = BACKOFF_START;
                publish(
                    &app,
                    &status,
                    LinkStatus {
                        state: LinkState::Online,
                        retry_in: 0,
                        error: None,
                    },
                );
                // 连上的第一件事：把离线期间攒下的本地条目推上去。
                if !request_reconcile(&changes) {
                    return;
                }

                for line in BufReader::new(response).lines() {
                    if stale(&generation, mine) {
                        return;
                    }
                    match line {
                        Ok(line) if is_change_event(&line) => {
                            if !request_reconcile(&changes) {
                                return;
                            }
                        }
                        Ok(_) => {}
                        // 服务器关掉长连接（滚动更新、网关超时）：直接重连。
                        Err(_) => break,
                    }
                }
            }
            Ok(response)
                if response.status() == reqwest::StatusCode::UNAUTHORIZED
                    || response.status() == reqwest::StatusCode::FORBIDDEN =>
            {
                publish(
                    &app,
                    &status,
                    LinkStatus {
                        state: LinkState::Offline,
                        retry_in: 0,
                        error: Some("服务器拒绝凭据，请更新登录信息".into()),
                    },
                );
                return;
            }
            Ok(response) => {
                if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    backoff = Duration::from_secs(sync::retry_after(&response));
                }
                let error = format!("服务器返回 {}", response.status());
                publish(
                    &app,
                    &status,
                    LinkStatus {
                        state: LinkState::Offline,
                        retry_in: backoff.as_secs(),
                        error: Some(error),
                    },
                );
            }
            Err(error) => {
                publish(
                    &app,
                    &status,
                    LinkStatus {
                        state: LinkState::Offline,
                        retry_in: backoff.as_secs(),
                        error: Some(error.to_string()),
                    },
                );
            }
        }

        // 退避等待，期间有新的 start/stop 就立刻退出。
        let slept = std::time::Instant::now();
        while slept.elapsed() < backoff {
            if stale(&generation, mine) {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        backoff = backoff_next(backoff);
    }
}

/// Returns whether sync was busy and any server-mandated retry delay.
fn reconcile(app: &AppHandle, config: &Config) -> (bool, Option<Duration>, bool) {
    let Some(store) = crate::reading::runtime_reading_store() else {
        let _ = app.emit(
            "reading://sync-error",
            "阅读库不可用：无法确定用户主目录".to_string(),
        );
        return (false, None, false);
    };
    let _ = app.emit("reading://sync-start", ());
    match sync::run_with_progress(&store, &config.base, &config.token, &|progress| {
        let _ = app.emit("reading://sync-progress", progress);
    }) {
        Ok(report) => {
            let busy = report.skipped;
            let retry_after = report.retry_after_secs.map(Duration::from_secs);
            let auth_rejected = report.auth_rejected;
            let _ = app.emit("reading://synced", report);
            (busy, retry_after, auth_rejected)
        }
        Err(error) => {
            let _ = app.emit("reading://sync-error", error);
            (false, None, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_change_within_throttle_remains_pending_until_due() {
        let t = Instant::now();
        let mut schedule = ReconcileSchedule::new(t);
        schedule.request();
        assert!(schedule.take_due(t));
        schedule.finished(t, false);
        schedule.request();
        schedule.request();
        assert!(!schedule.take_due(t + Duration::from_millis(500)));
        assert!(schedule.take_due(t + MIN_SYNC_GAP));
        schedule.finished(t + MIN_SYNC_GAP, false);
        assert!(!schedule.take_due(t + Duration::from_secs(20)));
    }

    #[test]
    fn busy_attempt_retries_without_another_event() {
        let t = Instant::now();
        let mut schedule = ReconcileSchedule::new(t);
        schedule.request();
        assert!(schedule.take_due(t));
        schedule.finished(t, true);
        assert!(!schedule.take_due(t + Duration::from_millis(500)));
        assert!(schedule.take_due(t + MIN_SYNC_GAP));
        schedule.finished(t + MIN_SYNC_GAP, false);
        assert!(!schedule.take_due(t + Duration::from_secs(20)));
    }

    #[test]
    fn rate_limit_keeps_pending_and_respects_retry_after() {
        let now = Instant::now();
        let mut schedule = ReconcileSchedule::new(now);
        schedule.request();
        assert!(schedule.take_due(now));
        schedule.rate_limited(now, Duration::from_secs(60));
        schedule.request();
        assert!(!schedule.take_due(now + Duration::from_secs(59)));
        assert!(schedule.take_due(now + Duration::from_secs(60)));
        schedule.finished(now + Duration::from_secs(60), false);
        assert!(!schedule.take_due(now + Duration::from_secs(120)));
    }

    #[test]
    fn actual_worker_keeps_trailing_event_while_first_sync_runs() {
        let generation = Arc::new(AtomicU64::new(1));
        let worker_generation = generation.clone();
        let (changes, pending) = mpsc::sync_channel(1);
        let (started, attempts) = mpsc::channel();
        let (release, finish_first) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut first = true;
            reconcile_pending(pending, &worker_generation, 1, || {
                started.send(()).unwrap();
                if first {
                    first = false;
                    finish_first.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                (false, None, false)
            });
        });
        assert!(request_reconcile(&changes));
        attempts.recv_timeout(Duration::from_secs(5)).unwrap();
        // Both final events arrive while the first full reconciliation is
        // still running. There will be no subsequent server event.
        assert!(request_reconcile(&changes));
        assert!(request_reconcile(&changes));
        release.send(()).unwrap();
        attempts.recv_timeout(Duration::from_secs(5)).unwrap();
        generation.store(2, Ordering::SeqCst);
        drop(changes);
        worker.join().unwrap();
        assert!(attempts.try_recv().is_err());
    }

    #[test]
    fn actual_worker_retries_busy_then_stops_with_generation() {
        let generation = Arc::new(AtomicU64::new(1));
        let worker_generation = generation.clone();
        let (changes, pending) = mpsc::sync_channel(1);
        let (started, attempts) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut first = true;
            reconcile_pending(pending, &worker_generation, 1, || {
                let busy = first;
                first = false;
                started.send(busy).unwrap();
                (busy, None, false)
            });
        });
        assert!(request_reconcile(&changes));
        assert!(attempts.recv_timeout(Duration::from_secs(5)).unwrap());
        assert!(!attempts.recv_timeout(Duration::from_secs(5)).unwrap());
        // No extra SSE notification was sent. Stop retires any later pending work.
        generation.store(2, Ordering::SeqCst);
        let _ = request_reconcile(&changes);
        drop(changes);
        worker.join().unwrap();
        assert!(attempts.try_recv().is_err());
    }

    #[test]
    fn backoff_doubles_until_the_cap() {
        let mut step = BACKOFF_START;
        assert_eq!(step, Duration::from_secs(5));
        step = backoff_next(step);
        assert_eq!(step, Duration::from_secs(10));
        step = backoff_next(step);
        assert_eq!(step, Duration::from_secs(20));
        step = backoff_next(step);
        assert_eq!(step, Duration::from_secs(40));
        step = backoff_next(step);
        assert_eq!(step, Duration::from_secs(60));
        assert_eq!(backoff_next(step), Duration::from_secs(60));
    }

    #[test]
    fn only_sse_data_lines_trigger_a_sync() {
        assert!(is_change_event("data:1"));
        assert!(is_change_event("data: "));
        // 事件名、keep-alive 注释、空行都不该触发。
        assert!(!is_change_event("event: change"));
        assert!(!is_change_event(": keep-alive"));
        assert!(!is_change_event(""));
    }
}
