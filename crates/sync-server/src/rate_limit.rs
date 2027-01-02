//! In-process protection for the small, single-replica sync server. Rate is
//! charged per authenticated subject (never per token/IP); no HTTP request
//! waits in an admission queue. Health checks bypass this module.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use axum::{
    body::{Body, HttpBody},
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    task::{JoinError, JoinHandle},
};
use tokio_stream::StreamExt;

const SUBJECT_CAP: usize = 1024;
const SUBJECT_TTL: Duration = Duration::from_secs(600);
const SWEEP_EVERY: Duration = Duration::from_secs(30);
const HTTP_GLOBAL: usize = 24;
const HTTP_ACCOUNT: usize = 8;
const STREAM_GLOBAL: usize = 64;
const STREAM_ACCOUNT: usize = 4;
// A parse fetches external pages/images and can outlive the HTTP caller.
// Counts below include both running and waiting jobs, not just channel slots.
const PARSE_GLOBAL: usize = 2;
const PARSE_ACCOUNT: usize = 1;
const PARSE_OUTSTANDING: usize = 128;
const PARSE_ACCOUNT_OUTSTANDING: usize = 64;

#[derive(Copy, Clone)]
struct Pace {
    burst: u32,
    interval: Duration,
}

const fn pace(burst: u32, interval_ms: u64) -> Pace {
    Pace {
        burst,
        interval: Duration::from_millis(interval_ms),
    }
}

// [manifest, detail/image, mutation, stream handshake]; a full reconciliation
// pays for the manifest once (twice when pushing), not once per article.
const ACCOUNT: [Pace; 4] = [pace(6, 5000), pace(192, 50), pace(120, 250), pace(6, 10000)];
const GLOBAL: [Pace; 4] = [pace(12, 250), pace(320, 15), pace(192, 40), pace(32, 250)];
const INGRESS: Pace = pace(256, 8); // includes invalid tokens before signature verification

fn class(method: &Method, path: &str) -> usize {
    if method != Method::GET && method != Method::HEAD {
        2
    } else {
        match path {
            "/articles" => 0,
            "/stream" => 3,
            _ => 1,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// Virtual departure time, equivalent to a continuously refilled token bucket.
// A rejected attempt neither consumes a token nor postpones the caller's turn.
#[derive(Clone, Copy)]
struct Bucket(Instant);

impl Bucket {
    fn wait(self, now: Instant, pace: Pace) -> Duration {
        self.0
            .saturating_duration_since(now)
            .saturating_sub(pace.interval * (pace.burst - 1))
    }

    fn charge(&mut self, now: Instant, pace: Pace) {
        self.0 = self.0.max(now) + pace.interval;
    }
}

#[derive(Debug)]
pub(crate) struct Limited(u64);

impl Limited {
    fn duration(wait: Duration) -> Self {
        Self(
            wait.as_secs()
                .saturating_add(u64::from(wait.subsec_nanos() != 0))
                .max(1),
        )
    }
}

impl IntoResponse for Limited {
    fn into_response(self) -> Response {
        (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, self.0.to_string())],
            [(header::CACHE_CONTROL, "no-store")],
            "同步请求过多，请稍后重试。\n",
        )
            .into_response()
    }
}

fn acquire(slots: &Arc<Semaphore>, retry_secs: u64) -> Result<OwnedSemaphorePermit, Limited> {
    slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| Limited(retry_secs))
}

struct Account {
    seen: Instant,
    rates: [Bucket; 4],
    http: Arc<Semaphore>,
    streams: Arc<Semaphore>,
    parser: Arc<Semaphore>,
    parse_ids: Arc<Mutex<HashSet<String>>>,
}

impl Account {
    fn new(now: Instant) -> Self {
        Self {
            seen: now,
            rates: [Bucket(now); 4],
            http: Arc::new(Semaphore::new(HTTP_ACCOUNT)),
            streams: Arc::new(Semaphore::new(STREAM_ACCOUNT)),
            parser: Arc::new(Semaphore::new(PARSE_ACCOUNT)),
            parse_ids: Arc::default(),
        }
    }

    fn idle(&self) -> bool {
        self.http.available_permits() == HTTP_ACCOUNT
            && self.streams.available_permits() == STREAM_ACCOUNT
            && Arc::strong_count(&self.parse_ids) == 1
    }
}

struct Book {
    ingress: Bucket,
    rates: [Bucket; 4],
    accounts: HashMap<String, Account>,
    next_sweep: Instant,
}

impl Book {
    fn account(&mut self, sub: &str, now: Instant) -> Result<&mut Account, Limited> {
        if now >= self.next_sweep {
            self.accounts
                .retain(|_, a| now.saturating_duration_since(a.seen) < SUBJECT_TTL || !a.idle());
            self.next_sweep = now + SWEEP_EVERY;
        }
        if !self.accounts.contains_key(sub) {
            // No LRU eviction: churning new identities cannot reset a busy
            // account's quotas or replace the limits of an open SSE stream.
            if self.accounts.len() >= SUBJECT_CAP {
                return Err(Limited(SWEEP_EVERY.as_secs()));
            }
            self.accounts.insert(sub.to_owned(), Account::new(now));
        }
        Ok(self.accounts.get_mut(sub).expect("account present"))
    }
}

pub(crate) struct SyncLimits {
    book: Mutex<Book>,
    http: Arc<Semaphore>,
    streams: Arc<Semaphore>,
    parser: Arc<Semaphore>,
    admitted_parses: Arc<Semaphore>,
}

impl Default for SyncLimits {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            book: Mutex::new(Book {
                ingress: Bucket(now),
                rates: [Bucket(now); 4],
                accounts: HashMap::new(),
                next_sweep: now + SWEEP_EVERY,
            }),
            http: Arc::new(Semaphore::new(HTTP_GLOBAL)),
            streams: Arc::new(Semaphore::new(STREAM_GLOBAL)),
            parser: Arc::new(Semaphore::new(PARSE_GLOBAL)),
            admitted_parses: Arc::new(Semaphore::new(PARSE_OUTSTANDING)),
        }
    }
}

impl SyncLimits {
    pub(crate) fn try_ingress(&self) -> Result<(), Limited> {
        self.ingress_at(Instant::now())
    }

    fn ingress_at(&self, now: Instant) -> Result<(), Limited> {
        let mut book = lock(&self.book);
        let wait = book.ingress.wait(now, INGRESS);
        if !wait.is_zero() {
            return Err(Limited::duration(wait));
        }
        book.ingress.charge(now, INGRESS);
        Ok(())
    }

    pub(crate) fn try_request(
        &self,
        sub: &str,
        method: &Method,
        path: &str,
    ) -> Result<RequestPermit, Limited> {
        self.request_at(sub, class(method, path), Instant::now())
    }

    fn request_at(&self, sub: &str, kind: usize, now: Instant) -> Result<RequestPermit, Limited> {
        let mut book = lock(&self.book);
        let global_wait = book.rates[kind].wait(now, GLOBAL[kind]);
        if !global_wait.is_zero() {
            // If both budgets are empty, do not advise a retry that the
            // known subject cannot use; never allocate a new subject here.
            let subject_wait = book
                .accounts
                .get(sub)
                .map_or(Duration::ZERO, |a| a.rates[kind].wait(now, ACCOUNT[kind]));
            return Err(Limited::duration(global_wait.max(subject_wait)));
        }
        let a = book.account(sub, now)?;
        let wait = a.rates[kind].wait(now, ACCOUNT[kind]);
        if !wait.is_zero() {
            return Err(Limited::duration(wait));
        }
        let stream = kind == 3;
        let (account_slots, global_slots) = if stream {
            (&a.streams, &self.streams)
        } else {
            (&a.http, &self.http)
        };
        let permits = (acquire(account_slots, 1)?, acquire(global_slots, 1)?);
        a.seen = now;
        a.rates[kind].charge(now, ACCOUNT[kind]);
        book.rates[kind].charge(now, GLOBAL[kind]);
        Ok(RequestPermit {
            permits: Arc::new(permits),
        })
    }

    /// Reserve *before* spawning. A full queue (or an already-running parse
    /// of this article) never launches a task. Ownership ends after the actual
    /// blocking fetch, including on panic, cancellation and disconnect.
    pub(crate) fn try_refetch(&self, sub: &str, id: &str) -> Result<RefetchTicket, Limited> {
        let mut book = lock(&self.book);
        let now = Instant::now();
        let a = book.account(sub, now)?;
        let mut ids = lock(&a.parse_ids);
        if ids.len() >= PARSE_ACCOUNT_OUTSTANDING || ids.contains(id) {
            return Err(Limited(5));
        }
        let admitted = acquire(&self.admitted_parses, 5)?;
        ids.insert(id.to_owned());
        a.seen = now;
        Ok(RefetchTicket {
            ids: a.parse_ids.clone(),
            id: id.to_owned(),
            _admitted: admitted,
            local: a.parser.clone(),
            global: self.parser.clone(),
            ready: None,
        })
    }

    /// A synchronous /refetch caller should not wait behind a long import.
    /// It shares the same worker pools but gets a retryable response if busy.
    pub(crate) fn try_refetch_now(&self, sub: &str, id: &str) -> Result<RefetchTicket, Limited> {
        let mut ticket = self.try_refetch(sub, id)?;
        ticket.ready = Some((acquire(&ticket.local, 5)?, acquire(&ticket.global, 5)?));
        Ok(ticket)
    }
}

type Leases = Arc<(OwnedSemaphorePermit, OwnedSemaphorePermit)>;
tokio::task_local! { static REQUEST_LEASES: Leases; }

pub(crate) struct RequestPermit {
    permits: Leases,
}

impl RequestPermit {
    pub(crate) async fn run(self, handler: impl Future<Output = Response>) -> Response {
        let response = REQUEST_LEASES.scope(self.permits.clone(), handler).await;
        // An SSE stream lives beyond its handshake. Large manifest/image
        // responses also occupy memory while a slow device is reading them.
        // Keep charging the appropriate pool until the body is sent/dropped;
        // this API serves data/SSE, not HTTP trailers.
        let (mut parts, body) = response.into_parts();
        if body.is_end_stream() {
            return Response::from_parts(parts, body);
        }
        // Wrapping in a data stream otherwise loses the original size hint.
        if let Some(size) = body.size_hint().exact() {
            parts
                .headers
                .entry(header::CONTENT_LENGTH)
                .or_insert(size.into());
        }
        let permits = self.permits;
        let body = Body::from_stream(body.into_data_stream().map(move |bytes| {
            let _hold = &permits;
            bytes
        }));
        Response::from_parts(parts, body)
    }
}

/// Dropping an HTTP future does not cancel a running blocking SQLite call.
/// Its real capacity charge must survive until the closure exits.
pub(crate) fn spawn_blocking<T, F>(work: F) -> JoinHandle<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let permits = REQUEST_LEASES.try_with(Arc::clone).ok();
    tokio::task::spawn_blocking(move || {
        let _hold = permits;
        work()
    })
}

pub(crate) struct RefetchTicket {
    ids: Arc<Mutex<HashSet<String>>>,
    id: String,
    _admitted: OwnedSemaphorePermit,
    local: Arc<Semaphore>,
    global: Arc<Semaphore>,
    ready: Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)>,
}

impl Drop for RefetchTicket {
    fn drop(&mut self) {
        lock(&self.ids).remove(&self.id);
    }
}

impl RefetchTicket {
    pub(crate) async fn run<T, F>(mut self, fetch: F) -> Result<T, JoinError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let slots = match self.ready.take() {
            Some(slots) => slots,
            None => {
                // Wait per-account first: one account's queue must not hold
                // an idle global worker needed by a different account.
                let local = self
                    .local
                    .clone()
                    .acquire_owned()
                    .await
                    .expect("private semaphore not closed");
                let global = self
                    .global
                    .clone()
                    .acquire_owned()
                    .await
                    .expect("private semaphore not closed");
                (local, global)
            }
        };
        tokio::task::spawn_blocking(move || {
            let _hold = (self, slots);
            fetch()
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_detail_writes_and_streams_have_distinct_classes() {
        assert_eq!(class(&Method::GET, "/articles"), 0);
        assert_eq!(class(&Method::HEAD, "/articles"), 0);
        assert_eq!(class(&Method::GET, "/articles/fixture"), 1);
        assert_eq!(class(&Method::GET, "/images/fixture"), 1);
        for (method, path) in [
            (Method::POST, "/links"),
            (Method::DELETE, "/articles/fixture"),
            (Method::POST, "/articles/fixture/refetch"),
        ] {
            assert_eq!(class(&method, path), 2);
        }
        assert_eq!(class(&Method::GET, "/stream"), 3);
    }

    #[test]
    fn manifest_burst_shares_subject_but_not_other_accounts_or_writes() {
        let limits = SyncLimits::default();
        let now = Instant::now();
        // Three devices can each get the before/after manifests.
        for _ in 0..6 {
            limits.request_at("alice", 0, now).unwrap();
        }
        assert_eq!(limits.request_at("alice", 0, now).err().unwrap().0, 5);
        limits.request_at("bob", 0, now).unwrap();
        limits.request_at("alice", 1, now).unwrap();
        // Normal initial import: 120 link stubs can be saved in a burst;
        // a larger import paced at the refill rate keeps making progress.
        for _ in 0..120 {
            limits.request_at("alice", 2, now).unwrap();
        }
        assert!(limits.request_at("alice", 2, now).is_err());
        for i in 1..=200 {
            limits
                .request_at("alice", 2, now + Duration::from_millis(250 * i))
                .unwrap();
        }
    }

    #[test]
    fn denied_requests_do_not_change_the_refill_deadline() {
        let limits = SyncLimits::default();
        let now = Instant::now();
        for _ in 0..6 {
            limits.request_at("alice", 0, now).unwrap();
        }
        for ms in [0, 120, 1900, 3300, 4500, 4999] {
            assert_eq!(
                limits
                    .request_at("alice", 0, now + Duration::from_millis(ms))
                    .err()
                    .unwrap()
                    .0,
                (5000 - ms).div_ceil(1000)
            );
        }
        limits
            .request_at("alice", 0, now + Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn shared_rate_ceiling_also_applies_when_subjects_differ() {
        let limits = SyncLimits::default();
        let now = Instant::now();
        for i in 0..GLOBAL[0].burst {
            limits.request_at(&format!("test-{i}"), 0, now).unwrap();
        }
        assert!(limits.request_at("fresh", 0, now).is_err());
        limits.request_at("fresh", 2, now).unwrap();
        limits
            .request_at("fresh", 0, now + GLOBAL[0].interval)
            .unwrap();
    }

    #[test]
    fn unauthenticated_ingress_is_bounded_without_allocating_accounts() {
        let limits = SyncLimits::default();
        let now = Instant::now();
        for _ in 0..INGRESS.burst {
            limits.ingress_at(now).unwrap();
        }
        assert!(limits.ingress_at(now).is_err());
        limits.ingress_at(now + INGRESS.interval).unwrap();
        assert!(lock(&limits.book).accounts.is_empty());
    }

    #[test]
    fn rejected_response_has_http_retry_header_and_is_not_cacheable() {
        let response = Limited::duration(Duration::from_millis(1100)).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "2");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }

    #[test]
    fn http_concurrency_is_shared_and_failed_reservations_do_not_leak() {
        let limits = SyncLimits::default();
        let now = Instant::now();
        let mut held = Vec::new();
        for account in ["a", "b", "c"] {
            for _ in 0..HTTP_ACCOUNT {
                held.push(limits.request_at(account, 1, now).unwrap());
            }
            assert!(limits.request_at(account, 1, now).is_err());
        }
        assert_eq!(held.len(), HTTP_GLOBAL);
        for _ in 0..HTTP_ACCOUNT + 1 {
            assert!(limits.request_at("d", 1, now).is_err());
        }
        held.pop();
        limits.request_at("d", 1, now).unwrap();
    }

    #[tokio::test]
    async fn sse_slots_follow_the_body_and_do_not_block_regular_requests() {
        let limits = SyncLimits::default();
        let mut streams = Vec::new();
        for _ in 0..STREAM_ACCOUNT {
            let permit = limits.try_request("a", &Method::GET, "/stream").unwrap();
            streams.push(
                permit
                    .run(async { "synthetic stream".into_response() })
                    .await,
            );
        }
        assert!(limits.try_request("a", &Method::GET, "/stream").is_err());
        limits.try_request("a", &Method::GET, "/articles").unwrap();
        limits.try_request("b", &Method::GET, "/stream").unwrap();
        streams.pop();
        limits.try_request("a", &Method::GET, "/stream").unwrap();
    }

    #[tokio::test]
    async fn buffered_responses_keep_their_length_and_capacity_while_unread() {
        let limits = SyncLimits::default();
        let permit = limits.try_request("a", &Method::GET, "/articles").unwrap();
        let response = permit.run(async { "abc".into_response() }).await;
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "3");
        assert_eq!(limits.http.available_permits(), HTTP_GLOBAL - 1);
        let bytes = axum::body::to_bytes(response.into_body(), 16)
            .await
            .unwrap();
        assert_eq!(bytes.as_ref(), b"abc");
        assert_eq!(limits.http.available_permits(), HTTP_GLOBAL);
    }

    #[test]
    fn account_map_is_hard_capped_and_expires_only_idle_entries() {
        let limits = SyncLimits::default();
        let now = Instant::now();
        let live = limits.request_at("live", 3, now).unwrap();
        let mut book = lock(&limits.book);
        for i in 1..SUBJECT_CAP {
            book.account(&format!("idle-{i}"), now).unwrap();
        }
        assert_eq!(book.accounts.len(), SUBJECT_CAP);
        assert!(book.account("new", now).is_err());
        assert!(book.account("live", now).is_ok());
        book.account("new", now + SUBJECT_TTL).unwrap();
        assert_eq!(book.accounts.len(), 2);
        assert!(book.accounts.contains_key("live"));
        drop(live);
        book.account("later", now + SUBJECT_TTL * 2).unwrap();
        assert_eq!(book.accounts.len(), 1);
    }

    #[test]
    fn background_queue_bounds_per_account_and_globally_and_deduplicates() {
        let limits = SyncLimits::default();
        let mut held = Vec::new();
        for sub in ["a", "b"] {
            for i in 0..PARSE_ACCOUNT_OUTSTANDING {
                held.push(limits.try_refetch(sub, &format!("test-id-{i}")).unwrap());
            }
            assert!(limits.try_refetch(sub, "overflow").is_err());
        }
        assert_eq!(held.len(), PARSE_OUTSTANDING);
        assert!(limits.try_refetch("c", "other").is_err());
        held.pop();
        let job = limits.try_refetch("c", "other").unwrap();
        assert!(limits.try_refetch("c", "other").is_err());
        drop(job);
        limits.try_refetch("c", "other").unwrap();
    }

    #[tokio::test]
    async fn manual_retry_checks_worker_capacity_without_waiting_or_losing_slots() {
        let limits = SyncLimits::default();
        let a = limits.try_refetch_now("a", "1").unwrap();
        assert!(limits.try_refetch_now("a", "2").is_err());
        assert!(limits.try_refetch("a", "1").is_err());
        let b = limits.try_refetch_now("b", "1").unwrap(); // same article ID, different account
        assert!(limits.try_refetch_now("c", "1").is_err());
        // Saturation in manual path never allows background work to bypass the cap.
        let queued = tokio::spawn(limits.try_refetch("a", "2").unwrap().run(|| 2));
        tokio::task::yield_now().await;
        assert!(!queued.is_finished());
        drop(a);
        assert_eq!(queued.await.unwrap().unwrap(), 2);
        assert_eq!(b.run(|| 3).await.unwrap(), 3);
        assert!(limits.try_refetch_now("c", "1").is_ok());
    }

    #[tokio::test]
    async fn dropping_http_caller_does_not_release_running_blocking_work() {
        let limits = SyncLimits::default();
        let permit = limits.try_request("a", &Method::POST, "/links").unwrap();
        let (started, running) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let handler = tokio::spawn(permit.run(async move {
            spawn_blocking(move || {
                started.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(3)).unwrap();
            })
            .await
            .unwrap();
            StatusCode::OK.into_response()
        }));
        running.await.unwrap();
        handler.abort();
        assert!(handler.await.unwrap_err().is_cancelled());
        assert_eq!(limits.http.available_permits(), HTTP_GLOBAL - 1);
        finish.send(()).unwrap();
        let _all = tokio::time::timeout(
            Duration::from_secs(3),
            limits.http.clone().acquire_many_owned(HTTP_GLOBAL as u32),
        )
        .await
        .unwrap()
        .unwrap();
    }

    #[tokio::test]
    async fn cancelled_refetch_stays_charged_until_the_worker_exits() {
        let limits = SyncLimits::default();
        let ticket = limits.try_refetch("a", "1").unwrap();
        let (started, running) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let handle = tokio::spawn(ticket.run(move || {
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(3)).unwrap();
        }));
        running.await.unwrap();
        handle.abort();
        assert!(handle.await.unwrap_err().is_cancelled());
        assert!(limits.try_refetch_now("a", "1").is_err());
        assert!(limits.try_refetch_now("a", "2").is_err());
        finish.send(()).unwrap();
        let all = tokio::time::timeout(
            Duration::from_secs(3),
            limits
                .parser
                .clone()
                .acquire_many_owned(PARSE_GLOBAL as u32),
        )
        .await
        .unwrap()
        .unwrap();
        drop(all);
        assert!(limits.try_refetch_now("a", "1").is_ok());
    }
}
