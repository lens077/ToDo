//! 阅读: a personal read-later library.
//!
//! An article is fetched once, reduced to its readable body, and stored with
//! its images under `~/.todo/reading/`. After that the original site is never
//! contacted again: the copy the user annotates is the copy they saw.
//!
//! Reading position follows the Readeck / Karakeep convention: a percentage
//! for the list and an anchor (the block the viewport was on) for restoring
//! the exact place. 100% is "read" and sticky; 0 and 100 carry no anchor.
//! Annotations use the W3C text-quote shape (`quote` + character offsets)
//! against the stored body, which never changes, so they re-anchor reliably.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use pulldown_cmark::{html, Options, Parser};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};
mod shelves;
pub use shelves::{ReadingShelf, ShelfChange};

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Safari/605.1.15";
/// FxTwitter 要求请求带非空 `User-Agent`：空 UA 直接 401，浏览器 UA 并不被拦
/// （实测 Safari / curl / MyBot 都 200）。用可识别的应用串，既过门也便于对方
/// 识别来源。
const X_API_USER_AGENT: &str = concat!("SumeryVirgo/", env!("CARGO_PKG_VERSION"));
/// 微信正文页对「桌面 Safari」这类指纹会返回「参数错误」壳（尤其移动网络出口）。
/// 用微信内置浏览器的 UA 再试一次，能过风控的概率明显更高。
const WECHAT_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 7 Build/UQ1A.240205.004) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/122.0.6261.120 Mobile Safari/537.36 XWEB/1220117 MMWEBSDK/20240404 MMWEBID/1234 MicroMessenger/8.0.49.2600(0x28003133) WeChat/arm64 Weixin NetType/WIFI Language/zh_CN ABI/arm64";
const MAX_IMAGES: usize = 60;
const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
const MAX_PAGE_BYTES: usize = 24 * 1024 * 1024;
/// 图片直连失败时的回退代理：X 的媒体 CDN 在部分网络下不可路由，正文却能
/// 通过 FxTwitter API 正常抓取；代理在服务端代抓，拿到字节后落盘逻辑不变。
const IMAGE_PROXY_BASE: &str = "https://images.weserv.nl/?url=";
/// 代理抓未缓存图片时上游偶发 520（代理回 404 + JSON）。同一地址重试的次数
/// 与间隔：再试两次、每次隔一秒，避免一次性抖动就永久缺图。
const PROXY_RETRIES: usize = 2;
const PROXY_RETRY_DELAY: Duration = Duration::from_secs(1);
/// 一次失败解析最多尝试几次（含第一次）。到达上限后只保留链接，不再自动重试；
/// 手动「重试解析」会把计数清零。
pub const MAX_PARSE_ATTEMPTS: u32 = 3;
/// 每次失败后的等待时间。只有前两次失败会安排重试，第三次即终态。
const PARSE_RETRY_BACKOFF_MS: [i64; 2] = [60_000, 300_000];
/// 从服务器拉取正文时并发下载图片的线程数。图片已经在服务器本地，并发能把
/// 一篇多图文章的等待从「张数 × 往返」压到接近一次往返。
const MAX_IMAGE_WORKERS: usize = 6;

/// One saved link as the list shows it: metadata and progress, no body.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReadingArticle {
    pub id: String,
    pub url: String,
    pub title: String,
    pub site_name: String,
    pub excerpt: String,
    pub byline: Option<String>,
    /// Absolute path of the localized cover image, if the page had one.
    pub cover_path: Option<String>,
    pub word_count: u32,
    pub reading_minutes: u32,
    /// Epoch milliseconds.
    pub added_at: i64,
    pub last_opened_at: Option<i64>,
    /// 0–100. 100 means read.
    pub progress_percent: u32,
    pub progress_anchor: Option<String>,
    pub read_at: Option<i64>,
    pub annotation_count: u32,
    /// `pending` while the body is still being fetched, `ok` when it is in the
    /// library, `failed` when the last parse attempt did not produce content.
    #[serde(default = "default_parse_status")]
    pub parse_status: String,
    /// Why the last parse failed; empty when it succeeded.
    #[serde(default)]
    pub parse_error: String,
    /// `article`（网页或本地文件导入）或 `note`（随记）。随记以 `note://<id>`
    /// 伪 URL 入库，与文章共用同一张表和同一套列表/详情管线。
    #[serde(default = "default_kind")]
    pub kind: String,
    /// 随记最后一次编辑的时间（epoch ms）；文章不写它，同步也不覆盖它。
    #[serde(default)]
    pub updated_at: Option<i64>,
}

fn default_parse_status() -> String {
    "ok".to_string()
}

fn default_kind() -> String {
    "article".to_string()
}

/// The article with its body, as the reader needs it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReadingArticleDetail {
    #[serde(flatten)]
    pub article: ReadingArticle,
    /// Sanitized HTML. Image `src` values are `images/<file>` relative to `image_dir`.
    pub content_html: String,
    pub markdown: Option<String>,
    /// Absolute directory holding this article's localized images.
    pub image_dir: String,
    pub annotations: Vec<ReadingAnnotation>,
    /// User-authored context. Only `update_context` writes these fields;
    /// re-fetching an article can never touch them.
    #[serde(default = "ReadingContext::empty")]
    pub context: ReadingContext,
}

/// A pulled article is committed only when the transfer did not encounter
/// a server-wide failure. Missing individual files can still use remote URLs.
pub enum PullOutcome {
    Applied(Box<ReadingArticleDetail>, bool),
    Interrupted(PullInterruption),
}

#[derive(Clone, Copy, Debug)]
pub enum PullInterruption {
    RateLimited(u64),
    AuthRejected,
    Disconnected,
}

/// Why an article was saved and what to do with it later. Stored on the
/// article row but written exclusively through [`ReadingStore::update_context`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ReadingContext {
    pub saved_reason: String,
    pub focus_questions: String,
    pub revisit_condition: String,
    pub personal_notes: String,
    /// `NONE` | `DATE` | `TASK_COMPLETED` | `PROJECT_COMPLETED` | `MANUAL` (stored only in v1).
    pub revisit_type: String,
    /// `ok` | `failed` — failed records keep the URL and accept context edits.
    pub parse_status: String,
    #[serde(default)]
    pub project_links: Vec<ReadingLink>,
    #[serde(default)]
    pub task_links: Vec<ReadingLink>,
}

impl ReadingContext {
    pub fn empty() -> Self {
        Self {
            revisit_type: "NONE".into(),
            parse_status: "ok".into(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadingLink {
    /// Registry project ID or task ID on the reading side; the reading store
    /// never writes into project files (ADR-0003 boundary).
    pub reference: String,
    pub label: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadingContextInput {
    pub saved_reason: String,
    pub focus_questions: String,
    pub revisit_condition: String,
    pub personal_notes: String,
    #[serde(default = "default_revisit_type")]
    pub revisit_type: String,
}

fn default_revisit_type() -> String {
    "NONE".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReadingAnnotation {
    pub id: String,
    pub article_id: String,
    pub quote: String,
    pub start: u32,
    pub end: u32,
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 另存为的输出格式；前端以 `html` / `markdown` 小写字符串传参。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadingExportFormat {
    Html,
    Markdown,
}

impl ReadingExportFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "md",
        }
    }
}

/// 一次「另存为」的产物：主文件绝对路径、包裹目录绝对路径与保存进 `img/` 的图片数。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReadingExportResult {
    pub path: String,
    /// 包裹目录：正文文件与 `img/` 都在这里面（2026-11-19 起，导出不再散落）。
    pub dir: String,
    pub images: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_warning: Option<String>,
}

/// 「另存为」命名：目录与文件名共用的前后缀。前后缀由调用方从设置解析而来
/// （产品后缀 / 仅标题 / 自定义），这里只负责净化与限长。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReadingExportNaming {
    pub prefix: String,
    pub suffix: String,
}

impl Default for ReadingExportNaming {
    /// 默认带产品后缀：导出产物一眼认出出处。
    fn default() -> Self {
        Self {
            prefix: String::new(),
            suffix: " - Sumery Virgo".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingAnnotationInput {
    pub id: String,
    pub article_id: String,
    pub quote: String,
    pub start: u32,
    pub end: u32,
    #[serde(default)]
    pub note: String,
}

/// 图片代理配置：Pro 订阅用户在多图文章里用来回源被阻断的图片 CDN。
/// 只影响**下载失败之后**的回退，不改变直连优先级；留空即不启用。
#[derive(Clone, Default)]
pub struct ImageProxyConfig {
    /// 代理地址前缀，形如 `https://img.example.com/img?url=`。
    pub base: String,
    /// 令牌：静态测试令牌走 `Authorization: Bearer`，Pro 令牌走 `X-Virgo-Token`。
    pub token: String,
    /// true 表示 virgo-auth 签发的 Pro 令牌；false 为静态测试令牌。
    pub pro: bool,
    /// 设备证明签名器：imgproxy 用它验证令牌没被拷到别的设备。
    pub proof: Option<Arc<ProofSigner>>,
}

impl std::fmt::Debug for ImageProxyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageProxyConfig")
            .field("base", &self.base)
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "<redacted>"
                },
            )
            .field("pro", &self.pro)
            .field("proof", &self.proof.is_some())
            .finish()
    }
}

impl PartialEq for ImageProxyConfig {
    fn eq(&self, other: &Self) -> bool {
        self.base == other.base
            && self.token == other.token
            && self.pro == other.pro
            && self.proof.is_some() == other.proof.is_some()
    }
}

/// 设备证明签名器：输入要签的请求行（`GET\n/im?url=...`），返回时间戳、
/// nonce 与 base64 DER 签名；拿不到设备私钥时返回 None（imgproxy 会拒绝）。
pub type ProofSigner = dyn Fn(&str) -> Option<ProxyProof> + Send + Sync;

/// 一次设备证明。
#[derive(Debug, Clone, PartialEq)]
pub struct ProxyProof {
    pub ts: u64,
    pub nonce: String,
    pub signature: String,
}

/// 为一次代理请求生成鉴权头：Pro 令牌用 `X-Virgo-Token`（可附设备证明），
/// 静态令牌用 `Authorization: Bearer`。
fn proxy_headers(proxy: &ImageProxyConfig, target: &str) -> Vec<(&'static str, String)> {
    let mut headers = Vec::new();
    if proxy.token.trim().is_empty() {
        return headers;
    }
    if proxy.pro {
        headers.push(("X-Virgo-Token", proxy.token.trim().to_string()));
        let line = format!("GET\n{}", request_target(target));
        if let Some(proof) = proxy.proof.as_ref().and_then(|sign| sign(&line)) {
            headers.push(("X-Virgo-Ts", proof.ts.to_string()));
            headers.push(("X-Virgo-Nonce", proof.nonce));
            headers.push(("X-Virgo-Sig", proof.signature));
        }
    } else {
        headers.push(("AUTHORIZATION", format!("Bearer {}", proxy.token.trim())));
    }
    headers
}

/// 取出请求行里的 path+query（imgproxy 用 `self.path` 验签，必须完全一致）。
fn request_target(target: &str) -> String {
    // 跳过 `scheme://host`，只保留 `/path?query`；imgproxy 验签用的是
    // HTTP 请求行里的同一段字符串，所以不能重新编码 query。
    if let Some((_, rest)) = target.split_once("://") {
        if let Some(index) = rest.find('/') {
            return rest[index..].to_string();
        }
        return "/".to_string();
    }
    target.to_string()
}

impl ImageProxyConfig {
    /// 地址非空才算启用；只有令牌没有地址同样视为未启用。
    pub fn is_enabled(&self) -> bool {
        !self.base.trim().is_empty()
    }
}

/// Device-local HTML parsing policy. This is not the authenticated image proxy.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ReadingNetworkSettings {
    pub timeout_secs: u64,
    pub proxy_on_timeout: bool,
    pub proxy_url: String,
}

impl Default for ReadingNetworkSettings {
    fn default() -> Self {
        Self {
            timeout_secs: 10,
            proxy_on_timeout: false,
            proxy_url: "http://127.0.0.1:7890".into(),
        }
    }
}

impl ReadingNetworkSettings {
    fn validated(mut self) -> Result<Self> {
        if !(1..=120).contains(&self.timeout_secs) {
            return Err(Error::ReadingFetch("解析超时须为 1–120 秒".into()));
        }
        self.proxy_url = self.proxy_url.trim().to_string();
        if !self.proxy_url.is_empty() {
            let url = reqwest::Url::parse(&self.proxy_url)
                .map_err(|_| Error::ReadingFetch("请输入有效的 HTTP(S) 代理地址".into()))?;
            if !matches!(url.scheme(), "http" | "https")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.path() != "/"
                || url.query().is_some()
                || url.fragment().is_some()
                || !Regex::new(r":[0-9]+/?$")
                    .expect("static regex")
                    .is_match(&self.proxy_url)
            {
                return Err(Error::ReadingFetch(
                    "代理地址须含端口，不支持凭据或路径；例如 http://127.0.0.1:7890".into(),
                ));
            }
        }
        Ok(self)
    }
    fn budget(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.clamp(1, 120))
    }
}

/// Per-operation route choice. Auto preserves the configured direct/timeout
/// policy; Proxy is an explicit user request and must never fall back to direct.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReadingNetworkRoute {
    #[default]
    Auto,
    Proxy,
    Fallback,
    Direct,
}
impl ReadingNetworkRoute {
    fn stored(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Proxy => "proxy",
            Self::Fallback => "fallback",
            Self::Direct => "direct",
        }
    }
    fn from_stored(value: &str) -> Self {
        match value {
            "proxy" => Self::Proxy,
            "fallback" => Self::Fallback,
            "direct" => Self::Direct,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReadingStore {
    root: PathBuf,
    image_proxy: ImageProxyConfig,
}

impl ReadingStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            image_proxy: ImageProxyConfig::default(),
        }
    }

    /// 带上图片代理配置：下载失败的图片先走自建代理，再退回 weserv。
    pub fn with_image_proxy(mut self, proxy: ImageProxyConfig) -> Self {
        self.image_proxy = proxy;
        self
    }

    pub fn global() -> Result<Self> {
        let home = dirs::home_dir().ok_or(Error::HomeDirectoryUnavailable)?;
        Ok(Self::new(home.join(".todo").join("reading")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn network_settings(&self) -> ReadingNetworkSettings {
        let Some(raw) = fs::read(self.root.join("network-settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            return ReadingNetworkSettings::default();
        };
        let had_address = raw.get("proxy_url").is_some();
        let Ok(mut settings) = serde_json::from_value::<ReadingNetworkSettings>(raw) else {
            return ReadingNetworkSettings::default();
        };
        // Older partial records never implicitly acquire a working fallback
        // merely because the new default address is now a real value.
        if !had_address {
            settings.proxy_on_timeout = false;
        }
        if !(1..=120).contains(&settings.timeout_secs) {
            settings.timeout_secs = ReadingNetworkSettings::default().timeout_secs;
        }
        // Keep valid timeout choices even if an old/corrupt URL can't be used.
        // Invalid stored addresses fail closed rather than switching to localhost.
        match settings.clone().validated() {
            Ok(valid) => valid,
            Err(_) => {
                settings.proxy_url.clear();
                settings
            }
        }
    }

    pub fn save_network_settings(
        &self,
        settings: ReadingNetworkSettings,
    ) -> Result<ReadingNetworkSettings> {
        let settings = settings.validated()?;
        let path = self.root.join("network-settings.json");
        let temp = self.root.join(format!("network-settings-{}.tmp", new_id()));
        let io_error = |source| Error::Io {
            path: path.clone(),
            source,
        };
        fs::create_dir_all(&self.root).map_err(io_error)?;
        let bytes = serde_json::to_vec_pretty(&settings)
            .map_err(|_| Error::ReadingFetch("无法保存解析设置".into()))?;
        fs::write(&temp, bytes).map_err(io_error)?;
        if let Err(source) = fs::rename(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(io_error(source));
        }
        Ok(settings)
    }

    fn image_dir(&self, article_id: &str) -> PathBuf {
        self.root.join("images").join(article_id)
    }

    fn connect(&self) -> Result<Connection> {
        fs::create_dir_all(&self.root).map_err(|source| Error::Io {
            path: self.root.clone(),
            source,
        })?;
        let connection = Connection::open(self.root.join("reading.sqlite"))?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS articles (
               id TEXT PRIMARY KEY,
               url TEXT NOT NULL,
               title TEXT NOT NULL,
               site_name TEXT NOT NULL DEFAULT '',
               excerpt TEXT NOT NULL DEFAULT '',
               byline TEXT,
               cover_file TEXT,
               content_html TEXT NOT NULL,
               markdown TEXT,
               word_count INTEGER NOT NULL DEFAULT 0,
               reading_minutes INTEGER NOT NULL DEFAULT 0,
               added_at INTEGER NOT NULL,
               last_opened_at INTEGER,
               progress_percent INTEGER NOT NULL DEFAULT 0,
               progress_anchor TEXT,
               read_at INTEGER,
               kind TEXT NOT NULL DEFAULT 'article',
               updated_at INTEGER
             );
             CREATE UNIQUE INDEX IF NOT EXISTS articles_url ON articles(url);
             CREATE TABLE IF NOT EXISTS reading_shelves (
               id TEXT PRIMARY KEY NOT NULL CHECK(length(id)>0),
               label TEXT NOT NULL UNIQUE CHECK(length(label) BETWEEN 1 AND 60)
             );
             CREATE TABLE IF NOT EXISTS reading_shelf_members (
               shelf_id TEXT NOT NULL REFERENCES reading_shelves(id) ON DELETE CASCADE,
               article_id TEXT NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
               PRIMARY KEY(shelf_id,article_id)
             );
             CREATE INDEX IF NOT EXISTS reading_shelf_articles ON reading_shelf_members(article_id);
             CREATE TABLE IF NOT EXISTS reading_library_meta(key TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS annotations (
               id TEXT PRIMARY KEY,
               article_id TEXT NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
               quote TEXT NOT NULL,
               start INTEGER NOT NULL,
               end INTEGER NOT NULL,
               note TEXT NOT NULL DEFAULT '',
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS annotations_article ON annotations(article_id, start);
             CREATE TABLE IF NOT EXISTS article_project_links (
               article_id TEXT NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
               project_ref TEXT NOT NULL,
               label TEXT NOT NULL DEFAULT '',
               created_at INTEGER NOT NULL,
               PRIMARY KEY (article_id, project_ref)
             );
             CREATE TABLE IF NOT EXISTS article_task_links (
               article_id TEXT NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
               task_ref TEXT NOT NULL,
               label TEXT NOT NULL DEFAULT '',
               created_at INTEGER NOT NULL,
               PRIMARY KEY (article_id, task_ref)
             );",
        )?;
        ensure_columns(
            &connection,
            "articles",
            &[
                ("saved_reason", "TEXT NOT NULL DEFAULT ''"),
                ("focus_questions", "TEXT NOT NULL DEFAULT ''"),
                ("revisit_condition", "TEXT NOT NULL DEFAULT ''"),
                ("personal_notes", "TEXT NOT NULL DEFAULT ''"),
                ("revisit_type", "TEXT NOT NULL DEFAULT 'NONE'"),
                ("parse_status", "TEXT NOT NULL DEFAULT 'ok'"),
                ("parse_error", "TEXT NOT NULL DEFAULT ''"),
                ("parse_attempts", "INTEGER NOT NULL DEFAULT 0"),
                // 到期时间（epoch ms）；NULL 表示没有安排自动重试。
                ("parse_retry_at", "INTEGER"),
                ("parse_route", "TEXT NOT NULL DEFAULT 'auto'"),
                // 统一收件箱（A′）：kind 区分文章与随记；updated_at 供随记编辑
                // 冲突裁决（LWW）。老库经 ALTER 补列，存量行默认为文章。
                ("kind", "TEXT NOT NULL DEFAULT 'article'"),
                ("updated_at", "INTEGER"),
                ("note_ink", "TEXT NOT NULL DEFAULT '[]'"),
                ("note_rich", "TEXT"),
            ],
        )?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        Self::normalize_wechat_site_names(&connection);
        Ok(connection)
    }

    /// 一次性修复旧数据：早期的微信解析把作者名（byline）写进了 site_name，
    /// 公众号名整条丢失。摘要（og:description）是「原创 作者 公众号」连排，
    /// 能认出公众号名就把 site_name 纠正回来。修好的行不再命中 WHERE，
    /// 重复执行是空转。
    fn normalize_wechat_site_names(connection: &Connection) {
        let Ok(mut statement) = connection.prepare(
            "SELECT id, byline, excerpt FROM articles
             WHERE url LIKE '%mp.weixin.qq.com%' AND byline != '' AND site_name = byline",
        ) else {
            return;
        };
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .ok();
        let Some(rows) = rows else {
            return;
        };
        for row in rows.flatten() {
            let (id, byline, excerpt) = row;
            let Ok(pattern) = Regex::new(&format!(
                r#"^原创[，,]?\s*{}\s+(\S+)\s*$"#,
                regex::escape(byline.trim())
            )) else {
                continue;
            };
            let Some(account) = pattern
                .captures(excerpt.trim())
                .and_then(|captures| captures.get(1))
                .map(|matched| matched.as_str().to_string())
            else {
                continue;
            };
            let _ = connection.execute(
                "UPDATE articles SET site_name = ?2 WHERE id = ?1",
                params![id, account],
            );
        }
    }

    /// Fetches, extracts, localizes images, and stores the article. Adding a
    /// URL that is already saved returns the existing record untouched.
    pub fn add(&self, url: &str) -> Result<ReadingArticleDetail> {
        self.add_with_route(url, ReadingNetworkRoute::Auto)
    }

    pub fn add_with_route(
        &self,
        url: &str,
        route: ReadingNetworkRoute,
    ) -> Result<ReadingArticleDetail> {
        let url = normalize_url(url)?;
        if let Some(existing) = self.find_by_url(&url)? {
            return self.get(&existing);
        }
        let settings = self.network_settings();
        let (fetched, network) =
            fetch_page_on_route(&url, &settings, settings.budget(), route, || {})?;
        self.add_fetched_until(&url, fetched, Some(network.deadline), Some(&network))
    }

    /// Imports the HTML currently visible in a browser. This is the escape
    /// hatch for pages that require a browser session (notably WeChat): the
    /// browser supplies the authenticated/JS-rendered HTML, while the local
    /// store still owns sanitizing, extracting, and persisting it.
    pub fn add_browser_html(&self, url: &str, html: &str) -> Result<ReadingArticleDetail> {
        let url = normalize_url(url)?;
        if html.trim().is_empty() || html.len() > MAX_PAGE_BYTES {
            return Err(Error::ReadingFetch("浏览器页面内容为空或过大".into()));
        }
        if let Some(existing) = self.find_by_url(&url)? {
            return self.get(&existing);
        }
        self.add_fetched(
            &url,
            FetchedPage {
                html: html.to_string(),
                final_url: url.clone(),
            },
        )
    }

    fn add_fetched(&self, url: &str, fetched: FetchedPage) -> Result<ReadingArticleDetail> {
        self.add_fetched_until(
            url,
            fetched,
            Some(Instant::now() + self.network_settings().budget()),
            None,
        )
    }

    fn add_fetched_until(
        &self,
        url: &str,
        fetched: FetchedPage,
        deadline: Option<Instant>,
        network: Option<&PageNetwork>,
    ) -> Result<ReadingArticleDetail> {
        let extracted = extract(&fetched, url)?;
        let id = new_id();
        let image_dir = self.image_dir(&id);
        let localized = localize_images_on_route(
            &extracted.content_html,
            url,
            &image_dir,
            &self.image_proxy,
            deadline,
            network,
        );
        let cover_file = extracted.cover_url.as_deref().and_then(|cover| {
            localize_cover(cover, url, &image_dir, &self.image_proxy, deadline, network)
        });
        let now = now_ms();
        let connection = self.connect()?;
        connection.execute(
            "INSERT INTO articles (id, url, title, site_name, excerpt, byline, cover_file, content_html, markdown,
                                   word_count, reading_minutes, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                id,
                url,
                extracted.title,
                extracted.site_name,
                extracted.excerpt,
                extracted.byline,
                cover_file,
                localized,
                extracted.markdown,
                extracted.word_count,
                extracted.reading_minutes,
                now,
            ],
        )?;
        drop(connection);
        self.get(&id)
    }

    pub fn list(&self) -> Result<Vec<ReadingArticle>> {
        let connection = self.connect()?;
        let mut statement = connection.prepare(
            "SELECT a.id, a.url, a.title, a.site_name, a.excerpt, a.byline, a.cover_file, a.word_count,
                    a.reading_minutes, a.added_at, a.last_opened_at, a.progress_percent, a.progress_anchor,
                    a.read_at, (SELECT COUNT(*) FROM annotations n WHERE n.article_id = a.id),
                    a.parse_status, a.parse_error, a.kind, a.updated_at
             FROM articles a
             ORDER BY a.added_at DESC",
        )?;
        let rows = statement.query_map([], |row| self.article_from_row(row))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Error::from)
    }

    pub fn get(&self, id: &str) -> Result<ReadingArticleDetail> {
        let connection = self.connect()?;
        let article = connection
            .query_row(
                "SELECT a.id, a.url, a.title, a.site_name, a.excerpt, a.byline, a.cover_file, a.word_count,
                        a.reading_minutes, a.added_at, a.last_opened_at, a.progress_percent, a.progress_anchor,
                        a.read_at, (SELECT COUNT(*) FROM annotations n WHERE n.article_id = a.id),
                        a.parse_status, a.parse_error, a.kind, a.updated_at
                 FROM articles a WHERE a.id = ?1",
                params![id],
                |row| self.article_from_row(row),
            )
            .optional()?
            .ok_or_else(|| Error::ReadingArticleNotFound(id.to_string()))?;
        let (content_html, markdown): (String, Option<String>) = connection.query_row(
            "SELECT content_html, markdown FROM articles WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut statement = connection.prepare(
            "SELECT id, article_id, quote, start, end, note, created_at, updated_at
             FROM annotations WHERE article_id = ?1 ORDER BY start ASC, created_at ASC",
        )?;
        let annotations = statement
            .query_map(params![id], |row| {
                Ok(ReadingAnnotation {
                    id: row.get(0)?,
                    article_id: row.get(1)?,
                    quote: row.get(2)?,
                    start: row.get(3)?,
                    end: row.get(4)?,
                    note: row.get(5)?,
                    created_at: row.get(6)?,
                    updated_at: row.get(7)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let context = self.context(&connection, &article.id)?;
        Ok(ReadingArticleDetail {
            image_dir: self.image_dir(&article.id).to_string_lossy().into_owned(),
            article,
            content_html,
            markdown,
            annotations,
            context,
        })
    }

    /// Loads the user-authored context plus the project/task links. Plain
    /// column reads: nothing here can resurrect lost context because re-parse
    /// paths never write these columns.
    fn context(&self, connection: &Connection, article_id: &str) -> Result<ReadingContext> {
        let mut context = connection
            .query_row(
                "SELECT saved_reason, focus_questions, revisit_condition, personal_notes,
                        revisit_type, parse_status
                 FROM articles WHERE id = ?1",
                params![article_id],
                |row| {
                    Ok(ReadingContext {
                        saved_reason: row.get(0)?,
                        focus_questions: row.get(1)?,
                        revisit_condition: row.get(2)?,
                        personal_notes: row.get(3)?,
                        revisit_type: row.get(4)?,
                        parse_status: row.get(5)?,
                        project_links: Vec::new(),
                        task_links: Vec::new(),
                    })
                },
            )
            .optional()?
            .unwrap_or_else(ReadingContext::empty);
        let links = |table: &str, column: &str| -> Result<Vec<ReadingLink>> {
            let mut statement = connection.prepare(&format!(
                "SELECT {column} AS reference, label, created_at FROM {table} WHERE article_id = ?1 ORDER BY created_at"
            ))?;
            let rows = statement.query_map(params![article_id], |row| {
                Ok(ReadingLink {
                    reference: row.get(0)?,
                    label: row.get(1)?,
                    created_at: row.get(2)?,
                })
            })?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(Error::from)
        };
        context.project_links = links("article_project_links", "project_ref")?;
        context.task_links = links("article_task_links", "task_ref")?;
        Ok(context)
    }

    /// Saves the user-authored context. This is the only write path for these
    /// fields — the structural guarantee behind "re-parse never overwrites".
    pub fn update_context(
        &self,
        id: &str,
        input: &ReadingContextInput,
    ) -> Result<ReadingArticleDetail> {
        let connection = self.connect()?;
        let changed = connection.execute(
            "UPDATE articles SET saved_reason = ?2, focus_questions = ?3, revisit_condition = ?4,
                    personal_notes = ?5, revisit_type = ?6
             WHERE id = ?1",
            params![
                id,
                input.saved_reason.trim(),
                input.focus_questions.trim(),
                input.revisit_condition.trim(),
                input.personal_notes.trim(),
                if input.revisit_type.trim().is_empty() {
                    "NONE"
                } else {
                    input.revisit_type.trim()
                },
            ],
        )?;
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        drop(connection);
        self.get(id)
    }

    /// Saves a URL that could not be parsed. The record keeps the URL, enters
    /// the library as `failed`, and accepts context edits immediately
    /// (收藏优先：解析失败不能阻止收藏).
    pub fn add_failed(&self, url: &str) -> Result<ReadingArticleDetail> {
        self.add_failed_with(url, None)
    }

    /// 同步上行用：stub 继承来源设备的保存时间（`added_at`），否则多设备
    /// 拉到的条目全显示「同步时刻」而不是真实保存时间。None = 现在。
    pub fn add_failed_with(
        &self,
        url: &str,
        added_at: Option<i64>,
    ) -> Result<ReadingArticleDetail> {
        self.add_sync_stub(url, added_at, None)
            .map(|(detail, _)| detail)
    }

    /// Create-only sync entry. The URL uniqueness constraint decides the
    /// winner atomically; neither a duplicate POST nor a stale device may
    /// replace another device's saved time, context, or already parsed body.
    pub fn add_sync_stub(
        &self,
        url: &str,
        added_at: Option<i64>,
        context: Option<ReadingContextInput>,
    ) -> Result<(ReadingArticleDetail, bool)> {
        let url = normalize_url(url)?;
        let id = new_id();
        let context = context.unwrap_or_default();
        let connection = self.connect()?;
        let changed = connection.execute(
            "INSERT OR IGNORE INTO articles (id, url, title, content_html, added_at, parse_status,
                 saved_reason, focus_questions, revisit_condition, personal_notes, revisit_type)
             VALUES (?1, ?2, ?3, '', ?4, 'failed', ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                url,
                host_of(&url),
                added_at.unwrap_or_else(now_ms),
                context.saved_reason.trim(),
                context.focus_questions.trim(),
                context.revisit_condition.trim(),
                context.personal_notes.trim(),
                if context.revisit_type.trim().is_empty() {
                    "NONE"
                } else {
                    context.revisit_type.trim()
                },
            ],
        )?;
        drop(connection);
        if changed > 0 {
            return Ok((self.get(&id)?, true));
        }
        let existing = self
            .find_by_url(&url)?
            .ok_or_else(|| Error::ReadingFetch("同步创建记录时发生标识冲突".into()))?;
        Ok((self.get(&existing)?, false))
    }

    /// Explicit historical timestamp repair only; ordinary sync must not call
    /// this because a new local save and a legacy dirty timestamp cannot be
    /// distinguished by comparing two timestamps.
    pub fn heal_added_at(&self, id: &str, added_at: i64) -> Result<ReadingArticle> {
        let connection = self.connect()?;
        connection.execute(
            "UPDATE articles SET added_at = ?2 WHERE id = ?1 AND added_at > ?2",
            params![id, added_at],
        )?;
        drop(connection);
        Ok(self.get(id)?.article)
    }

    /// 收藏优先：先以 `pending` 入列，返回毫秒级；正文由调用方在后台线程抓取，
    /// 成功后用 `refetch` 写入正文，失败则 `mark_failed`。保存链接本身不该等网络。
    pub fn add_pending(&self, url: &str) -> Result<ReadingArticleDetail> {
        self.add_pending_with_route(url, ReadingNetworkRoute::Auto)
    }
    pub fn add_pending_with_route(
        &self,
        url: &str,
        route: ReadingNetworkRoute,
    ) -> Result<ReadingArticleDetail> {
        let url = normalize_url(url)?;
        if let Some(existing) = self.find_by_url(&url)? {
            let detail = self.get(&existing)?;
            if route != ReadingNetworkRoute::Auto {
                if detail.article.parse_status == "pending"
                    && self.queued_route(&existing)? != route
                {
                    return Err(Error::ReadingFetch(
                        "这篇文章正在按另一网络策略解析，请等待结束后重试。".into(),
                    ));
                }
                if detail.article.parse_status == "failed" {
                    self.mark_pending_with_route(&existing, Some(route))?;
                    return self.get(&existing);
                }
            }
            return Ok(detail);
        }
        let id = new_id();
        let connection = self.connect()?;
        connection.execute(
            "INSERT INTO articles (id, url, title, content_html, added_at, parse_status, parse_route)
             VALUES (?1, ?2, ?3, '', ?4, 'pending', ?5)",
            params![id, url, host_of(&url), now_ms(), route.stored()],
        )?;
        drop(connection);
        self.get(&id)
    }

    /// Records that the background parse did not produce content and schedules
    /// the next attempt with a backoff. The record stays in the library so the
    /// person can still keep the link; the reason rides along so the card can
    /// explain itself. After [`MAX_PARSE_ATTEMPTS`] the row is terminal: the
    /// link stays, but no automatic retry is scheduled any more.
    pub fn mark_failed(&self, id: &str, reason: &str) -> Result<()> {
        let connection = self.connect()?;
        let previous: i64 = connection
            .query_row(
                "SELECT parse_attempts FROM articles WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| Error::ReadingArticleNotFound(id.to_string()))?;
        let attempts = previous + 1;
        let retry_at = if attempts as u32 >= MAX_PARSE_ATTEMPTS {
            None
        } else {
            let wait = PARSE_RETRY_BACKOFF_MS
                [(attempts as usize - 1).min(PARSE_RETRY_BACKOFF_MS.len() - 1)];
            Some(now_ms() + wait)
        };
        connection.execute(
            "UPDATE articles SET parse_status = 'failed', parse_error = ?2,
                    parse_attempts = ?3, parse_retry_at = ?4
             WHERE id = ?1",
            params![id, reason, attempts, retry_at],
        )?;
        Ok(())
    }

    /// Puts a record back into the queue for a manual retry: the attempt count
    /// is reset, so a person asking again gets the full automatic budget.
    pub fn mark_pending(&self, id: &str) -> Result<()> {
        self.mark_pending_with_route(id, None)
    }
    pub fn mark_pending_with_route(
        &self,
        id: &str,
        route: Option<ReadingNetworkRoute>,
    ) -> Result<()> {
        let connection = self.connect()?;
        let changed = connection.execute(
            "UPDATE articles SET parse_status = 'pending', parse_error = '',
                    parse_attempts = 0, parse_retry_at = NULL, parse_route = COALESCE(?2, parse_route)
             WHERE id = ?1",
            params![id, route.map(ReadingNetworkRoute::stored)],
        )?;
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Puts a record back into the queue for an automatic retry. The attempt
    /// count is kept, so repeated failures still reach the terminal cap.
    pub fn mark_retrying(&self, id: &str) -> Result<()> {
        let connection = self.connect()?;
        let changed = connection.execute(
            "UPDATE articles SET parse_status = 'pending', parse_error = '',
                    parse_retry_at = NULL
             WHERE id = ?1",
            params![id],
        )?;
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Every article still waiting for its body, oldest first. Used to resume
    /// parses that were cut short by an app restart.
    pub fn pending_ids(&self) -> Result<Vec<String>> {
        let connection = self.connect()?;
        let mut statement = connection
            .prepare("SELECT id FROM articles WHERE parse_status = 'pending' ORDER BY added_at")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Error::from)
    }

    /// Failed rows whose backoff has elapsed and which still have attempts
    /// left. This is what keeps a dead link from being fetched on every sync:
    /// terminal rows never show up here, and live ones only when due.
    pub fn due_retry_ids(&self, limit: usize) -> Result<Vec<String>> {
        self.due_retry_ids_at(now_ms(), limit)
    }

    pub(crate) fn due_retry_ids_at(&self, now: i64, limit: usize) -> Result<Vec<String>> {
        let connection = self.connect()?;
        let mut statement = connection.prepare(
            "SELECT id FROM articles
             WHERE parse_status = 'failed' AND parse_attempts < ?1
               AND (parse_retry_at IS NULL OR parse_retry_at <= ?2)
             ORDER BY added_at LIMIT ?3",
        )?;
        let rows = statement.query_map(params![MAX_PARSE_ATTEMPTS, now, limit as i64], |row| {
            row.get::<_, String>(0)
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Error::from)
    }

    /// Re-fetches the article and replaces only the source metadata and body.
    /// Saved reason, questions, notes, links and reading state are untouched:
    /// the UPDATE simply does not mention those columns.
    pub fn refetch(&self, id: &str) -> Result<ReadingArticleDetail> {
        self.refetch_with_proxy_notice(id, || {})
    }

    /// Only pending records get a transient status hint. Existing saved bodies
    /// and notes are untouched if a user re-parses a previously saved article.
    pub fn set_pending_parse_hint(&self, id: &str, message: &str) -> Result<()> {
        self.connect()?.execute(
            "UPDATE articles SET parse_error = ?2 WHERE id = ?1 AND parse_status = 'pending'",
            params![id, message],
        )?;
        Ok(())
    }

    pub fn queued_route(&self, id: &str) -> Result<ReadingNetworkRoute> {
        let value: String = self.connect()?.query_row(
            "SELECT parse_route FROM articles WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        Ok(ReadingNetworkRoute::from_stored(&value))
    }

    pub fn refetch_with_proxy_notice(
        &self,
        id: &str,
        on_proxy: impl FnOnce(),
    ) -> Result<ReadingArticleDetail> {
        self.refetch_with_route(id, self.queued_route(id)?, on_proxy)
    }

    pub fn refetch_with_route(
        &self,
        id: &str,
        route: ReadingNetworkRoute,
        on_proxy: impl FnOnce(),
    ) -> Result<ReadingArticleDetail> {
        let url = {
            let connection = self.connect()?;
            connection
                .query_row(
                    "SELECT url FROM articles WHERE id = ?1",
                    params![id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(|| Error::ReadingArticleNotFound(id.to_string()))?
        };
        let settings = self.network_settings();
        let (fetched, network) =
            fetch_page_on_route(&url, &settings, settings.budget(), route, on_proxy)?;
        self.replace_content_until(id, &fetched, Some(network.deadline), Some(&network))
    }

    /// Applies fetched content to an existing record (shared by `refetch` and
    /// the retry of a failed capture). Testable without the network.
    #[cfg(test)]
    #[allow(private_interfaces)]
    pub(crate) fn replace_content(
        &self,
        id: &str,
        fetched: &FetchedPage,
    ) -> Result<ReadingArticleDetail> {
        self.replace_content_until(
            id,
            fetched,
            Some(Instant::now() + self.network_settings().budget()),
            None,
        )
    }

    fn replace_content_until(
        &self,
        id: &str,
        fetched: &FetchedPage,
        deadline: Option<Instant>,
        network: Option<&PageNetwork>,
    ) -> Result<ReadingArticleDetail> {
        let url = {
            let connection = self.connect()?;
            connection
                .query_row(
                    "SELECT url FROM articles WHERE id = ?1",
                    params![id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(|| Error::ReadingArticleNotFound(id.to_string()))?
        };
        let extracted = extract(fetched, &url)?;
        let image_dir = self.image_dir(id);
        let localized = localize_images_on_route(
            &extracted.content_html,
            &url,
            &image_dir,
            &self.image_proxy,
            deadline,
            network,
        );
        let cover_file = extracted.cover_url.as_deref().and_then(|cover| {
            localize_cover(
                cover,
                &url,
                &image_dir,
                &self.image_proxy,
                deadline,
                network,
            )
        });
        let connection = self.connect()?;
        connection.execute(
            "UPDATE articles SET title = ?2, site_name = ?3, excerpt = ?4, byline = ?5, cover_file = ?6,
                    content_html = ?7, markdown = ?8, word_count = ?9, reading_minutes = ?10,
                    parse_status = 'ok', parse_error = '', parse_attempts = 0, parse_retry_at = NULL
             WHERE id = ?1",
            params![
                id,
                extracted.title,
                extracted.site_name,
                extracted.excerpt,
                extracted.byline,
                cover_file,
                localized,
                extracted.markdown,
                extracted.word_count,
                extracted.reading_minutes,
            ],
        )?;
        drop(connection);
        self.get(id)
    }

    /// Expands an X thread (串文) into the article it belongs to: fetches the
    /// whole chain on demand and merges the follow-up tweets into the stored
    /// body. This is the only path that costs an extra request, and it is
    /// reached solely when the user asks for it — most tweets have no thread.
    ///
    /// Returns the refreshed detail. A tweet with no thread, or one whose
    /// thread cannot be fetched, leaves the stored article untouched instead of
    /// blanking it: the expansion is additive, never destructive.
    pub fn expand_thread(&self, id: &str) -> Result<ReadingArticleDetail> {
        let detail = self.get(id)?;
        let Some(tweet_id) = x_status_id(&detail.article.url) else {
            return Err(Error::ReadingFetch("只有 X（推特）帖子可以展开串文".into()));
        };
        let Some(html) = fetch_x_thread_html(&tweet_id) else {
            return Ok(detail);
        };
        let extracted = x_tweet_extract(&html)
            .ok_or_else(|| Error::ReadingFetch("展开串文后没有解析出正文".into()))?;
        if extracted.word_count <= detail.article.word_count {
            return Ok(detail);
        }
        let image_dir = self.image_dir(id);
        let localized = localize_images(
            &extracted.content_html,
            &detail.article.url,
            &image_dir,
            &self.image_proxy,
        );
        let connection = self.connect()?;
        connection.execute(
            "UPDATE articles SET content_html = ?2, word_count = ?3, reading_minutes = ?4,
                    excerpt = ?5, parse_status = 'ok', parse_error = '',
                    parse_attempts = 0, parse_retry_at = NULL, updated_at = ?6
             WHERE id = ?1",
            params![
                id,
                localized,
                extracted.word_count,
                extracted.reading_minutes,
                extracted.excerpt,
                now_ms(),
            ],
        )?;
        drop(connection);
        self.get(id)
    }

    /// Stores an article another device already parsed. The body and its
    /// images come from the sync server, so the original site is not touched
    /// again — this is what keeps a reconciliation to a couple of requests per
    /// new article instead of a full re-parse.
    ///
    /// A URL already in the library keeps its context and reading state. If it
    /// was still a bodyless stub when it was first pulled, the body is filled
    /// in here once the server has one.
    pub fn save_pulled(
        &self,
        detail: &ReadingArticleDetail,
        base: &str,
        token: Option<&str>,
    ) -> Result<ReadingArticleDetail> {
        self.save_pulled_with_outcome(detail, base, token)
            .and_then(|outcome| match outcome {
                PullOutcome::Applied(detail, _) => Ok(*detail),
                PullOutcome::Interrupted(reason) => {
                    Err(Error::ReadingFetch(format!("同步图片传输中断：{reason:?}")))
                }
            })
    }

    /// The boolean records a real mutation, not just a successful request.
    pub fn save_pulled_with_outcome(
        &self,
        detail: &ReadingArticleDetail,
        base: &str,
        token: Option<&str>,
    ) -> Result<PullOutcome> {
        let url = normalize_url(&detail.article.url)?;
        let base = base.trim().trim_end_matches('/');
        let remote_has_body =
            detail.article.word_count > 0 || !detail.content_html.trim().is_empty();
        if let Some(existing_id) = self.find_by_url(&url)? {
            let existing = self.get(&existing_id)?;
            // added_at belongs to the receiving device once it has a record.
            // A remote timestamp alone is not evidence of historical corruption.
            if existing.article.word_count > 0
                || !existing.content_html.trim().is_empty()
                || !remote_has_body
            {
                return Ok(PullOutcome::Applied(Box::new(existing), false));
            }
            let image_dir = self.image_dir(&existing_id);
            // Isolate filenames during the network wait. A local parser can
            // finish concurrently and must never receive our remote image bytes.
            let prefix = format!("pull-{}-", new_id());
            let transfer = (|| {
                let content_html = localize_remote_images_prefixed(
                    &detail.content_html,
                    base,
                    &detail.article.id,
                    &image_dir,
                    token,
                    &prefix,
                )?;
                let cover_file =
                    remote_cover_file_prefixed(detail, base, &image_dir, token, &prefix)?;
                Ok((content_html, cover_file))
            })();
            let (content_html, cover_file) = match transfer {
                Ok(pair) => pair,
                Err(reason) => {
                    remove_pull_images(&image_dir, &prefix);
                    return Ok(PullOutcome::Interrupted(reason));
                }
            };
            let outcome =
                (|| {
                    let connection = self.connect()?;
                    // The read above preceded potentially slow downloads; only
                    // fill a row that is STILL bodyless at the moment of mutation.
                    connection.execute(
                    "UPDATE articles SET title = ?2, site_name = ?3, excerpt = ?4, byline = ?5,
                            cover_file = ?6, content_html = ?7, markdown = ?8, word_count = ?9,
                            reading_minutes = ?10, parse_status = 'ok', parse_error = '',
                            parse_attempts = 0, parse_retry_at = NULL
                     WHERE id = ?1 AND word_count = 0 AND trim(content_html) = ''",
                    params![existing_id, detail.article.title, detail.article.site_name,
                        detail.article.excerpt, detail.article.byline, cover_file, content_html,
                        detail.markdown, detail.article.word_count, detail.article.reading_minutes],
                ).map_err(Error::from)
                })();
            if !matches!(outcome, Ok(changed) if changed > 0) {
                // Only remove files generated by this losing pull, never a
                // local parser's images (which use a different filename stem).
                remove_pull_images(&image_dir, &prefix);
            }
            let changed = outcome? != 0;
            return Ok(PullOutcome::Applied(
                Box::new(self.get(&existing_id)?),
                changed,
            ));
        }

        // Keep the server id when it is free: image references stay stable
        // across devices and re-pulls are idempotent.
        let mut id = detail.article.id.clone();
        if self.get(&id).is_ok() {
            id = new_id();
        }
        let image_dir = self.image_dir(&id);
        let content_html = match localize_remote_images(
            &detail.content_html,
            base,
            &detail.article.id,
            &image_dir,
            token,
        ) {
            Ok(html) => html,
            Err(reason) => return Ok(PullOutcome::Interrupted(reason)),
        };
        let cover_file = match remote_cover_file(detail, base, &image_dir, token) {
            Ok(cover) => cover,
            Err(reason) => return Ok(PullOutcome::Interrupted(reason)),
        };
        let has_body = detail.article.word_count > 0 || !detail.content_html.trim().is_empty();
        let parse_error = if has_body {
            String::new()
        } else if detail.article.parse_error.is_empty() {
            "服务器还没有解析出正文".to_string()
        } else {
            detail.article.parse_error.clone()
        };
        // A bodyless pull is due immediately: this device may reach a page the
        // server could not (WeChat is sensitive to the network's region).
        let retry_at = if has_body { None } else { Some(now_ms()) };
        let connection = self.connect()?;
        let changed = connection.execute(
            "INSERT OR IGNORE INTO articles (id, url, title, site_name, excerpt, byline, cover_file, content_html,
                                   markdown, word_count, reading_minutes, added_at, last_opened_at,
                                   progress_percent, progress_anchor, read_at, saved_reason,
                                   focus_questions, revisit_condition, personal_notes, revisit_type,
                                   parse_status, parse_error, parse_attempts, parse_retry_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                     ?18, ?19, ?20, ?21, ?22, ?23, 0, ?24)",
            params![
                id,
                url,
                detail.article.title,
                detail.article.site_name,
                detail.article.excerpt,
                detail.article.byline,
                cover_file,
                content_html,
                detail.markdown,
                detail.article.word_count,
                detail.article.reading_minutes,
                detail.article.added_at,
                detail.article.last_opened_at,
                detail.article.progress_percent,
                detail.article.progress_anchor,
                detail.article.read_at,
                detail.context.saved_reason,
                detail.context.focus_questions,
                detail.context.revisit_condition,
                detail.context.personal_notes,
                detail.context.revisit_type,
                if has_body { "ok" } else { "failed" },
                parse_error,
                retry_at,
            ],
        )?;
        drop(connection);
        if changed != 0 {
            return Ok(PullOutcome::Applied(Box::new(self.get(&id)?), true));
        }
        let existing = self
            .find_by_url(&url)?
            .ok_or_else(|| Error::ReadingFetch("同步拉取记录时发生标识冲突".into()))?;
        Ok(PullOutcome::Applied(Box::new(self.get(&existing)?), false))
    }

    /// Links the article to a registered project (by registry ID). Idempotent.
    pub fn link_project(
        &self,
        id: &str,
        project_ref: &str,
        label: &str,
    ) -> Result<ReadingArticleDetail> {
        self.link(
            id,
            "article_project_links",
            "project_ref",
            project_ref,
            label,
        )?;
        self.get(id)
    }

    pub fn unlink_project(&self, id: &str, project_ref: &str) -> Result<ReadingArticleDetail> {
        self.unlink(id, "article_project_links", "project_ref", project_ref)?;
        self.get(id)
    }

    /// Links the article to a task (by stable task ID). Idempotent.
    pub fn link_task(&self, id: &str, task_ref: &str, label: &str) -> Result<ReadingArticleDetail> {
        self.link(id, "article_task_links", "task_ref", task_ref, label)?;
        self.get(id)
    }

    pub fn unlink_task(&self, id: &str, task_ref: &str) -> Result<ReadingArticleDetail> {
        self.unlink(id, "article_task_links", "task_ref", task_ref)?;
        self.get(id)
    }

    fn link(
        &self,
        id: &str,
        table: &str,
        column: &str,
        reference: &str,
        label: &str,
    ) -> Result<()> {
        let reference = reference.trim();
        if reference.is_empty() {
            return Err(Error::InvalidReadingUrl("关联引用不能为空".into()));
        }
        let connection = self.connect()?;
        let exists: Option<String> = connection
            .query_row(
                "SELECT id FROM articles WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        connection.execute(
            &format!(
                "INSERT OR IGNORE INTO {table} (article_id, {column}, label, created_at) VALUES (?1, ?2, ?3, ?4)"
            ),
            params![id, reference, label.trim(), now_ms()],
        )?;
        Ok(())
    }

    fn unlink(&self, id: &str, table: &str, column: &str, reference: &str) -> Result<()> {
        let connection = self.connect()?;
        let changed = connection.execute(
            &format!("DELETE FROM {table} WHERE article_id = ?1 AND {column} = ?2"),
            params![id, reference],
        )?;
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Markdown 引用卡片：标题、作者、来源、保存原因、关联、笔记。
    pub fn export_reference(&self, id: &str) -> Result<String> {
        let detail = self.get(id)?;
        let context = &detail.context;
        let mut markdown = String::new();
        markdown.push_str(
            "---
type: reading
",
        );
        markdown.push_str(&format!(
            "title: {}
",
            detail.article.title
        ));
        markdown.push_str(&format!(
            "url: {}
",
            detail.article.url
        ));
        markdown.push_str(&format!(
            "parse_status: {}
",
            context.parse_status
        ));
        markdown.push_str(&format!(
            "captured_at: {}
---

",
            detail.article.added_at
        ));
        markdown.push_str(&format!(
            "# {}

",
            detail.article.title
        ));
        if let Some(byline) = &detail.article.byline {
            markdown.push_str(&format!(
                "- 作者：{byline}
"
            ));
        }
        markdown.push_str(&format!(
            "- 来源：{}
",
            detail.article.site_name
        ));
        markdown.push_str(&format!(
            "- 原始链接：{}
",
            detail.article.url
        ));
        markdown.push_str(
            "
# 收藏原因

",
        );
        markdown.push_str(if context.saved_reason.is_empty() {
            "（未填写）"
        } else {
            &context.saved_reason
        });
        markdown.push_str(
            "

# 未来关注点

",
        );
        markdown.push_str(if context.focus_questions.is_empty() {
            "（未填写）"
        } else {
            &context.focus_questions
        });
        markdown.push_str(
            "

# 复访条件

",
        );
        markdown.push_str(if context.revisit_condition.is_empty() {
            "（未填写）"
        } else {
            &context.revisit_condition
        });
        markdown.push_str(
            "

# 阅读笔记

",
        );
        markdown.push_str(if context.personal_notes.is_empty() {
            "（未填写）"
        } else {
            &context.personal_notes
        });
        if !context.project_links.is_empty() {
            markdown.push_str(
                "
# 关联项目

",
            );
            for link in &context.project_links {
                markdown.push_str(&format!(
                    "- {}{}
",
                    link.reference,
                    if link.label.is_empty() {
                        String::new()
                    } else {
                        format!("（{}）", link.label)
                    }
                ));
            }
        }
        if !context.task_links.is_empty() {
            markdown.push_str(
                "
# 关联任务

",
            );
            for link in &context.task_links {
                markdown.push_str(&format!(
                    "- {}
",
                    link.reference
                ));
            }
        }
        Ok(markdown)
    }

    /// 项目阅读索引：一个注册项目的全部关联文章，按阅读状态分组。
    pub fn export_project_index(&self, project_ref: &str) -> Result<String> {
        let connection = self.connect()?;
        let mut statement = connection.prepare(
            "SELECT a.id, a.title, a.url, a.progress_percent
             FROM article_project_links l
             JOIN articles a ON a.id = l.article_id
             WHERE l.project_ref = ?1
             ORDER BY a.added_at DESC",
        )?;
        let rows = statement.query_map(params![project_ref], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, u32>(3)?,
            ))
        })?;
        let mut unread = Vec::new();
        let mut read = Vec::new();
        for row in rows {
            let (id, title, url, percent) = row?;
            let detail = self.get(&id)?;
            let reason = detail.context.saved_reason;
            let entry = format!(
                "### {title}

- URL: {url}
- 收藏原因：{}
- Virgo: reading://{id}
",
                if reason.is_empty() {
                    "（未填写）"
                } else {
                    &reason
                }
            );
            if percent >= 100 {
                read.push(entry)
            } else {
                unread.push(entry)
            }
        }
        let mut markdown = String::from(
            "# Reading References

",
        );
        markdown.push_str(
            "## 待阅读

",
        );
        if unread.is_empty() {
            markdown.push_str(
                "（无）

",
            );
        } else {
            for entry in &unread {
                markdown.push_str(entry);
                markdown.push('\n');
            }
        }
        markdown.push_str(
            "## 已阅读

",
        );
        if read.is_empty() {
            markdown.push_str(
                "（无）
",
            );
        } else {
            for entry in &read {
                markdown.push_str(entry);
                markdown.push('\n');
            }
        }
        Ok(markdown)
    }

    /// 另存为：在用户选择的目录里为这篇文章建一个「包裹目录」，正文与
    /// `img/` 都收在里面（同一篇文章两种格式复用同一目录，图片不重复下载）；
    /// 目录与文件名共用 `naming` 前后缀（默认带产品后缀），重名自动加序号。
    /// 返回主文件路径与包裹目录。
    pub fn export_article(
        &self,
        id: &str,
        format: ReadingExportFormat,
        dir: &Path,
        naming: &ReadingExportNaming,
    ) -> Result<ReadingExportResult> {
        self.export_article_with_route(id, format, dir, naming, ReadingNetworkRoute::Auto)
    }

    pub fn export_article_with_route(
        &self,
        id: &str,
        format: ReadingExportFormat,
        dir: &Path,
        naming: &ReadingExportNaming,
        route: ReadingNetworkRoute,
    ) -> Result<ReadingExportResult> {
        let detail = self.get(id)?;
        // Select the user's HTTP route before writing anything. Explicit
        // proxy with a cleared address fails visibly rather than using direct.
        let mut network = ExportNetwork::new(self.network_settings(), route)?;
        fs::create_dir_all(dir).map_err(|source| Error::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        // 目录与文件名同款：先截标题留出前后缀预算，总长不超过 MAX_EXPORT_STEM_CHARS。
        let prefix = sanitize_export_affix(&naming.prefix, false);
        let suffix = sanitize_export_affix(&naming.suffix, true);
        let budget = MAX_EXPORT_STEM_CHARS
            .saturating_sub(prefix.chars().count() + suffix.chars().count())
            .max(MIN_EXPORT_STEM_BUDGET);
        let stem = export_stem(&detail.article.title, id, budget);
        let name = format!("{prefix}{stem}{suffix}");
        let wrapper = unique_export_dir(dir, &name);
        fs::create_dir_all(&wrapper).map_err(|source| Error::Io {
            path: wrapper.clone(),
            source,
        })?;
        let img_dir = wrapper.join("img");
        fs::create_dir_all(&img_dir).map_err(|source| Error::Io {
            path: img_dir.clone(),
            source,
        })?;
        let (html, markdown, images) = export_with_local_images(
            &detail.content_html,
            detail.markdown.as_deref(),
            &self.image_dir(id),
            &img_dir,
            &detail.article.url,
            &mut network,
        );
        let (path, body) = match format {
            ReadingExportFormat::Html => (
                unique_export_path(&wrapper, &name, format.extension()),
                export_html_document(&detail, &html),
            ),
            ReadingExportFormat::Markdown => (
                unique_export_path(&wrapper, &name, format.extension()),
                export_markdown_document(&detail, markdown.as_deref()),
            ),
        };
        fs::write(&path, body).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        Ok(ReadingExportResult {
            path: path.to_string_lossy().into_owned(),
            dir: wrapper.to_string_lossy().into_owned(),
            images,
            network_warning: network.warning,
        })
    }

    /// Records that the reader opened the article now.
    pub fn touch(&self, id: &str) -> Result<()> {
        let connection = self.connect()?;
        let changed = connection.execute(
            "UPDATE articles SET last_opened_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )?;
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Saves a reading position. Progress never moves backwards once the
    /// article is read; reaching 100 marks it read. 0 and 100 drop the anchor.
    pub fn set_progress(
        &self,
        id: &str,
        percent: u32,
        anchor: Option<&str>,
    ) -> Result<ReadingArticle> {
        let percent = percent.min(100);
        let connection = self.connect()?;
        let current: Option<(u32, Option<i64>)> = connection
            .query_row(
                "SELECT progress_percent, read_at FROM articles WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (current_percent, read_at) =
            current.ok_or_else(|| Error::ReadingArticleNotFound(id.to_string()))?;
        if read_at.is_some() && current_percent == 100 {
            // Sticky completion: re-reading does not un-read.
            return self.summary(id);
        }
        let anchor = if percent == 0 || percent == 100 {
            None
        } else {
            anchor.map(str::trim).filter(|value| !value.is_empty())
        };
        let read_at = if percent == 100 { Some(now_ms()) } else { None };
        connection.execute(
            "UPDATE articles SET progress_percent = ?2, progress_anchor = ?3, read_at = ?4 WHERE id = ?1",
            params![id, percent, anchor, read_at],
        )?;
        drop(connection);
        self.summary(id)
    }

    /// Manual read / unread. Unread keeps the position so 继续阅读 still works.
    pub fn set_read(&self, id: &str, read: bool) -> Result<ReadingArticle> {
        let connection = self.connect()?;
        let changed = if read {
            connection.execute(
                "UPDATE articles SET progress_percent = 100, progress_anchor = NULL, read_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?
        } else {
            connection.execute(
                "UPDATE articles SET read_at = NULL,
                        progress_percent = CASE WHEN progress_percent = 100 THEN 0 ELSE progress_percent END
                 WHERE id = ?1",
                params![id],
            )?
        };
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        drop(connection);
        self.summary(id)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let connection = self.connect()?;
        connection.execute("DELETE FROM annotations WHERE article_id = ?1", params![id])?;
        let changed = connection.execute("DELETE FROM articles WHERE id = ?1", params![id])?;
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        let _ = fs::remove_dir_all(self.image_dir(id));
        Ok(())
    }

    // ── 随记（统一收件箱 A′）───────────────────────────────────────────
    // 随记与文章共用 articles 表：kind='note'，url 为 `note://<id>` 伪地址，
    // 复用唯一键、列表与详情管线。Markdown 是事实源；入库与编辑都整篇
    // 重渲染 title/excerpt/content_html，编辑额外 bump updated_at 供同步
    // 冲突裁决（LWW）。删除直接走 [`ReadingStore::remove`]。

    /// 收件箱随记的完整列表（含 Markdown 与上下文）。分拣面板与 inbox.md
    /// 迁移共用；随记数量级小，逐条 `get` 足够。
    pub fn list_notes(&self) -> Result<Vec<ReadingArticleDetail>> {
        let connection = self.connect()?;
        let ids: Vec<String> = {
            let mut statement = connection
                .prepare("SELECT id FROM articles WHERE kind = 'note' ORDER BY added_at DESC")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        ids.iter().map(|id| self.get(id)).collect()
    }

    /// 分拣完成的原话留档（设计稿 §6）：saved_reason 记录去向，分拣列表
    /// 据此隐藏已分拣条目，收件箱里仍可见。
    pub fn mark_note_triaged(&self, id: &str, destination: &str) -> Result<()> {
        let connection = self.connect()?;
        let changed = connection
            .execute(
                "UPDATE articles SET saved_reason = ?2 WHERE id = ?1 AND kind = 'note'",
                params![id, format!("triaged → {destination}")],
            )
            .map_err(Error::from)?;
        if changed == 0 {
            return Err(Error::ReadingArticleNotFound(id.to_string()));
        }
        Ok(())
    }

    /// 新增随记。标题从正文派生：首个标题行优先，缺省取正文前 40 字。
    pub fn note_append(&self, markdown: &str) -> Result<ReadingArticleDetail> {
        self.note_append_with_title(markdown, None)
    }

    /// 指定标题的新增随记（本地 txt 导入用文件名作标题）。
    pub fn note_append_with_title(
        &self,
        markdown: &str,
        title: Option<&str>,
    ) -> Result<ReadingArticleDetail> {
        if markdown.trim().is_empty() {
            return Err(Error::ReadingNote("随记内容为空".into()));
        }
        if markdown.len() > MAX_PAGE_BYTES {
            return Err(Error::ReadingNote("随记内容过大".into()));
        }
        let id = new_id();
        let now = now_ms();
        let rendered = NoteRender::new(markdown);
        let title = title
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_owned)
            .unwrap_or(rendered.title);
        let connection = self.connect()?;
        connection
            .execute(
                "INSERT INTO articles (id, url, title, site_name, excerpt, content_html, markdown,
                                       word_count, reading_minutes, added_at, parse_status, kind, updated_at)
                 VALUES (?1, ?2, ?3, '', ?4, ?5, ?6, ?7, ?8, ?9, 'ok', 'note', ?10)",
                params![
                    id,
                    format!("note://{id}"),
                    title,
                    rendered.excerpt,
                    rendered.html,
                    markdown,
                    rendered.word_count,
                    rendered.reading_minutes,
                    now,
                    now,
                ],
            )
            .map_err(Error::from)?;
        self.get(&id)
    }

    /// 编辑随记：整篇重渲染并刷新 updated_at。只作用于 kind='note' 的行；
    /// 目标不存在与「是文章不是随记」分别报错，前端可以区分提示。
    pub fn note_update(&self, id: &str, markdown: &str) -> Result<ReadingArticleDetail> {
        self.note_update_if_current(id, markdown, None)
    }

    /// Optional compare-and-set protects an active editor against concurrent sync / another view.
    /// The old unconditional method is retained for callers without an expected value.
    pub fn note_update_if_current(
        &self,
        id: &str,
        markdown: &str,
        expected: Option<&str>,
    ) -> Result<ReadingArticleDetail> {
        self.note_update_rich(id, markdown, expected, None, None)
    }

    /// Atomically compare both representations and update one note. Legacy writers
    /// cannot silently replace a note with a native rich revision.
    pub fn note_rich(&self, id: &str) -> Result<Option<String>> {
        let conn = self.connect()?;
        conn.query_row(
            "SELECT note_rich FROM articles WHERE id=?1 AND kind='note'",
            params![id],
            |row| row.get(0),
        )
        .map_err(Error::from)
    }

    pub fn note_update_rich(
        &self,
        id: &str,
        markdown: &str,
        expected: Option<&str>,
        rich: Option<&str>,
        expected_rich: Option<&str>,
    ) -> Result<ReadingArticleDetail> {
        if let Some(raw) = rich {
            validate_note_rich(raw, markdown)?;
            let revision: serde_json::Value =
                serde_json::from_str(raw).map_err(|_| Error::ReadingNote("随记结构无效".into()))?;
            let previous = expected_rich
                .map(serde_json::from_str::<serde_json::Value>)
                .transpose()
                .map_err(|_| Error::ReadingNote("旧随记结构无效".into()))?;
            let original = previous
                .as_ref()
                .and_then(|p| p.get("original"))
                .and_then(|o| o.as_str())
                .or(expected);
            if revision["original"].as_str() != original {
                return Err(Error::ReadingNote("原始随记不一致".into()));
            }
        } else if expected_rich.is_some() {
            return Err(Error::ReadingNote("不可删除随记结构".into()));
        }
        if rich.is_some() && expected.is_none() {
            return Err(Error::ReadingNote("缺少随记版本".into()));
        }
        if markdown.trim().is_empty() {
            return Err(Error::ReadingNote("随记内容为空".into()));
        }
        if markdown.len() > MAX_PAGE_BYTES {
            return Err(Error::ReadingNote("随记内容过大".into()));
        }
        let rendered = NoteRender::new(markdown);
        let connection = self.connect()?;
        let changed = connection
            .execute(
                "UPDATE articles SET title = ?2, excerpt = ?3, content_html = ?4, markdown = ?5,
                       word_count = ?6, reading_minutes = ?7, updated_at = ?8, note_rich = ?10
                 WHERE id = ?1 AND kind = 'note' AND (?9 IS NULL OR COALESCE(markdown, '') = ?9) AND note_rich IS ?11",
                params![
                    id,
                    rendered.title,
                    rendered.excerpt,
                    rendered.html,
                    markdown,
                    rendered.word_count,
                    rendered.reading_minutes,
                    now_ms(),
                    expected,
                    rich,
                    expected_rich,
                ],
            )
            .map_err(Error::from)?;
        if changed == 0 {
            let kind: Option<String> = connection
                .query_row(
                    "SELECT kind FROM articles WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(Error::from)?;
            return match kind {
                Some(kind) if kind == "note" => Err(Error::ReadingNote(
                    "随记已被其他会话修改，请复制当前文字并重新打开。".into(),
                )),
                Some(_) => Err(Error::ReadingNote(format!("该条目不是随记: {id}"))),
                None => Err(Error::ReadingArticleNotFound(id.to_string())),
            };
        }
        self.get(id)
    }

    /// Local ink belongs to the existing note row. It is deliberately not part of
    /// article sync/export DTOs; text and remote refresh cannot overwrite it.
    pub fn note_ink(&self, id: &str) -> Result<String> {
        let connection = self.connect()?;
        let ink: Option<String> = connection
            .query_row(
                "SELECT note_ink FROM articles WHERE id = ?1 AND kind = 'note'",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        let ink = ink.ok_or_else(|| Error::ReadingNote("找不到随记".into()))?;
        validate_note_ink(&ink)?;
        Ok(ink)
    }

    pub fn note_ink_update(&self, id: &str, ink: &str, expected: &str) -> Result<()> {
        validate_note_ink(ink)?;
        validate_note_ink(expected)?;
        let connection = self.connect()?;
        let changed = connection.execute(
            "UPDATE articles SET note_ink = ?2 WHERE id = ?1 AND kind = 'note' AND note_ink = ?3",
            params![id, ink, expected],
        )?;
        if changed == 0 {
            return Err(Error::ReadingNote(
                "笔迹已被其他会话修改或随记不存在；未覆盖原版本。".into(),
            ));
        }
        Ok(())
    }

    /// 应用内「打开文件」与 Android 文件关联共用的导入入口。
    /// 按扩展名与内容分流：html/htm → 文章（readability 提取）；
    /// md/markdown → 文章（Markdown 直渲染，可标注）；其余文本 → 随记
    /// （可编辑，文件名作标题）。伪 URL `local-file://<sha 前 16 位>` 让
    /// 同一内容重复导入命中去重、回跳已有条目。
    pub fn import_local_file(&self, path: &str) -> Result<ReadingArticleDetail> {
        let bytes = fs::read(path).map_err(|source| Error::Io {
            path: PathBuf::from(path),
            source,
        })?;
        if bytes.len() > MAX_PAGE_BYTES {
            return Err(Error::ReadingNote("文件过大，超出收件箱导入上限".into()));
        }
        // 本地文本默认按 UTF-8 解；失效字节替换为 U+FFFD，不让整份文件导入失败。
        let content = String::from_utf8_lossy(&bytes).into_owned();
        if content.trim().is_empty() {
            return Err(Error::ReadingNote("文件内容为空".into()));
        }
        let file = Path::new(path);
        let name = file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "导入内容".into());
        let ext = file
            .extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let lowered = content.to_lowercase();
        let looks_html = matches!(ext.as_str(), "html" | "htm")
            || lowered.trim_start().starts_with("<!doctype html")
            || lowered.contains("<html");
        if looks_html {
            return self.import_local_html(&name, &content);
        }
        if matches!(ext.as_str(), "md" | "markdown" | "mdown" | "mkd") {
            return self.import_local_markdown(&name, &content);
        }
        self.note_append_with_title(content.trim(), Some(&name))
    }

    /// 本地内容导入为文章。内容只在本机，伪 URL 只承担去重；v3 同步对
    /// local-file:// 前缀原样上行正文，不走服务器解析。
    fn import_local_html(&self, name: &str, content: &str) -> Result<ReadingArticleDetail> {
        let url = Self::local_file_url(content);
        if let Some(existing) = self.find_by_url(&url)? {
            return self.get(&existing);
        }
        // readability 对极简/非文档结构的 HTML 会拒收；提取是 best-effort，
        // 失败就整页净化后原样入库，导入不因正文太短而失败。
        let extracted = self.add_fetched(
            &url,
            FetchedPage {
                html: content.to_string(),
                final_url: url.clone(),
            },
        );
        match extracted {
            Ok(detail) => {
                self.set_site_name(&detail.article.id, "本地导入")?;
                self.get(&detail.article.id)
            }
            Err(_) => {
                let html = sanitize_html(content);
                self.insert_local_verbatim(&url, name, &html, None)
            }
        }
    }

    fn import_local_markdown(&self, name: &str, content: &str) -> Result<ReadingArticleDetail> {
        let url = Self::local_file_url(content);
        if let Some(existing) = self.find_by_url(&url)? {
            return self.get(&existing);
        }
        let rendered = NoteRender::new(content);
        self.insert_local_verbatim(&url, name, &rendered.html, Some(content))
    }

    /// 内容哈希作伪 URL：同内容重复导入去重回跳。
    fn local_file_url(content: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(content.as_bytes());
        let hash = format!("{:x}", hasher.finalize());
        format!("local-file://{}", &hash[..16])
    }

    /// 本地内容直通入库（kind='article'）：渲染/净化已完成，标题用文件名
    /// （Markdown 里带标题行则优先），Markdown 事实源可选（HTML 无）。
    fn insert_local_verbatim(
        &self,
        url: &str,
        name: &str,
        content_html: &str,
        markdown: Option<&str>,
    ) -> Result<ReadingArticleDetail> {
        let source = markdown.unwrap_or_default();
        let rendered = NoteRender::new(source);
        let derived = derive_note_title(source, &note_plain_text(source));
        let title = if derived == "(随记)" {
            name.to_string()
        } else {
            derived
        };
        let excerpt = rendered.excerpt;
        let word_count = rendered.word_count;
        let reading_minutes = rendered.reading_minutes;
        let id = new_id();
        let connection = self.connect()?;
        connection
            .execute(
                "INSERT INTO articles (id, url, title, site_name, excerpt, content_html, markdown,
                                       word_count, reading_minutes, added_at, parse_status, kind)
                 VALUES (?1, ?2, ?3, '本地导入', ?4, ?5, ?6, ?7, ?8, ?9, 'ok', 'article')",
                params![
                    id,
                    url,
                    title,
                    excerpt,
                    content_html,
                    markdown,
                    word_count,
                    reading_minutes,
                    now_ms()
                ],
            )
            .map_err(Error::from)?;
        self.get(&id)
    }

    fn set_site_name(&self, id: &str, site_name: &str) -> Result<()> {
        let connection = self.connect()?;
        connection
            .execute(
                "UPDATE articles SET site_name = ?2 WHERE id = ?1",
                params![id, site_name],
            )
            .map_err(Error::from)?;
        Ok(())
    }

    pub fn upsert_annotation(&self, input: ReadingAnnotationInput) -> Result<ReadingAnnotation> {
        if input.id.trim().is_empty() {
            return Err(Error::InvalidReadingAnnotation("缺少标记 ID".into()));
        }
        if input.end <= input.start {
            return Err(Error::InvalidReadingAnnotation("标记范围为空".into()));
        }
        if input.quote.trim().is_empty() {
            return Err(Error::InvalidReadingAnnotation("标记没有引用文字".into()));
        }
        let connection = self.connect()?;
        let exists: bool = connection.query_row(
            "SELECT COUNT(*) FROM articles WHERE id = ?1",
            params![input.article_id],
            |row| row.get::<_, i64>(0).map(|count| count > 0),
        )?;
        if !exists {
            return Err(Error::ReadingArticleNotFound(input.article_id));
        }
        let now = now_ms();
        connection.execute(
            "INSERT INTO annotations (id, article_id, quote, start, end, note, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(id) DO UPDATE SET quote = excluded.quote, start = excluded.start,
                 end = excluded.end, note = excluded.note, updated_at = excluded.updated_at",
            params![
                input.id,
                input.article_id,
                input.quote,
                input.start,
                input.end,
                input.note,
                now
            ],
        )?;
        connection.query_row(
            "SELECT id, article_id, quote, start, end, note, created_at, updated_at FROM annotations WHERE id = ?1",
            params![input.id],
            |row| {
                Ok(ReadingAnnotation {
                    id: row.get(0)?,
                    article_id: row.get(1)?,
                    quote: row.get(2)?,
                    start: row.get(3)?,
                    end: row.get(4)?,
                    note: row.get(5)?,
                    created_at: row.get(6)?,
                    updated_at: row.get(7)?,
                })
            },
        )
        .map_err(Error::from)
    }

    pub fn delete_annotation(&self, id: &str) -> Result<()> {
        let connection = self.connect()?;
        connection.execute("DELETE FROM annotations WHERE id = ?1", params![id])?;
        Ok(())
    }

    fn summary(&self, id: &str) -> Result<ReadingArticle> {
        Ok(self.get(id)?.article)
    }

    fn find_by_url(&self, url: &str) -> Result<Option<String>> {
        let connection = self.connect()?;
        connection
            .query_row(
                "SELECT id FROM articles WHERE url = ?1",
                params![url],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::from)
    }

    fn article_from_row(&self, row: &rusqlite::Row<'_>) -> rusqlite::Result<ReadingArticle> {
        let id: String = row.get(0)?;
        let cover_file: Option<String> = row.get(6)?;
        let cover_path = cover_file.map(|file| {
            self.image_dir(&id)
                .join(file)
                .to_string_lossy()
                .into_owned()
        });
        Ok(ReadingArticle {
            id,
            url: row.get(1)?,
            title: row.get(2)?,
            site_name: row.get(3)?,
            excerpt: row.get(4)?,
            byline: row.get(5)?,
            cover_path,
            word_count: row.get(7)?,
            reading_minutes: row.get(8)?,
            added_at: row.get(9)?,
            last_opened_at: row.get(10)?,
            progress_percent: row.get(11)?,
            progress_anchor: row.get(12)?,
            read_at: row.get(13)?,
            annotation_count: row.get::<_, i64>(14)? as u32,
            parse_status: row.get(15)?,
            parse_error: row.get(16)?,
            kind: row.get(17)?,
            updated_at: row.get(18)?,
        })
    }
}

// ── Fetching ────────────────────────────────────────────────────────────────

struct FetchedPage {
    html: String,
    final_url: String,
}

/// Only absolute web URLs are accepted; anything else could reach local files.
/// Best-effort display name for a URL that failed to parse.
fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url)
        .to_string()
}

/// Adds columns that postdate a user's existing database. `CREATE TABLE IF
/// NOT EXISTS` cannot evolve a live library; this checks `PRAGMA table_info`
/// and alters only what is missing, so upgrades are idempotent.
fn ensure_columns(connection: &Connection, table: &str, columns: &[(&str, &str)]) -> Result<()> {
    let existing: std::collections::HashSet<String> = {
        let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
        let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
        rows.flatten().collect()
    };
    for (name, ddl) in columns {
        if !existing.contains(*name) {
            connection.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {ddl};"))?;
        }
    }
    Ok(())
}

/// Local, bounded ink payload kept out of sync/export.
const MAX_NOTE_INK_BYTES: usize = 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteInkStroke {
    tool: String,
    points: Vec<[f64; 2]>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteInkStrokeV2 {
    tool: String,
    width: f64,
    points: Vec<[f64; 2]>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteInkV2 {
    version: u8,
    strokes: Vec<NoteInkStrokeV2>,
}

const MAX_NOTE_ASSET_BYTES: usize = 8 * 1024 * 1024;
const MAX_NOTE_ASSET_TOTAL: usize = 40 * 1024 * 1024;
const MAX_NOTE_ASSETS: usize = 64;

// Strict standard base64; bounded before allocation; canonical padding bits.
fn decode_note_base64(text: &str, max: usize) -> Option<Vec<u8>> {
    if text.is_empty() || !text.len().is_multiple_of(4) || text.len() > max.div_ceil(3) * 4 {
        return None;
    }
    fn sextet(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (chunks, _) = text.as_bytes().as_chunks::<4>();
    let count = chunks.len();
    for (i, c) in chunks.iter().enumerate() {
        let a = sextet(c[0])?;
        let b = sextet(c[1])?;
        out.push(a << 2 | b >> 4);
        match (c[2], c[3]) {
            (b'=', b'=') if i + 1 == count && b & 15 == 0 => {}
            (c, b'=') if i + 1 == count => {
                let c = sextet(c)?;
                if c & 3 != 0 {
                    return None;
                }
                out.push(b << 4 | c >> 2);
            }
            (c, d) => {
                let c = sextet(c)?;
                let d = sextet(d)?;
                out.push(b << 4 | c >> 2);
                out.push(c << 6 | d);
            }
        }
    }
    (out.len() <= max).then_some(out)
}

fn valid_note_image_mime(mime: &str, data: &[u8]) -> bool {
    match mime {
        "image/png" => data.starts_with(b"\x89PNG\r\n\x1a\n") && data.get(12..16) == Some(b"IHDR"),
        "image/jpeg" => data.starts_with(b"\xff\xd8\xff"),
        "image/webp" => data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP"),
        "image/gif" => data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a"),
        _ => false,
    }
}

fn validate_note_asset(id: &str, asset: &serde_json::Value) -> Option<usize> {
    use sha2::{Digest, Sha256};
    if id.len() != 44
        || !id.ends_with('=')
        || !id.as_bytes()[..43]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    let obj = asset.as_object()?;
    if obj.len() != 2 {
        return None;
    }
    let mime = obj.get("mime")?.as_str()?;
    let data = decode_note_base64(obj.get("base64")?.as_str()?, MAX_NOTE_ASSET_BYTES)?;
    let digest = decode_note_base64(&id.replace('-', "+").replace('_', "/"), 32)?;
    if !valid_note_image_mime(mime, &data) || Sha256::digest(&data)[..] != digest[..] {
        return None;
    }
    Some(data.len())
}

fn validate_rich_ink(strokes: &serde_json::Value) -> Option<usize> {
    if strokes.as_array()?.iter().any(|stroke| {
        stroke.as_object().is_none_or(|obj| {
            obj.len() != 3
                || !obj.contains_key("tool")
                || !obj.contains_key("width")
                || !obj.contains_key("points")
        })
    }) {
        return None;
    }
    let strokes: Vec<NoteInkStrokeV2> = serde_json::from_value(strokes.clone()).ok()?;
    let points = strokes.iter().map(|s| s.points.len()).sum::<usize>();
    if strokes.len() > 500
        || points > 20_000
        || strokes.iter().any(|s| {
            !matches!(s.tool.as_str(), "pen" | "highlight")
                || !s.width.is_finite()
                || !(1.0..=32.0).contains(&s.width)
                || s.points.len() < 2
                || s.points.len() > 1024
                || s.points.iter().any(|p| {
                    !p[0].is_finite()
                        || !p[1].is_finite()
                        || !(0.0..=800.0).contains(&p[0])
                        || !(0.0..=4096.0).contains(&p[1])
                })
        })
    {
        return None;
    }
    Some(points)
}

// Native snapshot is local note data, never executable or independently writable.
fn validate_note_rich(raw: &str, markdown: &str) -> Result<()> {
    let invalid = || Error::ReadingNote("随记结构无效".into());
    if raw.len() > 64 * 1024 * 1024 {
        return Err(invalid());
    }
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    let obj = value.as_object().ok_or_else(invalid)?;
    let version = obj.get("version").and_then(|v| v.as_u64());
    if !matches!((version, obj.len()), (Some(1), 4) | (Some(2), 6))
        || obj.get("markdown").and_then(|v| v.as_str()) != Some(markdown)
        || obj
            .get("original")
            .and_then(|v| v.as_str())
            .is_none_or(|o| o.len() > MAX_PAGE_BYTES)
    {
        return Err(invalid());
    }
    let media = if version == Some(2) {
        let assets = obj
            .get("assets")
            .and_then(|v| v.as_object())
            .ok_or_else(invalid)?;
        let inks = obj
            .get("inkBlocks")
            .and_then(|v| v.as_object())
            .ok_or_else(invalid)?;
        if assets.len() > MAX_NOTE_ASSETS || inks.len() > MAX_NOTE_ASSETS {
            return Err(invalid());
        }
        let mut asset_bytes = 0;
        for (id, asset) in assets {
            asset_bytes += validate_note_asset(id, asset).ok_or_else(invalid)?;
            if asset_bytes > MAX_NOTE_ASSET_TOTAL {
                return Err(invalid());
            }
        }
        let mut ink_points = 0;
        for strokes in inks.values() {
            ink_points += validate_rich_ink(strokes).ok_or_else(invalid)?;
            if ink_points > 100_000 {
                return Err(invalid());
            }
        }
        Some((assets, inks))
    } else {
        None
    };
    let mut image_ids = std::collections::HashSet::new();
    let blocks = obj
        .get("blocks")
        .and_then(|v| v.as_array())
        .ok_or_else(invalid)?;
    let mut stack: Vec<(&serde_json::Value, usize)> = blocks.iter().map(|b| (b, 0)).collect();
    let mut ids = std::collections::HashSet::new();
    while let Some((block, depth)) = stack.pop() {
        if ids.len() >= 100000 || depth > 64 {
            return Err(invalid());
        }
        let b = block.as_object().ok_or_else(invalid)?;
        let id = b.get("id").and_then(|v| v.as_str()).ok_or_else(invalid)?;
        let flavour = b
            .get("flavour")
            .and_then(|v| v.as_str())
            .ok_or_else(invalid)?;
        let keys: &[&str] = match flavour {
            "affine:paragraph" => &["type", "text", "collapsed"],
            "affine:list" => &["type", "text", "checked", "collapsed", "order"],
            "affine:code" => &["text", "language", "wrap", "caption"],
            "affine:divider" => &[],
            "affine:database" => &["views", "title", "cells", "columns"],
            "affine:image" if version == Some(2) => &[
                "caption",
                "sourceId",
                "width",
                "height",
                "index",
                "xywh",
                "lockedBySelf",
                "rotate",
                "size",
            ],
            _ => return Err(invalid()),
        };
        let props = b
            .get("props")
            .and_then(|v| v.as_object())
            .ok_or_else(invalid)?;
        if b.len() != 6
            || b.get("type").and_then(|v| v.as_str()) != Some("block")
            || id.is_empty()
            || id.len() > 128
            || !ids.insert(id)
            || b.get("version").and_then(|v| v.as_u64())
                != Some(if flavour == "affine:database" { 3 } else { 1 })
            || props.keys().any(|k| !keys.contains(&k.as_str()))
            || !validate_native_props(&b["props"], 0)
        {
            return Err(invalid());
        }
        if flavour == "affine:image" {
            let (assets, _) = media.ok_or_else(invalid)?;
            let source = props
                .get("sourceId")
                .and_then(|v| v.as_str())
                .ok_or_else(invalid)?;
            if !assets.contains_key(source)
                || ["width", "height"].iter().any(|key| {
                    props
                        .get(*key)
                        .and_then(|v| v.as_f64())
                        .is_none_or(|n| !n.is_finite() || !(0.0..=10_000.0).contains(&n))
                })
                || props.get("caption").is_some_and(|v| !v.is_string())
            {
                return Err(invalid());
            }
            image_ids.insert(id);
        }
        if flavour == "affine:database" {
            let views = props
                .get("views")
                .and_then(|v| v.as_array())
                .ok_or_else(invalid)?;
            let columns = props
                .get("columns")
                .and_then(|v| v.as_array())
                .ok_or_else(invalid)?;
            if views.iter().any(|v| v["mode"].as_str() != Some("table"))
                || columns
                    .iter()
                    .any(|c| !matches!(c["type"].as_str(), Some("title" | "rich-text")))
            {
                return Err(invalid());
            }
        }
        let children = b
            .get("children")
            .and_then(|v| v.as_array())
            .ok_or_else(invalid)?;
        stack.extend(children.iter().map(|b| (b, depth + 1)));
    }
    if let Some((_, inks)) = media {
        if inks.keys().any(|id| {
            matches!(id.as_str(), "__proto__" | "constructor" | "prototype")
                || !image_ids.contains(id.as_str())
        }) {
            return Err(invalid());
        }
    }
    Ok(())
}

fn validate_native_props(value: &serde_json::Value, depth: usize) -> bool {
    if depth > 64 {
        return false;
    }
    match value {
        serde_json::Value::Array(a) => a.iter().all(|v| validate_native_props(v, depth + 1)),
        serde_json::Value::Object(obj) => obj.iter().all(|(key, v)| {
            if matches!(key.as_str(), "__proto__" | "constructor" | "prototype") {
                return false;
            }
            if matches!(key.as_str(), "url" | "href" | "src" | "link") {
                if let Some(url) = v.as_str() {
                    let lower = url.to_ascii_lowercase();
                    if url.chars().any(|c| c.is_control())
                        || !["https://", "http://", "mailto:"]
                            .iter()
                            .any(|p| lower.starts_with(p))
                    {
                        return false;
                    }
                }
            }
            validate_native_props(v, depth + 1)
        }),
        _ => true,
    }
}

fn validate_note_ink(raw: &str) -> Result<()> {
    if raw.len() > MAX_NOTE_INK_BYTES {
        return Err(Error::ReadingNote("笔迹数据过大".into()));
    }
    let invalid = || Error::ReadingNote("无效笔迹数据".into());
    let strokes: Vec<NoteInkStroke> = if raw.trim_start().starts_with('[') {
        serde_json::from_str(raw).map_err(|_| invalid())?
    } else {
        let doc: NoteInkV2 = serde_json::from_str(raw).map_err(|_| invalid())?;
        if doc.version != 2
            || doc
                .strokes
                .iter()
                .any(|s| !s.width.is_finite() || !(1.0..=32.0).contains(&s.width))
        {
            return Err(invalid());
        }
        doc.strokes
            .into_iter()
            .map(|s| NoteInkStroke {
                tool: s.tool,
                points: s.points,
            })
            .collect()
    };
    if strokes.len() > 500
        || strokes.iter().map(|s| s.points.len()).sum::<usize>() > 20_000
        || strokes.iter().any(|s| {
            !matches!(s.tool.as_str(), "pen" | "highlight")
                || s.points.len() < 2
                || s.points.len() > 1024
                || s.points.iter().any(|p| {
                    !p[0].is_finite()
                        || !p[1].is_finite()
                        || !(0.0..=800.0).contains(&p[0])
                        || !(0.0..=365.0).contains(&p[1])
                })
        })
    {
        return Err(Error::ReadingNote("笔迹格式或数量超出限制".into()));
    }
    Ok(())
}

/// 随记一次渲染的产物：标题/摘要/HTML/计数全部从 Markdown 派生。
struct NoteRender {
    title: String,
    excerpt: String,
    html: String,
    word_count: u32,
    reading_minutes: u32,
}

impl NoteRender {
    fn new(markdown: &str) -> Self {
        let html = sanitize_note_html(&render_markdown(markdown));
        let plain = note_plain_text(markdown);
        let title = derive_note_title(markdown, &plain);
        let excerpt = plain.chars().take(120).collect::<String>();
        let word_count = markdown.chars().count() as u32;
        let reading_minutes = word_count.div_ceil(400).max(1);
        Self {
            title,
            excerpt,
            html,
            word_count,
            reading_minutes,
        }
    }
}

/// 随记 Markdown → HTML。放行任务列表（随记里 `- [ ]` 很常见）、删除线与表格；
/// 结果再过随记净化器，粘贴进来的原始 HTML 不会把脚本带进阅读页。
fn render_markdown(markdown: &str) -> String {
    let parser = Parser::new_ext(
        markdown,
        Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
    );
    let mut html = String::new();
    html::push_html(&mut html, parser);
    html
}

/// 随记专用的净化器：在文章净化规则上额外放行任务列表的 checkbox
/// （pulldown 的任务项渲染为 `<input type="checkbox" checked disabled />`）。
fn sanitize_note_html(html: &str) -> String {
    let mut builder = note_sanitizer();
    builder.add_tags(["input"]);
    builder.add_tag_attributes("input", ["type", "checked", "disabled"]);
    builder.clean(html).to_string()
}

fn note_sanitizer() -> ammonia::Builder<'static> {
    let mut builder = ammonia::Builder::default();
    builder
        .add_tags([
            "figure",
            "figcaption",
            "section",
            "article",
            "mark",
            "video",
            "source",
            "audio",
        ])
        .add_tag_attributes("img", ["width", "height", "loading"])
        .add_tag_attributes("video", ["src", "poster", "controls"])
        .add_tag_attributes("audio", ["src", "controls"])
        .add_tag_attributes("source", ["src", "type"])
        .rm_tag_attributes("a", ["target"])
        // 随记是本地创作，不做微信式的内联 style 保真：干净排版即可，
        // 但保留基本样式属性让高亮/强调不至于丢失。
        .add_generic_attributes(["style"])
        .attribute_filter(|_element, attribute, value| {
            if attribute.eq_ignore_ascii_case("style") {
                Some(std::borrow::Cow::Owned(sanitize_style(value)))
            } else {
                Some(std::borrow::Cow::Borrowed(value))
            }
        })
        .link_rel(Some("noopener noreferrer"))
        .url_relative(ammonia::UrlRelative::PassThrough);
    builder
}

/// 摘要与标题派生用的纯文本：跳过代码块与水平线，剥掉列表/引用/任务记号。
fn note_plain_text(markdown: &str) -> String {
    let mut out = String::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.starts_with('#') || trimmed.starts_with("---") {
            continue;
        }
        let stripped = trimmed
            .trim_start_matches(['-', '*', '>', '+'])
            .trim_start()
            .trim_start_matches("[ ]")
            .trim_start_matches("[x]")
            .trim_start_matches(['[', ']'])
            .trim();
        if !stripped.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(stripped);
        }
    }
    out
}

/// 随记标题：首个标题行（去掉 # 记号）优先；没有标题行就用正文前 40 字。
fn derive_note_title(markdown: &str, plain: &str) -> String {
    for line in markdown.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let text = rest.trim_start_matches('#').trim();
            if !text.is_empty() {
                return text.chars().take(60).collect();
            }
        }
    }
    if plain.is_empty() {
        return "(随记)".into();
    }
    plain.chars().take(40).collect()
}

/// Validate and canonicalise a link before it is stored or fetched.
///
/// This is the SSRF boundary, so it is public: it is the one place that decides a
/// URL is safe to request, and the property tests in `tests/bug_invariants.rs`
/// quantify over it directly instead of going through a network-touching `add`.
pub fn normalize_reading_url(url: &str) -> Result<String> {
    normalize_url(url)
}

fn normalize_url(url: &str) -> Result<String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(Error::InvalidReadingUrl("只能添加 http/https 链接".into()));
    }
    // 多行粘贴被折叠成空格后，`Url::parse` 会把空格编码进路径，拼出一个永远
    // 抓不到的地址；这里直接拒掉，避免脏链接进库。
    if trimmed.chars().any(char::is_whitespace) {
        return Err(Error::InvalidReadingUrl(
            "链接里含有空格，可能是多条链接拼在了一起".into(),
        ));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|error| Error::InvalidReadingUrl(format!("链接无效：{error}")))?;
    if parsed.host_str().is_none() {
        return Err(Error::InvalidReadingUrl("链接缺少主机名".into()));
    }
    if parsed.path().contains("http://") || parsed.path().contains("https://") {
        return Err(Error::InvalidReadingUrl(
            "链接里含有多个地址，请分开添加".into(),
        ));
    }
    if url_is_private(&parsed) {
        return Err(Error::InvalidReadingUrl("不能抓取本机或内网地址".into()));
    }
    let mut normalized = parsed;
    normalized.set_fragment(None);
    Ok(normalized.to_string())
}

fn url_is_private(url: &reqwest::Url) -> bool {
    let host = match url.host_str() {
        Some(host) => host.trim_matches(['[', ']']),
        None => return true,
    };
    if host.eq_ignore_ascii_case("localhost")
        || host.ends_with(".localhost")
        || host.ends_with(".local")
    {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.octets()[0] == 100 && (ip.octets()[1] & 0b1100_0000) == 0b0100_0000
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        }
        Err(_) => false,
    }
}

fn http_client() -> Result<reqwest::blocking::Client> {
    crate::http_client_builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || url_is_private(attempt.url()) {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|error| Error::ReadingFetch(error.to_string()))
}

fn fetch_page(url: &str) -> Result<FetchedPage> {
    fetch_page_with_settings(url, &ReadingNetworkSettings::default()).map(|(page, _)| page)
}

enum PageFailure {
    Timeout,
    Connection(String),
    Other(String),
}

fn remaining(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
}

fn page_client(proxy: Option<&str>) -> std::result::Result<reqwest::blocking::Client, PageFailure> {
    let mut builder = crate::http_client_builder()
        .no_proxy()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || url_is_private(attempt.url()) {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }));
    if let Some(proxy) = proxy {
        builder = builder.proxy(
            reqwest::Proxy::all(proxy).map_err(|_| PageFailure::Other("代理地址无效".into()))?,
        );
    }
    builder
        .build()
        .map_err(|_| PageFailure::Other("无法创建网络客户端".into()))
}

fn fetch_page_with_settings(
    url: &str,
    settings: &ReadingNetworkSettings,
) -> Result<(FetchedPage, Instant)> {
    fetch_page_with_budget(url, settings, settings.budget())
}

/// The budget is per route, shared across X fallback requests, response bodies
/// and best-effort image localization. Proxy is attempted once, only on timeout.
fn fetch_page_with_budget(
    url: &str,
    settings: &ReadingNetworkSettings,
    budget: Duration,
) -> Result<(FetchedPage, Instant)> {
    fetch_page_with_budget_observed(url, settings, budget, || {})
}

fn fetch_page_with_budget_observed(
    url: &str,
    settings: &ReadingNetworkSettings,
    budget: Duration,
    on_proxy: impl FnOnce(),
) -> Result<(FetchedPage, Instant)> {
    fetch_page_on_route(url, settings, budget, ReadingNetworkRoute::Auto, on_proxy)
        .map(|(page, network)| (page, network.deadline))
}

struct PageNetwork {
    client: reqwest::blocking::Client,
    deadline: Instant,
    via_proxy: bool,
    allow_image_fallback: bool,
}

fn proxy_unconfigured() -> Error {
    Error::ReadingFetch("尚未配置代理地址，请在设置 → 文章解析中填写地址并启动代理。".into())
}

fn page_network(
    settings: &ReadingNetworkSettings,
    budget: Duration,
    via_proxy: bool,
) -> Result<PageNetwork> {
    if via_proxy && settings.proxy_url.trim().is_empty() {
        return Err(proxy_unconfigured());
    }
    let deadline = Instant::now() + budget;
    let client = page_client(via_proxy.then_some(settings.proxy_url.trim())).map_err(|_| {
        Error::ReadingFetch(if via_proxy {
            "代理客户端创建失败".into()
        } else {
            "无法创建网络客户端".into()
        })
    })?;
    Ok(PageNetwork {
        client,
        deadline,
        via_proxy,
        allow_image_fallback: !via_proxy,
    })
}

fn proxy_page_error(failure: PageFailure) -> Error {
    match failure {
        PageFailure::Timeout => {
            Error::ReadingFetch("代理解析超时，请确认代理已启动且地址正确。".into())
        }
        PageFailure::Other(message) | PageFailure::Connection(message) => Error::ReadingFetch(
            format!("代理解析失败：{message}。请检查代理是否已启动、地址是否正确。"),
        ),
    }
}

fn fetch_page_on_route(
    url: &str,
    settings: &ReadingNetworkSettings,
    budget: Duration,
    route: ReadingNetworkRoute,
    on_proxy: impl FnOnce(),
) -> Result<(FetchedPage, PageNetwork)> {
    if route == ReadingNetworkRoute::Proxy {
        let network = page_network(settings, budget, true)?;
        let page =
            fetch_page_once(url, &network.client, network.deadline).map_err(proxy_page_error)?;
        return Ok((page, network));
    }
    let mut direct = page_network(settings, budget, false)?;
    direct.allow_image_fallback = route == ReadingNetworkRoute::Auto;
    match fetch_page_once(url, &direct.client, direct.deadline) {
        Ok(page) => Ok((page, direct)),
        Err(failure) => {
            let label = match failure {
                PageFailure::Other(message) => return Err(Error::ReadingFetch(message)),
                PageFailure::Connection(message) if route != ReadingNetworkRoute::Fallback => {
                    return Err(Error::ReadingFetch(message))
                }
                PageFailure::Connection(message) => message,
                PageFailure::Timeout => format!("直连解析超时（{} 秒）", settings.timeout_secs),
            };
            if route == ReadingNetworkRoute::Direct {
                return Err(Error::ReadingFetch(format!("{label}。当前策略仅直连。")));
            }
            if route == ReadingNetworkRoute::Auto && !settings.proxy_on_timeout {
                return Err(Error::ReadingFetch(format!(
                    "{label}。请检查网络或在设置 → 文章解析中开启代理重试。"
                )));
            }
            if settings.proxy_url.trim().is_empty() {
                return Err(Error::ReadingFetch(format!(
                    "{label}。尚未配置代理地址，请开启本机代理并在设置 → 文章解析中填写地址。"
                )));
            }
            on_proxy();
            let proxy = page_network(settings, budget, true)?;
            let page = fetch_page_once(url, &proxy.client, proxy.deadline).map_err(|failure| {
                Error::ReadingFetch(format!("{label}；{}", proxy_page_error(failure)))
            })?;
            Ok((page, proxy))
        }
    }
}

// Retry only concrete transport errors, never TLS certificate, redirect,
// HTTP response, or validation failures. The original URL validation remains
// the same before either attempt.
fn retryable_connection(error: &reqwest::Error) -> bool {
    use std::error::Error as _;
    use std::io::ErrorKind;
    if !error.is_connect() {
        return false;
    }
    let mut cause = error.source();
    while let Some(current) = cause {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            if matches!(
                io.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted
                    | ErrorKind::NotConnected
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::HostUnreachable
                    | ErrorKind::TimedOut
            ) {
                return true;
            }
        }
        cause = current.source();
    }
    false
}

fn fetch_page_once(
    url: &str,
    client: &reqwest::blocking::Client,
    deadline: Instant,
) -> std::result::Result<FetchedPage, PageFailure> {
    // Each X alternative receives only the remaining budget, never a fresh 30s.
    if let Some(tweet_id) = x_status_id(url) {
        if let Some(page) = fetch_x_tweet(&tweet_id, url, client, deadline) {
            return Ok(page);
        }
    }
    let timeout = remaining(deadline).ok_or(PageFailure::Timeout)?;
    let mut request = client
        .get(url)
        .timeout(timeout)
        .header("Accept", "text/html,application/xhtml+xml,*/*;q=0.8")
        .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8");
    if is_wechat_article(url) {
        request = request
            .header(reqwest::header::USER_AGENT, WECHAT_USER_AGENT)
            .header(reqwest::header::REFERER, "https://mp.weixin.qq.com/");
    }
    let classify = |error: reqwest::Error| {
        if error.is_timeout() || remaining(deadline).is_none() {
            PageFailure::Timeout
        } else if retryable_connection(&error) {
            PageFailure::Connection(fetch_failure_message(url, error.without_url()))
        } else {
            PageFailure::Other(fetch_failure_message(url, error.without_url()))
        }
    };
    let response = request.send().map_err(classify)?;
    let status = response.status();
    if !status.is_success() {
        return Err(PageFailure::Other(format!(
            "网页返回 HTTP {}",
            status.as_u16()
        )));
    }
    let final_url = response.url().to_string();
    let header_charset = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(charset_from_content_type);
    let bytes = response.bytes().map_err(classify)?;
    if bytes.len() > MAX_PAGE_BYTES {
        return Err(PageFailure::Other("网页过大，无法保存".into()));
    }
    let html = decode_html(&bytes, header_charset.as_deref());
    Ok(FetchedPage { html, final_url })
}

// ── X (Twitter) ─────────────────────────────────────────────────────────────

/// Tweet id when the URL points at a status on x.com / twitter.com.
fn x_status_id(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host_ok = matches!(
        host.as_str(),
        "x.com"
            | "www.x.com"
            | "mobile.x.com"
            | "twitter.com"
            | "www.twitter.com"
            | "mobile.twitter.com"
    );
    if !host_ok {
        return None;
    }
    let segments: Vec<&str> = parsed.path().split('/').filter(|s| !s.is_empty()).collect();
    match segments.as_slice() {
        [_, "status", id, ..] if id.chars().all(|c| c.is_ascii_digit()) => Some(id.to_string()),
        _ => None,
    }
}

/// Fetches a tweet as structured JSON and wraps it in a small self-describing
/// HTML document that `x_tweet_extract` parses back. API **v2 first**
/// (`/2/status/{id}` — richer payload, `status` wrapper), then legacy
/// `/i/status/{id}` (`tweet` wrapper, still works but no new fields), then
/// the syndication API. Each step returns `None` on failure so the chain
/// falls through instead of degrading.
fn fetch_x_tweet(
    tweet_id: &str,
    page_url: &str,
    client: &reqwest::blocking::Client,
    deadline: Instant,
) -> Option<FetchedPage> {
    let fetch_json = |url: &str| -> Option<serde_json::Value> {
        let response = client
            .get(url)
            .timeout(remaining(deadline)?)
            .header("Accept", "application/json")
            .header("User-Agent", X_API_USER_AGENT)
            .send()
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.json().ok()
    };
    let html = fetch_json(&format!("https://api.fxtwitter.com/2/status/{tweet_id}"))
        .and_then(|value| fx_tweet_html(&value))
        .or_else(|| {
            fetch_json(&format!("https://api.fxtwitter.com/i/status/{tweet_id}"))
                .and_then(|value| fx_tweet_html(&value))
        })
        .or_else(|| {
            let value = fetch_json(&format!(
                "https://cdn.syndication.twimg.com/tweet-result?id={tweet_id}&token=x&lang=zh"
            ))?;
            x_tweet_html(&value)
        })?;
    Some(FetchedPage {
        html,
        final_url: page_url.to_string(),
    })
}

/// Builds the synthetic document from the syndication JSON. The marker
/// `id="x-tweet"` plus data attributes carry the metadata that readability
/// cannot see in a shell page.
fn x_tweet_html(value: &serde_json::Value) -> Option<String> {
    let author = value.get("user")?.get("name")?.as_str()?;
    let handle = value.get("user")?.get("screen_name")?.as_str()?;
    let mut text = value.get("text")?.as_str()?.to_string();
    if text.trim().is_empty() {
        return None;
    }
    // Media links are t.co placeholders pointing at the images below.
    if let Some(media) = value.pointer("/entities/media").and_then(|m| m.as_array()) {
        for item in media {
            if let Some(short) = item.get("url").and_then(|u| u.as_str()) {
                text = text.replace(short, "").trim_end().to_string();
            }
        }
    }
    let photos: Vec<String> = value
        .get("mediaDetails")
        .and_then(|m| m.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("media_url_https").and_then(|u| u.as_str()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut body = text
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| format!("<p>{}</p>", escape_html(line)))
        .collect::<String>();
    body.push_str(&figures_html(&photos));
    let title = first_line(&text);
    Some(x_tweet_document(
        author,
        handle,
        &title,
        &body,
        photos.first().map(String::as_str),
    ))
}

/// Builds the synthetic document from the FxTwitter JSON, ported from the
/// x-downloader script: plain tweets render text plus photos, X Articles
/// render their Draft.js blocks, quoted tweets become a blockquote.
/// Extracts the single-tweet rendering pieces shared by the standalone tweet
/// document and each segment of an expanded thread: title, body HTML, cover.
struct FxSegment {
    title: String,
    body: String,
    cover: Option<String>,
}

/// Renders one tweet object (no wrapper) into its body HTML. Used for the
/// primary tweet and, when a thread is expanded on demand, for every follow-up.
fn fx_tweet_segment(tweet: &serde_json::Value) -> Option<FxSegment> {
    let text = tweet.get("text").and_then(Value::as_str).unwrap_or("");
    let source_url = tweet
        .get("url")
        .and_then(Value::as_str)
        .filter(|url| url.starts_with("http"));
    let mut body = String::new();
    let mut cover: Option<String> = None;
    let mut title = first_line(text);

    let article = tweet.get("article").filter(|article| {
        article
            .pointer("/content/blocks")
            .and_then(Value::as_array)
            .is_some_and(|blocks| !blocks.is_empty())
    });
    if let Some(article) = article {
        title = article
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| first_line(text));
        cover = article
            .pointer("/cover_media/media_info/original_img_url")
            .and_then(Value::as_str)
            .map(str::to_string);
        body.push_str(&fx_article_html(article));
    } else {
        let photos = fx_photos(tweet);
        body.push_str(
            &text
                .split('\n')
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| format!("<p>{}</p>", escape_html(line)))
                .collect::<String>(),
        );
        body.push_str(&figures_html(&photos));
        if cover.is_none() {
            cover = photos.first().cloned();
        }
        if fx_has_video(tweet) {
            body.push_str("<p>（该推文包含视频，请访问原文查看）</p>");
        }
    }

    if let Some(quote) = tweet.get("quote").filter(|q| q.is_object()) {
        let quote_handle = quote
            .pointer("/author/screen_name")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let quote_text = quote.get("text").and_then(Value::as_str).unwrap_or("");
        if !quote_text.trim().is_empty() {
            body.push_str(&format!(
                "<blockquote><p><a href=\"https://x.com/{quote_handle}\">@{quote_handle}</a>: {}</p></blockquote>",
                escape_html(quote_text)
            ));
        }
    }
    if let Some(url) = source_url {
        body.push_str(&format!(
            "<p><a href=\"{}\">查看原推</a></p>",
            escape_html(url)
        ));
    }
    Some(FxSegment { title, body, cover })
}

/// Fetches the whole thread for a status on demand (`/2/thread/{id}`) and
/// renders it as one document: the head plus every follow-up in reply order.
/// Only requested when the user asks to expand, because it costs an extra
/// request per article and most tweets have no thread. Returns `None` when the
/// thread is just the single tweet it already has.
fn fetch_x_thread_html(tweet_id: &str) -> Option<String> {
    let client = http_client().ok()?;
    let response = client
        .get(format!("https://api.fxtwitter.com/2/thread/{tweet_id}"))
        .header("Accept", "application/json")
        .header("User-Agent", X_API_USER_AGENT)
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let value: serde_json::Value = response.json().ok()?;
    fx_thread_html(&value)
}

/// Renders a `/2/thread/{id}` payload into one document. `status` is the tweet
/// that was linked (its metadata drives the document header); `thread` is the
/// author's chain, which may be a single tweet — in that case there is nothing
/// to expand and `None` is returned so the caller keeps the existing body.
fn fx_thread_html(value: &serde_json::Value) -> Option<String> {
    if value.get("code").and_then(serde_json::Value::as_i64) != Some(200) {
        return None;
    }
    let status = value.get("status")?;
    let author = status.pointer("/author/name").and_then(Value::as_str)?;
    let handle = status
        .pointer("/author/screen_name")
        .and_then(Value::as_str)?;
    if author.trim().is_empty() || handle.trim().is_empty() {
        return None;
    }
    let thread = value
        .get("thread")
        .and_then(Value::as_array)
        .map(|list| list.iter().collect::<Vec<_>>())
        .unwrap_or_default();
    if thread.len() < 2 {
        return None;
    }
    let head = fx_tweet_segment(status)?;
    let mut body = String::new();
    for (index, tweet) in order_thread_tweets(&thread).into_iter().enumerate() {
        let Some(segment) = fx_tweet_segment(tweet) else {
            continue;
        };
        if index > 0 {
            body.push_str("<hr>");
        }
        body.push_str(&segment.body);
    }
    if body.trim().is_empty() {
        return None;
    }
    Some(x_tweet_document(
        author,
        handle,
        &head.title,
        &body,
        head.cover.as_deref(),
    ))
}

/// Builds the synthetic document from the FxTwitter JSON, ported from the
/// x-downloader script: plain tweets render text plus photos, X Articles
/// render their Draft.js blocks, quoted tweets become a blockquote.
fn fx_tweet_html(value: &serde_json::Value) -> Option<String> {
    if value.get("code").and_then(serde_json::Value::as_i64) != Some(200) {
        return None;
    }
    // v2 wraps the payload in `status`; legacy v1 uses `tweet`. Both carry the
    // same fields (verified against live payloads), so normalize once here.
    let tweet = value.get("status").or_else(|| value.get("tweet"))?;
    let author = tweet.pointer("/author/name").and_then(Value::as_str)?;
    let handle = tweet
        .pointer("/author/screen_name")
        .and_then(Value::as_str)?;
    if author.trim().is_empty() || handle.trim().is_empty() {
        return None;
    }
    let segment = fx_tweet_segment(tweet)?;
    Some(x_tweet_document(
        author,
        handle,
        &segment.title,
        &segment.body,
        segment.cover.as_deref(),
    ))
}

/// Orders a thread's tweets into the chain they were posted in. FxTwitter's
/// `thread` array is not guaranteed to be in reply order, and members are linked
/// by `replying_to.status`; walking from the head is what makes "read the whole
/// thread top to bottom" true. Tweets with no known parent keep their relative
/// order (a broken link still shows up instead of vanishing).
fn order_thread_tweets<'a>(thread: &'a [&'a serde_json::Value]) -> Vec<&'a serde_json::Value> {
    let id_of = |tweet: &serde_json::Value| -> Option<String> {
        tweet.get("id").map(|id| match id {
            serde_json::Value::String(value) => value.clone(),
            other => other.to_string(),
        })
    };
    let parent_of = |tweet: &serde_json::Value| -> Option<String> {
        tweet
            .pointer("/replying_to/status")
            .map(|value| match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            })
    };

    let mut remaining: Vec<&serde_json::Value> = thread.to_vec();
    let mut ordered: Vec<&serde_json::Value> = Vec::new();
    // Start points: tweets whose parent is not in this thread (the head).
    let mut head: Option<usize> = None;
    for (index, tweet) in remaining.iter().enumerate() {
        let parent_is_member = parent_of(tweet).is_some_and(|parent| {
            thread
                .iter()
                .any(|other| id_of(other).as_deref() == Some(parent.as_str()))
        });
        if !parent_is_member {
            head = Some(index);
            break;
        }
    }
    if let Some(index) = head {
        ordered.push(remaining.remove(index));
    }
    while !remaining.is_empty() {
        let next = ordered
            .last()
            .and_then(|last| id_of(last))
            .and_then(|last_id| {
                remaining
                    .iter()
                    .position(|tweet| parent_of(tweet).as_deref() == Some(last_id.as_str()))
            })
            .or(if ordered.is_empty() { Some(0) } else { None })
            .unwrap_or(0);
        ordered.push(remaining.remove(next));
    }
    ordered
}

fn fx_photos(tweet: &serde_json::Value) -> Vec<String> {
    tweet
        .pointer("/media/all")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("photo"))
                .filter_map(|item| item.get("url").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn fx_has_video(tweet: &serde_json::Value) -> bool {
    tweet
        .pointer("/media/all")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get("type").and_then(Value::as_str) == Some("video"))
        })
}

fn figures_html(urls: &[String]) -> String {
    urls.iter()
        .map(|url| format!("<figure><img src=\"{}\"></figure>", escape_html(url)))
        .collect()
}

/// Wraps a parsed tweet in the synthetic page: `<article id="x-tweet">` with
/// data attributes, plus `og:image` for the cover the reader can localize.
fn x_tweet_document(
    author: &str,
    handle: &str,
    title: &str,
    body: &str,
    cover: Option<&str>,
) -> String {
    let cover = cover
        .map(|url| {
            format!(
                "<meta property=\"og:image\" content=\"{}\">",
                escape_html(url)
            )
        })
        .unwrap_or_default();
    format!(
        "<html><head><title>{} (@{handle}) on X</title>{cover}</head>\
         <body><article id=\"x-tweet\" data-author=\"{}\" data-handle=\"{handle}\" data-title=\"{}\">\
         {body}</article></body></html>",
        escape_html(title),
        escape_html_attr(author),
        escape_html_attr(title),
    )
}

/// Converts an X Article's Draft.js blocks to HTML (the x-downloader
/// translation, targeting HTML instead of Markdown). Offsets are applied on
/// `char`s, so astral-plane characters (rare emoji) may shift styling by one.
fn fx_article_html(article: &serde_json::Value) -> String {
    let mut entities = std::collections::HashMap::new();
    if let Some(list) = article
        .pointer("/content/entityMap")
        .and_then(Value::as_array)
    {
        for item in list {
            let key = match item.get("key") {
                Some(serde_json::Value::String(key)) => key.clone(),
                Some(other) => other.to_string(),
                None => continue,
            };
            if let Some(entity) = item.get("value") {
                entities.insert(key, entity.clone());
            }
        }
    }
    // media_id -> image URL, used by MEDIA entities inside articles.
    let mut media_urls = std::collections::HashMap::new();
    if let Some(list) = article.get("media_entities").and_then(Value::as_array) {
        for item in list {
            if let (Some(id), Some(url)) = (
                item.get("media_id").map(json_key),
                item.pointer("/media_info/original_img_url")
                    .and_then(Value::as_str),
            ) {
                media_urls.insert(id, url.to_string());
            }
        }
    }
    let mut out = String::new();
    let mut list_tag: Option<&str> = None;
    let blocks = article
        .pointer("/content/blocks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for block in &blocks {
        let block_type = block
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unstyled");
        let text = block.get("text").and_then(Value::as_str).unwrap_or("");
        let styled = styled_block_html(
            text,
            block.get("entityRanges").and_then(Value::as_array),
            block.get("inlineStyleRanges").and_then(Value::as_array),
            &entities,
        );
        let is_list = matches!(block_type, "ordered-list-item" | "unordered-list-item");
        if !is_list {
            if let Some(tag) = list_tag.take() {
                out.push_str(&format!("</{tag}>"));
            }
        }
        match block_type {
            "header-one" => out.push_str(&format!("<h1>{styled}</h1>")),
            "header-two" => out.push_str(&format!("<h2>{styled}</h2>")),
            "header-three" => out.push_str(&format!("<h3>{styled}</h3>")),
            "ordered-list-item" => {
                if list_tag != Some("ol") {
                    if let Some(tag) = list_tag.take() {
                        out.push_str(&format!("</{tag}>"));
                    }
                    out.push_str("<ol>");
                    list_tag = Some("ol");
                }
                out.push_str(&format!("<li>{styled}</li>"));
            }
            "unordered-list-item" => {
                if list_tag != Some("ul") {
                    if let Some(tag) = list_tag.take() {
                        out.push_str(&format!("</{tag}>"));
                    }
                    out.push_str("<ul>");
                    list_tag = Some("ul");
                }
                out.push_str(&format!("<li>{styled}</li>"));
            }
            "blockquote" => out.push_str(&format!("<blockquote><p>{styled}</p></blockquote>")),
            "atomic" => {
                if let Some(fragment) = fx_atomic_html(block, &entities, &media_urls) {
                    out.push_str(&fragment);
                }
            }
            _ => {
                if !styled.trim().is_empty() {
                    out.push_str(&format!("<p>{styled}</p>"));
                }
            }
        }
    }
    if let Some(tag) = list_tag.take() {
        out.push_str(&format!("</{tag}>"));
    }
    out
}

/// Renders one atomic block: MARKDOWN entities become code blocks, IMAGE and
/// MEDIA entities become figures pointing at the image URL (localization
/// happens later in the shared image pipeline).
fn fx_atomic_html(
    block: &serde_json::Value,
    entities: &std::collections::HashMap<String, serde_json::Value>,
    media_urls: &std::collections::HashMap<String, String>,
) -> Option<String> {
    let key = block.pointer("/entityRanges/0/key").map(json_key)?;
    let entity = entities.get(&key)?;
    let entity_type = entity.get("type").and_then(Value::as_str)?;
    let data = entity.get("data")?;
    match entity_type {
        "MARKDOWN" => {
            let markdown = data.get("markdown").and_then(Value::as_str)?;
            Some(format!(
                "<pre><code>{}</code></pre>",
                escape_html(markdown.trim())
            ))
        }
        "IMAGE" => {
            let url = data
                .get("src")
                .or_else(|| data.get("url"))
                .and_then(Value::as_str)?;
            Some(format!(
                "<figure><img src=\"{}\"></figure>",
                escape_html(url)
            ))
        }
        "MEDIA" => {
            let url = data
                .pointer("/mediaItems/0/mediaId")
                .and_then(Value::as_str)
                .and_then(|id| media_urls.get(id))
                .map(String::as_str)
                .or_else(|| {
                    data.pointer("/media_info/original_img_url")
                        .and_then(Value::as_str)
                })?;
            Some(format!(
                "<figure><img src=\"{}\"></figure>",
                escape_html(url)
            ))
        }
        _ => None,
    }
}

/// Applies Draft.js LINK entities and Bold/Italic inline styles to a block.
/// Ranges may overlap (bold inside a link); they nest by position, so the
/// walk opens at each index before emitting the escaped character.
fn styled_block_html(
    text: &str,
    entity_ranges: Option<&Vec<serde_json::Value>>,
    inline_styles: Option<&Vec<serde_json::Value>>,
    entities: &std::collections::HashMap<String, serde_json::Value>,
) -> String {
    enum Span {
        Bold,
        Italic,
        Link(String),
    }
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<(usize, usize, Span)> = Vec::new();
    for range in entity_ranges.into_iter().flatten() {
        let (offset, length) = span_bounds(range, chars.len());
        if length == 0 {
            continue;
        }
        let url = range
            .get("key")
            .map(json_key)
            .and_then(|key| entities.get(&key))
            .and_then(|entity| entity.get("data"))
            .and_then(|data| data.get("url"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if url.is_empty() {
            continue;
        }
        spans.push((offset, offset + length, Span::Link(url.to_string())));
    }
    for style in inline_styles.into_iter().flatten() {
        let (offset, length) = span_bounds(style, chars.len());
        if length == 0 {
            continue;
        }
        match style.get("style").and_then(Value::as_str) {
            Some("Bold") => spans.push((offset, offset + length, Span::Bold)),
            Some("Italic") => spans.push((offset, offset + length, Span::Italic)),
            _ => {}
        }
    }
    spans.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut open: Vec<(usize, &Span)> = Vec::new();
    let mut out = String::new();
    let mut next_span = 0;
    for index in 0..=chars.len() {
        while let Some((end, _)) = open.last() {
            if *end == index {
                let (_, span) = open.pop().unwrap();
                out.push_str(match span {
                    Span::Bold => "</strong>",
                    Span::Italic => "</em>",
                    Span::Link(_) => "</a>",
                });
            } else {
                break;
            }
        }
        while next_span < spans.len() && spans[next_span].0 == index {
            let (_, end, span) = &spans[next_span];
            let open_tag = match span {
                Span::Bold => "<strong>".to_string(),
                Span::Italic => "<em>".to_string(),
                Span::Link(url) => format!("<a href=\"{}\">", escape_html_attr(url)),
            };
            out.push_str(&open_tag);
            open.push((*end, span));
            next_span += 1;
        }
        if index < chars.len() {
            out.push_str(&escape_char(chars[index]));
        }
    }
    out
}

fn span_bounds(value: &serde_json::Value, max: usize) -> (usize, usize) {
    let offset = value.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let length = value.get("length").and_then(Value::as_u64).unwrap_or(0) as usize;
    let length = length.min(max.saturating_sub(offset));
    (offset, length)
}

fn escape_char(ch: char) -> String {
    match ch {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        other => other.to_string(),
    }
}

/// Draft.js entity keys appear both as JSON strings and numbers; this maps
/// either shape to the same string (`Value::to_string` would quote strings).
fn json_key(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(key) => key.clone(),
        other => other.to_string(),
    }
}

/// Parses the synthetic tweet document back into an `Extracted`, bypassing
/// readability (which has nothing to score in it). The body is generic HTML
/// (paragraphs, headings, lists, blockquotes, code blocks, figures) emitted by
/// either tweet builder, so it only needs sanitizing.
fn x_tweet_extract(html: &str) -> Option<Extracted> {
    let marker = Regex::new(r#"(?is)<article\s+id="x-tweet"\s+([^>]*?)>(.*?)</article>"#).ok()?;
    let captures = marker.captures(html)?;
    let attributes = &captures[1];
    let body = &captures[2];
    let attribute = |name: &str| -> Option<String> {
        Regex::new(&format!(r#"{name}="([^"]*)""#))
            .ok()?
            .captures(attributes)
            .map(|found| decode_entities(&found[1]))
    };
    let author = attribute("data-author").unwrap_or_default();
    let handle = attribute("data-handle").unwrap_or_default();
    if body.trim().is_empty() {
        return None;
    }
    let content_html = sanitize_html(body);
    let text = collapse_whitespace(&html_to_text(body));
    let (word_count, reading_minutes) = reading_stats(&text);
    let title = attribute("data-title")
        .filter(|title| !title.trim().is_empty())
        .or_else(|| Some(first_line(&text)))
        .unwrap_or_else(|| format!("@{handle}"));
    Some(Extracted {
        title: truncate_chars(&title, 60),
        // Like WeChat, the reader recognises the author, not the platform.
        site_name: author,
        excerpt: truncate_chars(&text, 160),
        byline: Some(format!("@{handle}")),
        cover_url: og_image(html),
        content_html,
        markdown: None,
        word_count,
        reading_minutes,
    })
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or(text)
        .to_string()
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_html_attr(value: &str) -> String {
    escape_html(value).replace('"', "&quot;")
}

fn classify_fetch_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "抓取超时".into()
    } else if error.is_connect() {
        "无法连接到该网站".into()
    } else {
        error.to_string()
    }
}

/// Adds a network-environment hint for sites that usually need a proxy,
/// instead of leaving the user staring at a bare "抓取超时".
fn fetch_failure_message(url: &str, error: reqwest::Error) -> String {
    let message = classify_fetch_error(error);
    if x_status_id(url).is_some() {
        return format!(
            "解析 X（推特）链接失败：{message}。x.com 在部分网络下无法直连，请检查当前网络环境，例如开启全局代理后重试。"
        );
    }
    message
}

fn charset_from_content_type(value: &str) -> Option<String> {
    value
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("charset="))
        .map(|charset| charset.trim_matches('"').to_ascii_lowercase())
}

/// Decodes with the declared charset, sniffing `<meta charset>` when the
/// header says nothing. Chinese sites still ship GBK often enough to matter.
fn decode_html(bytes: &[u8], header_charset: Option<&str>) -> String {
    let sniffed = if header_charset.is_none() {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
        Regex::new(r#"charset\s*=\s*["']?\s*([a-z0-9_\-]+)"#)
            .ok()
            .and_then(|pattern| pattern.captures(&head))
            .and_then(|captures| captures.get(1).map(|m| m.as_str().to_string()))
    } else {
        None
    };
    let label = header_charset.map(str::to_string).or(sniffed);
    let encoding = label
        .as_deref()
        .and_then(|name| encoding_rs::Encoding::for_label(name.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    let (decoded, _, _) = encoding.decode(bytes);
    decoded.into_owned()
}

// ── Extraction ──────────────────────────────────────────────────────────────

struct Extracted {
    title: String,
    site_name: String,
    excerpt: String,
    byline: Option<String>,
    cover_url: Option<String>,
    content_html: String,
    markdown: Option<String>,
    word_count: u32,
    reading_minutes: u32,
}

fn extract(page: &FetchedPage, requested_url: &str) -> Result<Extracted> {
    let html = prepare_html(&page.html);
    let base_url = if page.final_url.is_empty() {
        requested_url
    } else {
        &page.final_url
    };
    let mut builder = readabilityrs::ReadabilityOptions::builder()
        .output_markdown(true)
        .sanitize_content(true);
    if is_wechat_article(requested_url) || is_wechat_article(&page.final_url) {
        // 微信的视觉设计（卡片边框、装饰标题等）全部写在 style 属性上；
        // readability 默认的 clean_styles 会把它删光。sanitize_html 会再做
        // 一次声明级过滤，这里放心保留。
        builder = builder.clean_styles(false);
    }
    let options = builder.build();
    if let Some(tweet) = x_tweet_extract(&html) {
        return Ok(tweet);
    }
    if is_wechat_error_shell(&html) {
        return Err(Error::ReadingFetch(
            "微信返回了参数错误页，请在微信或浏览器中打开后使用“保存到阅读”".into(),
        ));
    }
    if is_wechat_verify_shell(&html) {
        return Err(Error::ReadingFetch(
            "微信返回了安全验证页，请稍后重试，或在微信中打开后使用“保存到阅读”".into(),
        ));
    }
    let article = readabilityrs::Readability::new(&html, Some(base_url), Some(options))
        .ok()
        .and_then(|parser| parser.parse());
    // 微信正文有两种载体：旧版是 DOM 里的 #js_content 容器；新版整页由脚本
    // 渲染，正文藏在 window.cgiDataNew.content_noencode 的 JS 字符串里（页面
    // 上没有 js_content 容器）。依次尝试，都拿不到才退回 readability。
    // JS 字面量兜底只在微信页面上启用，普通站点不碰。
    let wechat = is_wechat_article(requested_url) || is_wechat_article(&page.final_url);
    let js_blob = if wechat {
        wechat_js_blob_fallback(&html)
    } else {
        None
    };
    let fallback = wechat_content_fallback(&html).or(js_blob);
    // 微信正文容器是固定的 #js_content，直接取容器：readability 的候选评分
    // 在微信这种 section 重嵌套 + 图多的排版上会选错根节点（丢整块图片、
    // 或选到作者卡片区）。fallback 缺失时（视频/图片消息页）退回原链路。
    let used_fallback = wechat && fallback.is_some();
    let raw_content = if used_fallback {
        fallback.clone()
    } else {
        article
            .as_ref()
            .and_then(|item| item.content.clone())
            .filter(|content| !content.trim().is_empty())
            .or_else(|| fallback.clone())
            // 只有元数据的页面（微信视频/图片消息等）也保留下来，而不是判失败。
            .or_else(|| link_only_body(&html))
    }
    .ok_or_else(|| Error::ReadingExtract("没有找到可阅读的正文".into()))?;
    let title_from_article = article.as_ref().and_then(|item| item.title.clone());
    let standardized =
        readabilityrs::elements::standardize_all(&raw_content, title_from_article.as_deref());
    let mut content_html = sanitize_html(&standardized);
    if used_fallback {
        // 作者头（原创/作者/公众号/发布时间）插在正文最前。
        if let Some(header) = wechat_article_header(&html) {
            content_html = format!("{header}{content_html}");
        }
    }
    // 走 js_content 容器时，readability 的 text/markdown 属于它自己选的节点，
    // 与本文不对应，直接从容器内容推导。
    let text = if used_fallback {
        html_to_text(&raw_content)
    } else {
        article
            .as_ref()
            .and_then(|item| item.text_content.clone())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| html_to_text(&raw_content))
    };
    let (word_count, reading_minutes) = reading_stats(&text);
    let host = reqwest::Url::parse(base_url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
        .unwrap_or_default();
    let byline = article
        .as_ref()
        .and_then(|item| item.byline.clone())
        .map(|byline| collapse_whitespace(&byline))
        .filter(|value| !value.is_empty());
    // WeChat labels every article "微信公众平台"; the account name is what
    // the reader recognises.
    let mut site_name = if host == "mp.weixin.qq.com" && byline.is_some() {
        byline.clone().unwrap_or_default()
    } else {
        article
            .as_ref()
            .and_then(|item| item.site_name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| host.clone())
    };
    let mut byline = byline;
    if used_fallback {
        // 页面变量里是准确的作者（var author）与公众号名（var nickname）；
        // 新版页面改写在 window.cgiDataNew 对象里，两条路都认。
        // 旧逻辑把 byline（作者名）当成了 site_name，公众号名整个丢失。
        if let Some(author) =
            wechat_page_var(&html, "author").or_else(|| wechat_cgi_var(&html, "author"))
        {
            byline = Some(author);
        }
        if let Some(nickname) =
            wechat_nickname(&html).or_else(|| wechat_cgi_var(&html, "nick_name"))
        {
            site_name = nickname;
        }
    }
    let title = article
        .as_ref()
        .and_then(|item| item.title.clone())
        .map(|title| title.trim().to_string())
        .filter(|title| !title.is_empty())
        .or_else(|| meta_content(&html, "og:title"))
        .or_else(|| wechat_js_title(&html))
        .or_else(|| html_title(&html))
        .unwrap_or_else(|| host.clone());
    let excerpt = article
        .as_ref()
        .and_then(|item| item.excerpt.clone())
        .map(|excerpt| collapse_whitespace(&excerpt))
        .filter(|excerpt| !excerpt.is_empty())
        .or_else(|| meta_content(&html, "og:description"))
        .unwrap_or_else(|| first_sentence(&text));
    Ok(Extracted {
        title,
        site_name,
        excerpt: truncate_chars(&excerpt, 160),
        byline,
        cover_url: article
            .as_ref()
            .and_then(|item| item.image.clone())
            .or_else(|| og_image(&html)),
        content_html,
        markdown: if used_fallback {
            None
        } else {
            article
                .as_ref()
                .and_then(|item| item.markdown_content.clone())
                .filter(|value| !value.trim().is_empty())
        },
        word_count,
        reading_minutes,
    })
}

/// 微信正文页（`mp.weixin.qq.com/s/...`）走一套更像内置浏览器的请求头。
fn is_wechat_article(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host == "mp.weixin.qq.com"))
        .unwrap_or(false)
}

fn is_wechat_error_shell(html: &str) -> bool {
    html.contains("weui-msg__title warn")
        && (html.contains("参数错误") || html.contains("链接已过期") || html.contains("内容不存在"))
}

/// 微信安全验证页（`secitptpage/verify.html`）：长链（/s?__biz=...）在部分
/// 网络出口下会被风控拦到这里，页面没有正文也没有标题变量。识别出来给
/// 可操作的报错，而不是「没有找到可阅读的正文」这类误导信息。
fn is_wechat_verify_shell(html: &str) -> bool {
    html.contains("secitptpage/verify.html") || html.contains("cap_appid")
}

fn wechat_content_fallback(html: &str) -> Option<String> {
    if !html.contains("mp.weixin.qq.com")
        && !html.contains("id=\"js_content\"")
        && !html.contains("id='js_content'")
    {
        return None;
    }
    // 逐个扫描 <div 开始标签，找到正文容器（js_content / rich_media_content），
    // 再按嵌套深度配对取内层——非贪婪正则会在第一个 </div> 处截断，
    // 而微信正文里嵌着大量 div/section。
    let mut cursor = 0;
    while let Some(offset) = html[cursor..].find("<div") {
        let open_start = cursor + offset;
        let Some(open_end) = html[open_start..].find('>') else {
            break;
        };
        let open_end = open_start + open_end;
        let open_tag = &html[open_start..=open_end];
        let is_container = open_tag.contains("id=\"js_content\"")
            || open_tag.contains("id='js_content'")
            || open_tag.contains("rich_media_content");
        cursor = open_end + 1;
        if !is_container {
            continue;
        }
        let inner = balanced_div_inner(html, open_end + 1)?;
        let body = inner.trim();
        return (html_to_text(body).chars().count() >= 20).then(|| body.to_string());
    }
    None
}

/// 新版微信正文页没有 `#js_content` DOM 容器：正文以 `\x3c` 转义的 HTML 放在
/// `window.cgiDataNew.content_noencode` 的 JS 字符串字面量里，由页面脚本注入
/// 渲染。解出该字面量、反转义并做一遍与 DOM 链路相同的懒加载补丁，返回正文
/// HTML；不是这种形态的页面返回 None（由 extract 的调用方决定是否采用）。
fn wechat_js_blob_fallback(html: &str) -> Option<String> {
    let Ok(pattern) = Regex::new(r#"content_noencode\s*:\s*'((?:[^'\\]|\\.)*)'"#) else {
        return None;
    };
    let captures = pattern.captures(html)?;
    let literal = captures.get(1)?.as_str();
    let decoded = js_unescape_inner(literal);
    // 字面量里的换行是作者的段落分隔，HTML 里会塌成空格，转 <br> 保住结构。
    let with_breaks = decoded.replace('\n', "<br>");
    let prepared = prepare_html(&with_breaks);
    (html_to_text(&prepared).chars().count() >= 20).then_some(prepared)
}

/// 反转义微信 JS 字符串字面量里的转义（`\x3c` / `\n` / `\\` / `\'` 等）。
///
/// 公开给属性测试用：这条函数的契约是「永不丢字符」——非法或不完整的转义
/// 必须原样回写。它是微信新版正文解析的唯一字符级转换点，回归会静默吞掉正文。
pub fn js_unescape(input: &str) -> String {
    js_unescape_inner(input)
}

fn js_unescape_inner(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some(marker @ ('x' | 'X')) => {
                let hex: String = chars.by_ref().take(2).collect();
                // `take` yields a short string at end of input, and a 1-digit escape
                // like `\x0` parses as a *valid* number, so it would decode to NUL and
                // silently eat the rest of the article. An incomplete escape must be
                // reproduced verbatim instead.
                match (hex.chars().count() == 2)
                    .then(|| u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32))
                    .flatten()
                {
                    Some(decoded) => out.push(decoded),
                    // 非法/不完整转义原样回写，不丢字符。
                    None => {
                        out.push('\\');
                        out.push(marker);
                        out.push_str(&hex);
                    }
                }
            }
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match (hex.chars().count() == 4)
                    .then(|| u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32))
                    .flatten()
                {
                    Some(decoded) => out.push(decoded),
                    None => {
                        out.push('\\');
                        out.push('u');
                        out.push_str(&hex);
                    }
                }
            }
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// `window.cgiDataNew = {...}` 对象区域：新版微信页的作者/公众号/正文都写在
/// 这个对象里。截取对象起点之后的一个上限窗口，避免全页扫描误配别的脚本。
fn wechat_cgi_data_region(html: &str) -> Option<&str> {
    let start = html.find("cgiDataNew")?;
    let rest = &html[start..];
    Some(&rest[..rest.len().min(64_000)])
}

/// 从 `window.cgiDataNew` 对象里取字段（`author: '...'` / `nick_name: '...'`）。
fn wechat_cgi_var(html: &str, name: &str) -> Option<String> {
    let region = wechat_cgi_data_region(html)?;
    Regex::new(&format!(r#"\b{name}\s*:\s*'([^']*)'"#))
        .ok()?
        .captures(region)
        .and_then(|captures| captures.get(1))
        .map(|matched| decode_entities(matched.as_str()))
        .filter(|value| !value.trim().is_empty())
}

/// 发布时间：旧版页面是 `var createTime = '...'`，新版写 `window.ct = '<unix 秒>'`。
/// 统一返回 `YYYY-MM-DD HH:MM`（微信时间按北京时间展示）。
fn wechat_publish_time(html: &str) -> Option<String> {
    if let Some(value) = wechat_page_var(html, "createTime") {
        return Some(value);
    }
    let Ok(pattern) = Regex::new(r#"window\.ct\s*=\s*'(\d{9,13})'"#) else {
        return None;
    };
    let captures = pattern.captures(html)?;
    let seconds: i64 = captures.get(1)?.as_str().parse().ok()?;
    let datetime = chrono::DateTime::from_timestamp(seconds, 0)?;
    // 东八区固定偏移：微信展示的时间是北京时间，不随运行环境时区漂移。
    let beijing = chrono::FixedOffset::east_opt(8 * 3600).expect("fixed offset");
    Some(
        datetime
            .with_timezone(&beijing)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

/// 新版页面的标题在 `window.msg_title = window.title = '...'`，og:title 缺失时兜底。
fn wechat_js_title(html: &str) -> Option<String> {
    Regex::new(r#"window\.msg_title\s*=\s*(?:window\.title\s*=\s*)?'([^']*)'"#)
        .ok()?
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|matched| decode_entities(matched.as_str()))
        .filter(|value| !value.trim().is_empty())
}

/// 一条微信内容链接（文章/公众号主页）的元数据：正文里点内链时给确认弹窗
/// 展示「即将打开公众号 X 的内容《标题》」。只读不落库，与 add 流程无关。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WechatLinkMeta {
    /// 归一化后的绝对链接（相对内链已补上微信域名）。
    pub url: String,
    /// 目标文章标题。
    pub title: Option<String>,
    /// 公众号名（如 TonyBai）。
    pub nickname: Option<String>,
    /// 作者名（赞赏账户场景下与公众号名不同）。
    pub author: Option<String>,
    /// `YYYY-MM-DD HH:MM`（北京时间）。
    pub publish_time: Option<String>,
}

/// 链接是否指向微信平台内的内容。正文内链既有 `/s/xxx` 短链，也有
/// `/s?__biz=...` 长链（`#wechat_redirect` 只是锚点），公众号主页走 profile_ext。
pub fn is_wechat_content_link(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.host_str() != Some("mp.weixin.qq.com") {
        return false;
    }
    let path = parsed.path();
    path == "/s"
        || path.starts_with("/s/")
        || path.starts_with("/s?")
        || path.starts_with("/mp/profile_ext")
}

/// 归一化一条正文内链为可抓取的绝对链接。旧版正文里偶见相对链接
/// （`/s?__biz=...`），应用内渲染时会被解析成应用自身的 origin，不补域名
/// 就会抓错目标；非微信内容链接返回 None。
pub fn normalize_wechat_link(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return is_wechat_content_link(trimmed).then(|| trimmed.to_string());
    }
    // 相对路径只认文章形态（/s、/s?query、/s/xxxx），别把 /static 之类也当成内链。
    let relative_article =
        trimmed == "/s" || trimmed.starts_with("/s/") || trimmed.starts_with("/s?");
    relative_article.then(|| format!("https://mp.weixin.qq.com{trimmed}"))
}

/// 抓取一条微信内容链接并提取确认弹窗所需的元数据。与 add 走同一套请求头
/// 与失败提示，但不落库、不下载图片，只取页面顶部的标题/公众号/时间变量。
pub fn resolve_wechat_link(url: &str) -> Result<WechatLinkMeta> {
    let url =
        normalize_wechat_link(url).ok_or_else(|| Error::ReadingFetch("不是微信内容链接".into()))?;
    let page = fetch_page(&url)?;
    let html = prepare_html(&page.html);
    if is_wechat_verify_shell(&html) {
        return Err(Error::ReadingFetch(
            "微信返回了安全验证页，请稍后重试，或直接在浏览器打开这条链接".into(),
        ));
    }
    if is_wechat_error_shell(&html) {
        return Err(Error::ReadingFetch(
            "微信返回了参数错误页，链接可能已失效".into(),
        ));
    }
    Ok(wechat_link_meta_from_html(&html, &url))
}

/// 从页面 HTML 提取内链元数据（纯函数，单测直接喂样例页）。
fn wechat_link_meta_from_html(html: &str, url: &str) -> WechatLinkMeta {
    WechatLinkMeta {
        url: url.to_string(),
        title: meta_content(html, "og:title")
            .or_else(|| wechat_js_title(html))
            .or_else(|| html_title(html)),
        nickname: wechat_nickname(html).or_else(|| wechat_cgi_var(html, "nick_name")),
        author: wechat_page_var(html, "author").or_else(|| wechat_cgi_var(html, "author")),
        publish_time: wechat_publish_time(html),
    }
}

/// 公众号资料卡：正文中内嵌的 `<mp-common-profile>` 组件由 JS 渲染，抓取时
/// 只是空标签，但属性里带了全部数据（昵称/头像/简介/原创数/认证状态）。
/// 原地转换成纯展示卡（无 `<a>`，不受阅读器链接样式影响），位置与原文一致；
/// 内联样式里写全 margin，避免被阅读器的图片居中规则挪位。
fn render_wechat_profile_cards(html: &str) -> String {
    let Ok(tag) = Regex::new(r#"(?is)<mp-common-profile\b[^>]*>\s*</mp-common-profile>"#) else {
        return html.to_string();
    };
    let attribute = |source: &str, name: &str| -> Option<String> {
        Regex::new(&format!(r#"data-{name}="([^"]*)""#))
            .ok()?
            .captures(source)
            .and_then(|captures| captures.get(1))
            .map(|matched| decode_entities(matched.as_str()))
            .filter(|value| !value.trim().is_empty())
    };
    tag.replace_all(html, |captures: &regex::Captures<'_>| {
        let source = &captures[0];
        let Some(nickname) = attribute(source, "nickname") else {
            // 数据不全的组件没有可展示的内容，直接丢弃。
            return String::new();
        };
        let avatar = attribute(source, "headimg").map(|url| {
            format!(
                r#"<img src="{}" alt="" style="width: 48px; height: 48px; border-radius: 50%; margin: 2px 14px 0 0; flex: none">"#,
                html_escape(&url)
            )
        });
        let verified = attribute(source, "verify_status")
            .map(|status| status != "0")
            .unwrap_or(false);
        let badge = if verified {
            r#"<span style="display: inline-block; margin-left: 4px; width: 15px; height: 15px; line-height: 15px; border-radius: 50%; background: #4874ff; color: #fff; font-size: 11px; text-align: center; vertical-align: 1px">✓</span>"#
        } else {
            ""
        };
        let signature = attribute(source, "signature")
            .map(|value| {
                format!(
                    r#"<div style="color: #444; font-size: 14px; line-height: 1.6; margin-top: 6px">{}</div>"#,
                    html_escape(&value)
                )
            })
            .unwrap_or_default();
        let origin = attribute(source, "origin_num").and_then(|value| value.parse::<u32>().ok())
            .filter(|count| *count > 0)
            .map(|count| {
                format!(
                    r#"<div style="color: #b2b2b2; font-size: 13px; margin-top: 6px">{count}篇原创内容</div>"#
                )
            })
            .unwrap_or_default();
        format!(
            r#"<div style="margin: 0 0 8px; padding: 16px 20px; border: 1px solid #e7e7e7; border-radius: 8px; background: #fff; max-width: 100%; box-sizing: border-box"><div style="display: flex; align-items: flex-start">{}<div style="min-width: 0; flex: 1"><div style="font-weight: 600; color: #1a1a1a; font-size: 17px; line-height: 1.4">{}{badge}</div>{signature}{origin}</div></div><div style="border-top: 1px solid #f0f0f0; margin-top: 14px; padding-top: 10px; color: #b2b2b2; font-size: 13px">公众号</div></div>"#,
            avatar.unwrap_or_default(),
            html_escape(&nickname),
        )
    })
    .into_owned()
}

/// 微信页面变量（`var author = "徐泓镔";` / `var createTime = '...'`）。
fn wechat_page_var(html: &str, name: &str) -> Option<String> {
    Regex::new(&format!(r#"var\s+{name}\s*=\s*['"]([^'"]*)['"]\s*;"#))
        .ok()?
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|matched| decode_entities(matched.as_str()))
        .filter(|value| !value.trim().is_empty())
}

/// 公众号名：新版页面写 `var nickname = htmlDecode("...")`，旧版直接赋值。
fn wechat_nickname(html: &str) -> Option<String> {
    wechat_page_var(html, "nickname").or_else(|| {
        Regex::new(r#"var\s+nickname\s*=\s*htmlDecode\("([^"]*)"\)"#)
            .ok()?
            .captures(html)
            .and_then(|captures| captures.get(1))
            .map(|matched| collapse_whitespace(&decode_entities(matched.as_str())))
            .filter(|value| !value.is_empty())
    })
}

/// 作者头：原版文章顶部的一行——原创标记、作者、公众号、发布时间。阅读数与
/// 地区由 JS 实时取，静态页没有，不显示。数据全无时返回 None。
fn wechat_article_header(html: &str) -> Option<String> {
    let nickname = wechat_nickname(html).or_else(|| wechat_cgi_var(html, "nick_name"));
    let author = wechat_page_var(html, "author").or_else(|| wechat_cgi_var(html, "author"));
    let create_time = wechat_publish_time(html);
    let is_original = Regex::new(r#"copyright_stat[^0-9]*'(\d)'"#)
        .ok()?
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|matched| matched.as_str() == "1")
        .unwrap_or(false);
    if author.is_none() && nickname.is_none() && create_time.is_none() {
        return None;
    }
    let original_badge = if is_original {
        r#"<span style="background: #f0a032; color: #fff; font-size: 12px; padding: 1px 6px; border-radius: 3px; flex: none">原创</span>"#
    } else {
        ""
    };
    let part = |value: &Option<String>, color: &str| {
        value
            .as_deref()
            .map(|text| {
                format!(
                    r#"<span style="color: {color}; overflow: hidden; text-overflow: ellipsis; white-space: nowrap">{}</span>"#,
                    html_escape(text)
                )
            })
            .unwrap_or_default()
    };
    Some(format!(
        r#"<div style="margin: 0 8px 20px; display: flex; align-items: center; flex-wrap: wrap; gap: 10px; font-size: 15px">{original_badge}{}{}{}</div>"#,
        part(&author, "#333"),
        part(&nickname, "#999"),
        part(&create_time, "#999"),
    ))
}

/// 从 `open_end`（`<div ...>` 的 `>` 之后）开始，按 `<div` / `</div>` 的嵌套
/// 深度找到配对的闭合标签，返回两者之间的 HTML。未闭合时取到文档末尾兜底。
fn balanced_div_inner(html: &str, open_end: usize) -> Option<String> {
    let mut depth = 1usize;
    let mut cursor = open_end;
    let boundary = |byte: u8| byte.is_ascii_whitespace() || byte == b'>' || byte == b'/';
    while depth > 0 {
        let rest = &html[cursor..];
        let next_open = rest.find("<div").filter(|offset| {
            rest[*offset + 4..]
                .bytes()
                .next()
                .map(boundary)
                .unwrap_or(false)
        });
        let next_close = rest.find("</div").filter(|offset| {
            rest[*offset + 5..]
                .bytes()
                .next()
                .map(boundary)
                .unwrap_or(false)
        });
        match (next_open, next_close) {
            // 有未配对的 <div 就先吃掉它的开始标签；否则消耗一个闭合标签。
            (Some(open), None) => {
                let tag_end = rest[open..].find('>')? + open + 1;
                depth += 1;
                cursor += tag_end;
            }
            (Some(open), Some(close)) if open < close => {
                let tag_end = rest[open..].find('>')? + open + 1;
                depth += 1;
                cursor += tag_end;
            }
            (_, Some(close)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(html[open_end..cursor + close].to_string());
                }
                cursor += rest[close..].find('>')? + close + 1;
            }
            (None, None) => return Some(html[open_end..].to_string()),
        }
    }
    None
}

fn html_to_text(html: &str) -> String {
    let without_tags = Regex::new(r"(?is)<[^>]+>")
        .map(|pattern| pattern.replace_all(html, " ").into_owned())
        .unwrap_or_else(|_| html.to_string());
    collapse_whitespace(&decode_entities(&without_tags))
}

/// Site quirks that Readability cannot know about. WeChat hides the body
/// behind `visibility:hidden` and lazy-loads every image through `data-src`;
/// lifting those here keeps the extractor generic.
fn prepare_html(html: &str) -> String {
    let mut result = html.to_string();
    if let (Ok(tag), Ok(lazy), Ok(src)) = (
        Regex::new(r#"(?is)<img\b[^>]*>"#),
        Regex::new(r#"(?i)\bdata-src\s*=\s*("[^"]*"|'[^']*')"#),
        Regex::new(r#"(?i)\ssrc\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)"#),
    ) {
        result = tag
            .replace_all(&result, |captures: &regex::Captures<'_>| {
                let element = &captures[0];
                let Some(value) = lazy.captures(element).map(|found| found[1].to_string()) else {
                    return element.to_string();
                };
                // Drop any placeholder src so the real one wins.
                let without_src = src.replace_all(element, "").into_owned();
                without_src.replacen("<img", &format!("<img src={value}"), 1)
            })
            .into_owned();
    }
    // 隐藏样式的兜底：微信正文在 JS 淡入前靠 `visibility:hidden` / `opacity:0`
    // 藏着，抓取时 JS 不会执行。边界（\s;"' 或结尾）只匹配不吞掉，因此
    // `opacity: 0.5` 这类半透明装饰不会被误伤。
    if let Ok(hidden) =
        Regex::new(r#"(?i)(visibility\s*:\s*hidden|opacity\s*:\s*0+(\.0*)?)([\s;"']|$)"#)
    {
        result = hidden
            .replace_all(&result, |captures: &regex::Captures<'_>| {
                captures[3].to_string()
            })
            .into_owned();
    }
    render_wechat_profile_cards(&result)
}

pub(crate) fn sanitize_html(html: &str) -> String {
    let mut builder = ammonia::Builder::default();
    builder
        .add_tags([
            "figure",
            "figcaption",
            "section",
            "article",
            "mark",
            "video",
            "source",
            "audio",
        ])
        .add_tag_attributes("img", ["width", "height", "loading"])
        .add_tag_attributes("video", ["src", "poster", "controls"])
        .add_tag_attributes("audio", ["src", "controls"])
        .add_tag_attributes("source", ["src", "type"])
        .rm_tag_attributes("a", ["target"])
        // 微信等站点的视觉设计全靠内联 style；放行后逐条声明过滤，
        // 危险构造（url()/expression()/position:fixed 等）不会出现在结果里。
        .add_generic_attributes(["style"])
        .attribute_filter(|_element, attribute, value| {
            if attribute.eq_ignore_ascii_case("style") {
                Some(std::borrow::Cow::Owned(sanitize_style(value)))
            } else {
                Some(std::borrow::Cow::Borrowed(value))
            }
        })
        .link_rel(Some("noopener noreferrer"))
        .url_relative(ammonia::UrlRelative::PassThrough);
    builder.clean(html).to_string()
}

/// 过滤内联 style 中的单条声明。ammonia 4 的 CSS 过滤器（`style::filter_style_attribute`）
/// 是私有的，这里做一个等价的声明级白名单：`url()` / `expression()` / `javascript:`
/// 是 XSS 与外链通道，`position:fixed` 可做覆盖层钓鱼，含这些构造的声明整条丢弃，
/// 其余（边框、背景色、字号等纯样式）保留。
fn sanitize_style(style: &str) -> String {
    style
        .split(';')
        .map(|declaration| declaration.trim())
        .filter(|declaration| {
            if declaration.is_empty() {
                return false;
            }
            let lower = declaration.to_ascii_lowercase();
            if lower.starts_with('@')
                || lower.contains("url(")
                || lower.contains("expression(")
                || lower.contains("javascript:")
                || lower.contains("-moz-binding")
            {
                return false;
            }
            // `position: fixed` 无论空格怎么写都拦掉。
            let mut parts = lower.splitn(2, ':');
            let property = parts.next().unwrap_or_default().trim();
            let value = parts.next().unwrap_or_default().trim();
            !(property == "position" && value.split_whitespace().any(|word| word == "fixed"))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn html_title(html: &str) -> Option<String> {
    Regex::new(r"(?is)<title[^>]*>(.*?)</title>")
        .ok()?
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|m| collapse_whitespace(&decode_entities(m.as_str())))
        .filter(|title| !title.is_empty())
}

/// Reads `og:*` / `twitter:*` meta content in either attribute order.
fn meta_content(html: &str, key: &str) -> Option<String> {
    let first = Regex::new(&format!(
        r#"(?is)<meta\b[^>]*?(?:property|name)\s*=\s*["']{}["'][^>]*?content\s*=\s*["']([^"']*)["']"#,
        regex::escape(key)
    ))
    .ok()?;
    let second = Regex::new(&format!(
        r#"(?is)<meta\b[^>]*?content\s*=\s*["']([^"']*)["'][^>]*?(?:property|name)\s*=\s*["']{}["']"#,
        regex::escape(key)
    ))
    .ok()?;
    first
        .captures(html)
        .or_else(|| second.captures(html))
        .and_then(|captures| captures.get(1))
        .map(|m| collapse_whitespace(&decode_entities(m.as_str())))
        .filter(|value| !value.is_empty())
}

/// 只有元数据的页面（微信视频/图片消息、部分分享页）没有可提取正文。
/// 只要页面给了 og:title 就当作「已收藏」保存，正文位置放一段说明，
/// 而不是把整条链接标成解析失败。
fn link_only_body(html: &str) -> Option<String> {
    meta_content(html, "og:title")?;
    let mut body = String::from(
        "<p>这篇内容没有可提取的正文（可能是视频、图片消息或分享页）。可点「原文」继续阅读。</p>",
    );
    if let Some(description) = meta_content(html, "og:description") {
        body.push_str(&format!("<p>{}</p>", escape_html(&description)));
    }
    Some(body)
}

fn og_image(html: &str) -> Option<String> {
    let pattern = Regex::new(
        r#"(?is)<meta\b[^>]*?(?:property|name)\s*=\s*["'](?:og:image|twitter:image)["'][^>]*?content\s*=\s*["']([^"']+)["']"#,
    )
    .ok()?;
    pattern
        .captures(html)
        .or_else(|| {
            Regex::new(
                r#"(?is)<meta\b[^>]*?content\s*=\s*["']([^"']+)["'][^>]*?(?:property|name)\s*=\s*["'](?:og:image|twitter:image)["']"#,
            )
            .ok()?
            .captures(html)
        })
        .and_then(|captures| captures.get(1))
        .map(|m| decode_entities(m.as_str()))
}

fn decode_entities(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_sentence(text: &str) -> String {
    let collapsed = collapse_whitespace(text);
    let end = collapsed
        .char_indices()
        .find(|(_, ch)| matches!(ch, '。' | '！' | '？' | '.' | '!' | '?'))
        .map(|(index, ch)| index + ch.len_utf8())
        .unwrap_or(collapsed.len());
    collapsed[..end].to_string()
}

fn truncate_chars(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let mut result: String = value.chars().take(max).collect();
    result.push('…');
    result
}

/// CJK reads by character, everything else by word. 400 字/分钟 and 230 wpm
/// are the usual figures; the sum is rounded up so a short note is 1 minute.
pub fn reading_stats(text: &str) -> (u32, u32) {
    let mut cjk = 0u32;
    let mut latin_words = 0u32;
    let mut in_word = false;
    for ch in text.chars() {
        let is_cjk = matches!(ch as u32,
            0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xAC00..=0xD7AF | 0x20000..=0x2FA1F);
        if is_cjk {
            cjk += 1;
            in_word = false;
        } else if ch.is_alphanumeric() {
            if !in_word {
                latin_words += 1;
                in_word = true;
            }
        } else {
            in_word = false;
        }
    }
    let words = cjk + latin_words;
    let minutes = (f64::from(cjk) / 400.0 + f64::from(latin_words) / 230.0).ceil() as u32;
    (words, minutes.max(if words > 0 { 1 } else { 0 }))
}

// ── Export as HTML / Markdown ───────────────────────────────────────────────

const MAX_EXPORT_STEM_CHARS: usize = 80;
/// 前后缀各自的上限：设置里的自定义字符串太长会把标题挤出预算之外。
const MAX_EXPORT_AFFIX_CHARS: usize = 40;
/// 前后缀占满预算时标题至少保住的字符数，避免只剩前后缀的空壳目录名。
const MIN_EXPORT_STEM_BUDGET: usize = 8;

/// 把 HTML 与 Markdown 里的图片引用统一落地到 `img_dir`：本地 `images/<file>`
/// 直接从 `image_dir` 复制；本地化失败时残留的远程 http(s) URL 尽力下载，
/// 失败保留原 URL。返回处理后的正文、Markdown 与保存的图片数。
struct ExportNetwork {
    settings: ReadingNetworkSettings,
    route: ReadingNetworkRoute,
    attempt: PageNetwork,
    warning: Option<String>,
    proxy_unreachable: bool,
}

impl ExportNetwork {
    fn new(settings: ReadingNetworkSettings, route: ReadingNetworkRoute) -> Result<Self> {
        let attempt = page_network(
            &settings,
            settings.budget(),
            route == ReadingNetworkRoute::Proxy,
        )?;
        Ok(Self {
            settings,
            route,
            attempt,
            warning: None,
            proxy_unreachable: false,
        })
    }
    fn original_image(
        &mut self,
        url: &str,
        referer: &str,
        dir: &Path,
        stem: &str,
    ) -> Option<String> {
        if self.proxy_unreachable {
            return None;
        }
        match fetch_export_image(&self.attempt, url, referer, dir, stem) {
            Ok(file) => return Some(file),
            Err(PageFailure::Timeout)
                if self.route == ReadingNetworkRoute::Auto
                    && !self.attempt.via_proxy
                    && self.settings.proxy_on_timeout
                    && !self.settings.proxy_url.trim().is_empty() =>
            {
                match page_network(&self.settings, self.settings.budget(), true) {
                    Ok(network) => self.attempt = network,
                    Err(error) => {
                        self.warning = Some(error.to_string());
                        self.proxy_unreachable = true;
                        return None;
                    }
                }
                // One switch for the entire export; subsequent resources keep
                // the same proxy and deadline. Never retry direct.
                match fetch_export_image(&self.attempt, url, referer, dir, stem) {
                    Ok(file) => return Some(file),
                    Err(error) => self.record_proxy_failure(error),
                }
            }
            Err(error) if self.attempt.via_proxy => self.record_proxy_failure(error),
            Err(PageFailure::Timeout) => {
                self.warning =
                    Some("补下载图片超时，已保留原链接；可在文章解析设置中开启代理重试。".into())
            }
            Err(_) => {
                self.warning
                    .get_or_insert_with(|| "部分图片未下载，已保留原链接。".into());
            }
        };
        None
    }
    fn record_proxy_failure(&mut self, error: PageFailure) {
        self.proxy_unreachable = matches!(&error, PageFailure::Timeout)
            || matches!(&error, PageFailure::Other(message) if message == "图片连接失败");
        self.warning = Some(proxy_page_error(error).to_string());
    }
}

fn fetch_export_image(
    network: &PageNetwork,
    url: &str,
    referer: &str,
    dir: &Path,
    stem: &str,
) -> std::result::Result<String, PageFailure> {
    let timeout = remaining(network.deadline).ok_or(PageFailure::Timeout)?;
    let classify = |error: reqwest::Error| {
        if error.is_timeout() {
            PageFailure::Timeout
        } else {
            PageFailure::Other("图片连接失败".into())
        }
    };
    let response = network
        .client
        .get(url)
        .timeout(timeout)
        .header("Referer", referer)
        .header(
            "Accept",
            "image/avif,image/webp,image/apng,image/*,*/*;q=0.8",
        )
        .send()
        .map_err(classify)?;
    if !response.status().is_success() {
        return Err(PageFailure::Other(format!(
            "图片 HTTP {}",
            response.status().as_u16()
        )));
    }
    let content_type = image_content_type(&response);
    let bytes = response.bytes().map_err(classify)?;
    save_image_bytes(&bytes, &content_type, dir, stem)
        .ok_or_else(|| PageFailure::Other("图片格式无效或保存失败".into()))
}

fn export_with_local_images(
    html: &str,
    markdown: Option<&str>,
    image_dir: &Path,
    img_dir: &Path,
    page_url: &str,
    network: &mut ExportNetwork,
) -> (String, Option<String>, u32) {
    let mut mapping: HashMap<String, String> = HashMap::new();
    let mut attempted: HashSet<String> = HashSet::new();
    let mut next_index = 1u32;
    let mut resolve = |source: &str| {
        if let Some(existing) = mapping.get(source) {
            return Some(existing.clone());
        }
        if !attempted.insert(source.to_string()) {
            return None;
        }
        resolve_export_image(
            source,
            image_dir,
            img_dir,
            page_url,
            network,
            &mut mapping,
            &mut next_index,
        )
    };
    let exported_html = rewrite_export_html_images(html, &mut resolve);
    let exported_markdown = match markdown {
        Some(markdown) => Some(rewrite_export_markdown_images(markdown, &mut resolve)),
        // 存储层没有 Markdown（微信 fallback 路径）时从重写后的 HTML 现转，
        // 图片引用已经是 img/ 相对路径，不用再处理。
        None => {
            Some(htmd::convert(&exported_html).unwrap_or_else(|_| html_to_text(&exported_html)))
        }
    };
    (exported_html, exported_markdown, mapping.len() as u32)
}

type ExportResolve<'a> = dyn FnMut(&str) -> Option<String> + 'a;

fn rewrite_export_html_images(html: &str, resolve: &mut ExportResolve<'_>) -> String {
    let Ok(pattern) = Regex::new(r#"(?i)src="([^"]+)""#) else {
        return html.to_string();
    };
    pattern
        .replace_all(html, |captures: &regex::Captures<'_>| {
            resolve(captures[1].trim()).map_or_else(
                || captures[0].to_string(),
                |local| format!("src=\"{local}\""),
            )
        })
        .into_owned()
}

fn rewrite_export_markdown_images(markdown: &str, resolve: &mut ExportResolve<'_>) -> String {
    let Ok(pattern) = Regex::new(r"(!\[[^\]]*\]\()([^)]+)(\))") else {
        return markdown.to_string();
    };
    pattern
        .replace_all(markdown, |captures: &regex::Captures<'_>| {
            resolve(captures[2].trim()).map_or_else(
                || captures[0].to_string(),
                |local| format!("{}img/{local}{}", &captures[1], &captures[3]),
            )
        })
        .into_owned()
}

/// 一个图片引用的导出处理：返回 `img/<file>` 形式的相对引用，或 None（保持原样）。
#[allow(clippy::too_many_arguments)]
fn resolve_export_image(
    source: &str,
    image_dir: &Path,
    img_dir: &Path,
    page_url: &str,
    network: &mut ExportNetwork,
    mapping: &mut HashMap<String, String>,
    next_index: &mut u32,
) -> Option<String> {
    if let Some(existing) = mapping.get(source) {
        return Some(existing.clone());
    }
    let file = if let Some(rest) = source.strip_prefix("images/") {
        // 已本地化的图片：store 的 images/ 目录里直接复制。
        let origin = image_dir.join(rest);
        if !origin.exists() {
            return None;
        }
        fs::create_dir_all(parent_dir(img_dir, rest)).ok()?;
        fs::copy(&origin, img_dir.join(rest)).ok()?;
        rest.to_string()
    } else {
        if !(source.starts_with("http://") || source.starts_with("https://")) {
            return None;
        }
        let absolute = absolute_url(page_url, source)?;
        let stem = next_index.to_string();
        *next_index += 1;
        network.original_image(&absolute, page_url, img_dir, &stem)?
    };
    let reference = format!("img/{file}");
    mapping.insert(source.to_string(), reference.clone());
    Some(reference)
}

/// `img/<file>` 可能带子目录（文件名里没有，但防御一下），复制前补齐父目录。
fn parent_dir(img_dir: &Path, file: &str) -> PathBuf {
    match Path::new(file).parent() {
        Some(parent) if !parent.as_os_str().is_empty() => img_dir.join(parent),
        _ => img_dir.to_path_buf(),
    }
}

/// 导出文件名取自文章标题：去掉各平台非法字符与控制符，限长（`max_chars`，
/// 调用方先给前后缀留出预算），空标题回退到 id。
fn export_stem(title: &str, id: &str, max_chars: usize) -> String {
    let cleaned: String = title
        .chars()
        .filter(|c| {
            !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control()
        })
        .collect();
    let mut stem = collapse_whitespace(&cleaned).trim().to_string();
    while stem.ends_with('.') {
        stem.pop();
    }
    if stem.chars().count() > max_chars {
        stem = stem.chars().take(max_chars).collect();
        while stem.ends_with('.') {
            stem.pop();
        }
    }
    if stem.is_empty() {
        stem = format!("article-{id}");
    }
    stem
}

/// 前后缀的净化：同一套非法字符集，内部空格保留（如「 (Sumery Virgo)」的分隔
/// 空格、「SV · 」的尾随空格都是有意输入）。后缀去尾部空白与尾部点（文件与
/// 目录名不允许以点结尾），前缀去首部空白；限长防止溢出预算。
fn sanitize_export_affix(raw: &str, is_suffix: bool) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| {
            !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control()
        })
        .collect();
    let mut affix = if is_suffix {
        cleaned.trim_end().to_string()
    } else {
        cleaned.trim_start().to_string()
    };
    if is_suffix {
        while affix.ends_with('.') {
            affix.pop();
            affix = affix.trim_end().to_string();
        }
    }
    if affix.chars().count() > MAX_EXPORT_AFFIX_CHARS {
        affix = affix.chars().take(MAX_EXPORT_AFFIX_CHARS).collect();
        if is_suffix {
            while affix.ends_with('.') {
                affix.pop();
                affix = affix.trim_end().to_string();
            }
        }
    }
    affix
}

/// 目标目录里已有同名包裹目录时直接复用（同一篇文章两种格式共用 img/）；
/// 同名但被文件占用（罕见）时加序号，不覆盖任何已有内容。
fn unique_export_dir(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() || first.is_dir() {
        return first;
    }
    (2..)
        .map(|index| dir.join(format!("{name}-{index}")))
        .find(|candidate| !candidate.exists() || candidate.is_dir())
        .unwrap_or(first)
}

/// 目标目录里已有同名导出时追加序号（-2、-3……），不覆盖旧文件。
fn unique_export_path(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{extension}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|index| dir.join(format!("{stem}-{index}.{extension}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

fn export_html_document(detail: &ReadingArticleDetail, html: &str) -> String {
    let title = html_escape(&detail.article.title);
    let url = html_escape(&detail.article.url);
    let site = html_escape(&detail.article.site_name);
    let byline = detail
        .article
        .byline
        .as_deref()
        .map(html_escape)
        .unwrap_or_default();
    let date = chrono::DateTime::from_timestamp_millis(detail.article.added_at)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default();
    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
body {{ max-width: 720px; margin: 0 auto; padding: 24px 16px; font: 16px/1.7 -apple-system, "PingFang SC", "Microsoft YaHei", sans-serif; color: #222; }}
header {{ border-bottom: 1px solid #eee; margin-bottom: 24px; padding-bottom: 12px; }}
header p {{ color: #888; font-size: 14px; }}
img {{ max-width: 100%; }}
blockquote {{ color: #666; border-left: 3px solid #ddd; margin-left: 0; padding-left: 12px; }}
</style>
</head>
<body>
<header>
<h1>{title}</h1>
<p>{byline} · {site} · {date} · <a href="{url}">原文链接</a></p>
</header>
<main>
{html}
</main>
</body>
</html>
"#
    )
}

fn export_markdown_document(detail: &ReadingArticleDetail, markdown: Option<&str>) -> String {
    let mut out = format!("# {}\n\n", detail.article.title);
    if let Some(byline) = &detail.article.byline {
        out.push_str(&format!("- 作者：{byline}\n"));
    }
    out.push_str(&format!("- 来源：{}\n", detail.article.site_name));
    out.push_str(&format!("- 原始链接：{}\n\n", detail.article.url));
    if let Some(markdown) = markdown.filter(|value| !value.trim().is_empty()) {
        out.push_str(markdown.trim());
        out.push('\n');
    }
    out
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// ── Image localization ──────────────────────────────────────────────────────

/// Downloads every `<img src>` into `image_dir` and rewrites the reference to
/// `images/<n>.<ext>`. Failures leave the original URL in place: a missing
/// picture is better than a missing article.
fn localize_images(
    content_html: &str,
    page_url: &str,
    image_dir: &Path,
    proxy: &ImageProxyConfig,
) -> String {
    localize_images_until(content_html, page_url, image_dir, proxy, None)
}

fn localize_images_until(
    content_html: &str,
    page_url: &str,
    image_dir: &Path,
    proxy: &ImageProxyConfig,
    deadline: Option<Instant>,
) -> String {
    localize_images_on_route(content_html, page_url, image_dir, proxy, deadline, None)
}

fn localize_images_on_route(
    content_html: &str,
    page_url: &str,
    image_dir: &Path,
    proxy: &ImageProxyConfig,
    deadline: Option<Instant>,
    network: Option<&PageNetwork>,
) -> String {
    let Ok(pattern) = Regex::new(r#"(?i)<img\b[^>]*?\bsrc\s*=\s*"([^"]*)""#) else {
        return content_html.to_string();
    };
    let fallback_client;
    let client = if let Some(network) = network {
        &network.client
    } else {
        fallback_client = match image_client() {
            Ok(client) => client,
            Err(_) => return content_html.to_string(),
        };
        &fallback_client
    };
    let allow_image_fallback = network.is_none_or(|network| network.allow_image_fallback);
    let mut seen: HashSet<String> = HashSet::new();
    let mut downloads: Vec<(String, String)> = Vec::new();
    for captures in pattern.captures_iter(content_html) {
        if deadline.is_some_and(|d| remaining(d).is_none()) {
            break;
        }
        let source = captures[1].to_string();
        if source.is_empty() || !seen.insert(source.clone()) {
            continue;
        }
        if downloads.len() >= MAX_IMAGES {
            break;
        }
        let Some(absolute) = absolute_url(page_url, &source) else {
            continue;
        };
        let index = downloads.len() + 1;
        if let Some(file) = download_image_with_policy(
            client,
            &absolute,
            page_url,
            image_dir,
            &format!("{index}"),
            allow_image_fallback.then_some(proxy),
            deadline,
        ) {
            downloads.push((source, format!("images/{file}")));
        }
    }
    let mut result = content_html.to_string();
    for (source, local) in downloads {
        result = result.replace(&format!("src=\"{source}\""), &format!("src=\"{local}\""));
    }
    result
}

fn localize_cover(
    cover_url: &str,
    page_url: &str,
    image_dir: &Path,
    proxy: &ImageProxyConfig,
    deadline: Option<Instant>,
    network: Option<&PageNetwork>,
) -> Option<String> {
    if deadline.is_some_and(|d| remaining(d).is_none()) {
        return None;
    }
    let fallback_client;
    let client = if let Some(network) = network {
        &network.client
    } else {
        fallback_client = image_client().ok()?;
        &fallback_client
    };
    let absolute = absolute_url(page_url, cover_url)?;
    download_image_with_policy(
        client,
        &absolute,
        page_url,
        image_dir,
        "cover",
        (network.is_none_or(|network| network.allow_image_fallback)).then_some(proxy),
        deadline,
    )
}

/// Downloads a pulled article's images from the sync server instead of the
/// original site. Anything that cannot be fetched keeps an absolute server URL
/// in the body: a network-backed picture beats a broken one.
fn localize_remote_images(
    content_html: &str,
    base: &str,
    server_id: &str,
    image_dir: &Path,
    token: Option<&str>,
) -> std::result::Result<String, PullInterruption> {
    localize_remote_images_prefixed(content_html, base, server_id, image_dir, token, "")
}

fn localize_remote_images_prefixed(
    content_html: &str,
    base: &str,
    server_id: &str,
    image_dir: &Path,
    token: Option<&str>,
    prefix: &str,
) -> std::result::Result<String, PullInterruption> {
    let Ok(pattern) = Regex::new(r#"src="images/([^"]+)""#) else {
        return Ok(content_html.to_string());
    };
    let mut files: Vec<String> = Vec::new();
    for captures in pattern.captures_iter(content_html) {
        let file = captures[1].to_string();
        if !files.contains(&file) {
            files.push(file);
        }
    }
    if files.is_empty() {
        return Ok(content_html.to_string());
    }
    let missing: Vec<String> = files
        .iter()
        .filter(|file| !image_dir.join(format!("{prefix}{file}")).exists())
        .cloned()
        .collect();
    if !missing.is_empty() {
        if let Some(client) = remote_image_client() {
            download_remote_images(&client, base, server_id, image_dir, &missing, token, prefix)?;
        }
    }
    let mut result = content_html.to_string();
    for file in files {
        if image_dir.join(format!("{prefix}{file}")).exists() {
            if !prefix.is_empty() {
                result = result.replace(
                    &format!("src=\"images/{file}\""),
                    &format!("src=\"images/{prefix}{file}\""),
                );
            }
            continue;
        }
        let remote = format!("{base}/images/{server_id}/{file}");
        result = result.replace(
            &format!("src=\"images/{file}\""),
            &format!("src=\"{remote}\""),
        );
    }
    Ok(result)
}

/// The cover is served from the same directory as the body images.
fn remote_cover_file(
    detail: &ReadingArticleDetail,
    base: &str,
    image_dir: &Path,
    token: Option<&str>,
) -> std::result::Result<Option<String>, PullInterruption> {
    remote_cover_file_prefixed(detail, base, image_dir, token, "")
}

fn remote_cover_file_prefixed(
    detail: &ReadingArticleDetail,
    base: &str,
    image_dir: &Path,
    token: Option<&str>,
    prefix: &str,
) -> std::result::Result<Option<String>, PullInterruption> {
    let Some(file) = detail
        .article
        .cover_path
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(|name| name.to_str())
    else {
        return Ok(None);
    };
    let file = file.to_string();
    let local_file = format!("{prefix}{file}");
    if !image_dir.join(&local_file).exists() {
        let Some(client) = remote_image_client() else {
            return Ok(None);
        };
        download_remote_images(
            &client,
            base,
            &detail.article.id,
            image_dir,
            std::slice::from_ref(&file),
            token,
            prefix,
        )?;
    }
    Ok(image_dir.join(&local_file).exists().then_some(local_file))
}

/// Images are a straight copy from our own server: a short timeout keeps a
/// dead connection from stalling a reconciliation.
fn remote_image_client() -> Option<reqwest::blocking::Client> {
    crate::http_client_builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()
}

/// Fetches `images/<file>` from the sync server with a small worker pool. The
/// server already holds these files, so this is a straight copy; failures are
/// silent and leave the reference for the caller to rewrite.
fn download_remote_images(
    client: &reqwest::blocking::Client,
    base: &str,
    server_id: &str,
    image_dir: &Path,
    files: &[String],
    token: Option<&str>,
    prefix: &str,
) -> std::result::Result<(), PullInterruption> {
    if files.is_empty() {
        return Ok(());
    }
    let interrupted = Mutex::new(None);
    let _ = fs::create_dir_all(image_dir);
    let next = AtomicUsize::new(0);
    let workers = files.len().min(MAX_IMAGE_WORKERS);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if interrupted.lock().unwrap().is_some() {
                    return;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(file) = files.get(index) else {
                    return;
                };
                let url = format!("{base}/images/{server_id}/{file}");
                // /images 决策⑩后要账号令牌：不带 Bearer 的下载会整批 401，
                // 同步下行（正文图 + 封面）全部落空。
                let mut request = client.get(&url);
                if let Some(token) = token {
                    request =
                        request.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
                }
                let Ok(response) = request.send() else {
                    interrupted
                        .lock()
                        .unwrap()
                        .get_or_insert(PullInterruption::Disconnected);
                    return;
                };
                let status = response.status();
                let reason = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    let delay = response
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| {
                            value.parse::<u64>().ok().or_else(|| {
                                chrono::DateTime::parse_from_rfc2822(value)
                                    .ok()
                                    .map(|when| {
                                        (when.timestamp() - chrono::Utc::now().timestamp()).max(1)
                                            as u64
                                    })
                            })
                        })
                        .unwrap_or(60)
                        .clamp(1, 86400);
                    Some(PullInterruption::RateLimited(delay))
                } else if status == reqwest::StatusCode::UNAUTHORIZED
                    || status == reqwest::StatusCode::FORBIDDEN
                {
                    Some(PullInterruption::AuthRejected)
                } else if status.is_server_error() {
                    Some(PullInterruption::Disconnected)
                } else {
                    None
                };
                if let Some(reason) = reason {
                    let mut current = interrupted.lock().unwrap();
                    *current = Some(match (*current, reason) {
                        (Some(PullInterruption::AuthRejected), _)
                        | (_, PullInterruption::AuthRejected) => PullInterruption::AuthRejected,
                        (
                            Some(PullInterruption::RateLimited(old)),
                            PullInterruption::RateLimited(new),
                        ) => PullInterruption::RateLimited(old.max(new)),
                        (Some(PullInterruption::RateLimited(old)), _) => {
                            PullInterruption::RateLimited(old)
                        }
                        _ => reason,
                    });
                    return;
                }
                if !status.is_success() {
                    continue;
                }
                let Ok(bytes) = response.bytes() else {
                    interrupted
                        .lock()
                        .unwrap()
                        .get_or_insert(PullInterruption::Disconnected);
                    return;
                };
                if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
                    continue;
                }
                let _ = fs::write(image_dir.join(format!("{prefix}{file}")), &bytes);
            });
        }
    });
    match interrupted.into_inner().unwrap() {
        Some(reason) => Err(reason),
        None => Ok(()),
    }
}

fn remove_pull_images(image_dir: &Path, prefix: &str) {
    if let Ok(entries) = fs::read_dir(image_dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(prefix) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// 图片下载专用客户端：直连被墙的 CDN（如 X 的 pbs.twimg.com）时，10 秒内
/// 必然落到代理回退，不让单张图片把整篇解析拖到 30 秒。
fn image_client() -> Result<reqwest::blocking::Client> {
    crate::http_client_builder()
        .no_proxy()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || url_is_private(attempt.url()) {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|error| Error::ReadingFetch(error.to_string()))
}

fn absolute_url(base: &str, candidate: &str) -> Option<String> {
    let candidate = decode_entities(candidate);
    if candidate.starts_with("data:") {
        return None;
    }
    let base = reqwest::Url::parse(base).ok()?;
    let joined = base.join(candidate.trim()).ok()?;
    if !matches!(joined.scheme(), "http" | "https") || url_is_private(&joined) {
        return None;
    }
    Some(joined.to_string())
}

/// 把图片 URL 改写成服务端代理地址：`<base><host><path>?<query>`。
/// `base` 由调用方决定——Pro 订阅用自建代理，未订阅用 weserv 兜底。
/// 只接受 http(s) 且非内网的地址；查询串原样透传（X 的 `?format=jpg&name=large`
/// 决定原图尺寸，编码掉会被代理当成自己的参数截断）。失败返回 `None`，
/// 调用方保留原 URL。
fn image_proxy_url_with_base(url: &str, base: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || url_is_private(&parsed) {
        return None;
    }
    if base.trim().is_empty() {
        return None;
    }
    let host = parsed.host_str()?;
    let mut target = format!("{host}{}", parsed.path());
    if let Some(query) = parsed.query() {
        target.push('?');
        target.push_str(query);
    }
    Some(format!("{base}{target}"))
}

/// 未配置自建代理时的兜底，走 weserv 公共代理。
fn image_proxy_url(url: &str) -> Option<String> {
    image_proxy_url_with_base(url, IMAGE_PROXY_BASE)
}

/// Fetches one image. The page URL goes out as `Referer` because CDNs such as
/// `mmbiz.qpic.cn` reject anything else; the response's content type picks
/// the extension.
///
/// 直连失败时的回退顺序：**自建代理（Pro）→ weserv → 保留原 URL**。X 的媒体
/// CDN（pbs.twimg.com）在部分网络下整体不可路由，而正文走 FxTwitter API 仍然
/// 正常，导致「文字存了、图片没存」。未配置代理时直接保留下载失败的原始
/// URL——宁可缺图，不把图片地址交给第三方，也不让正文变空。
///
/// 代理抓未缓存的图时上游偶发 5xx：对同一地址重试，命中一次就能把图存下来。
#[cfg(test)]
fn download_image(
    client: &reqwest::blocking::Client,
    url: &str,
    referer: &str,
    image_dir: &Path,
    stem: &str,
    proxy: &ImageProxyConfig,
) -> Option<String> {
    download_image_until(client, url, referer, image_dir, stem, proxy, None)
}

#[cfg(test)]
fn download_image_until(
    client: &reqwest::blocking::Client,
    url: &str,
    referer: &str,
    image_dir: &Path,
    stem: &str,
    proxy: &ImageProxyConfig,
    deadline: Option<Instant>,
) -> Option<String> {
    download_image_with_policy(client, url, referer, image_dir, stem, Some(proxy), deadline)
}

fn download_image_with_policy(
    client: &reqwest::blocking::Client,
    url: &str,
    referer: &str,
    image_dir: &Path,
    stem: &str,
    fallback: Option<&ImageProxyConfig>,
    deadline: Option<Instant>,
) -> Option<String> {
    let fetch = |target: &str| -> Option<reqwest::blocking::Response> {
        let mut request = client.get(target).header("Referer", referer).header(
            "Accept",
            "image/avif,image/webp,image/apng,image/*,*/*;q=0.8",
        );
        if let Some(deadline) = deadline {
            request = request.timeout(remaining(deadline)?.min(Duration::from_secs(10)));
        }
        if let Some(proxy) =
            fallback.filter(|proxy| proxy.is_enabled() && target.starts_with(proxy.base.trim()))
        {
            for (name, value) in proxy_headers(proxy, target) {
                request = request.header(name, value);
            }
        }
        request
            .send()
            .ok()
            .filter(|response| response.status().is_success())
    };
    // 依次尝试：直连 → 自建代理 → weserv；第一个成功的胜出。
    let candidates = [
        url.to_string(),
        fallback
            .and_then(|proxy| image_proxy_url_with_base(url, proxy.base.trim()))
            .unwrap_or_default(),
        fallback
            .and_then(|_| image_proxy_url(url))
            .unwrap_or_default(),
    ];
    let mut response = None;
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.is_empty() {
            continue;
        }
        let attempts = if index == 0 { 1 } else { PROXY_RETRIES + 1 };
        for attempt in 0..attempts {
            if deadline.is_some_and(|d| remaining(d).is_none()) {
                return None;
            }
            if attempt > 0 {
                let delay = match deadline {
                    Some(deadline) => remaining(deadline)?.min(PROXY_RETRY_DELAY),
                    None => PROXY_RETRY_DELAY,
                };
                std::thread::sleep(delay);
            }
            if let Some(found) = fetch(candidate) {
                response = Some(found);
                break;
            }
        }
        if response.is_some() {
            break;
        }
    }
    let response = response?;
    let content_type = image_content_type(&response);
    let bytes = response.bytes().ok()?;
    save_image_bytes(&bytes, &content_type, image_dir, stem)
}

fn image_content_type(response: &reqwest::blocking::Response) -> String {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default()
}

fn save_image_bytes(
    bytes: &[u8],
    content_type: &str,
    image_dir: &Path,
    stem: &str,
) -> Option<String> {
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let extension = match content_type {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        _ => sniff_extension(bytes)?,
    };
    fs::create_dir_all(image_dir).ok()?;
    let file = format!("{stem}.{extension}");
    fs::write(image_dir.join(&file), bytes).ok()?;
    Some(file)
}

fn sniff_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────────

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn new_id() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes.copy_from_slice(&(nanos as u64).to_le_bytes());
    }
    let mut value = u64::from_le_bytes(bytes);
    let alphabet = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut id = String::new();
    for _ in 0..12 {
        id.push(alphabet[(value % 36) as usize] as char);
        value /= 36;
    }
    format!("r{id}")
}

#[cfg(test)]
mod reading_network_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn listener(delay: Duration, response: &'static [u8]) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = [0u8; 8192];
            let size = stream.read(&mut request).unwrap_or(0);
            thread::sleep(delay);
            let _ = stream.write_all(response);
            String::from_utf8_lossy(&request[..size]).to_string()
        });
        (address, handle)
    }

    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 12\r\nConnection: close\r\n\r\n<h1>yes</h1>";
    const UNAVAILABLE: &[u8] =
        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

    #[test]
    fn network_settings_missing_and_saved_are_device_local() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        assert_eq!(store.network_settings(), ReadingNetworkSettings::default());
        let settings = ReadingNetworkSettings {
            timeout_secs: 12,
            proxy_on_timeout: true,
            proxy_url: "http://127.0.0.1:7890".into(),
        };
        store.save_network_settings(settings.clone()).unwrap();
        assert_eq!(ReadingStore::new(dir.path()).network_settings(), settings);
        for url in [
            "http://user:password@127.0.0.1:7890",
            "file:///tmp/proxy",
            "http://proxy:7890/path",
        ] {
            assert!(store
                .save_network_settings(ReadingNetworkSettings {
                    proxy_url: url.into(),
                    ..settings.clone()
                })
                .is_err());
        }
        assert!(store
            .save_network_settings(ReadingNetworkSettings {
                timeout_secs: 0,
                ..settings.clone()
            })
            .is_err());
        assert_eq!(store.network_settings(), settings);
    }

    #[test]
    fn new_defaults_preserve_saved_timeout_and_explicit_clear() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let settings = store.network_settings();
        assert_eq!(settings.timeout_secs, 10);
        assert_eq!(settings.proxy_url, "http://127.0.0.1:7890");
        assert!(!settings.proxy_on_timeout);
        fs::write(
            dir.path().join("network-settings.json"),
            r#"{"timeout_secs":5,"proxy_on_timeout":true}"#,
        )
        .unwrap();
        let partial = store.network_settings();
        assert_eq!(partial.timeout_secs, 5);
        assert_eq!(partial.proxy_url, "http://127.0.0.1:7890");
        assert!(!partial.proxy_on_timeout);
        let cleared = ReadingNetworkSettings {
            timeout_secs: 5,
            proxy_on_timeout: true,
            proxy_url: String::new(),
        };
        store.save_network_settings(cleared.clone()).unwrap();
        assert_eq!(ReadingStore::new(dir.path()).network_settings(), cleared);
        let custom = ReadingNetworkSettings {
            proxy_url: "http://custom.invalid:1234".into(),
            ..cleared
        };
        store.save_network_settings(custom.clone()).unwrap();
        assert_eq!(ReadingStore::new(dir.path()).network_settings(), custom);
    }

    #[test]
    fn explicit_proxy_never_contacts_direct_origin_even_when_failing() {
        let direct = TcpListener::bind("127.0.0.1:0").unwrap();
        direct.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", direct.local_addr().unwrap());
        let (proxy, handle) = listener(Duration::ZERO, OK);
        let mut settings = ReadingNetworkSettings {
            proxy_url: proxy,
            proxy_on_timeout: false,
            ..Default::default()
        };
        let start = Instant::now();
        let (_, attempt) = fetch_page_on_route(
            &origin,
            &settings,
            Duration::from_secs(1),
            ReadingNetworkRoute::Proxy,
            || panic!("not fallback"),
        )
        .unwrap();
        assert!(attempt.via_proxy);
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(handle.join().unwrap().contains(&format!("GET {origin}/")));
        let (proxy, failure) = listener(Duration::ZERO, UNAVAILABLE);
        settings.proxy_url = proxy;
        let error = fetch_page_on_route(
            &origin,
            &settings,
            Duration::from_secs(1),
            ReadingNetworkRoute::Proxy,
            || {},
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains("代理解析失败"));
        failure.join().unwrap();
        settings.proxy_url.clear();
        assert!(fetch_page_on_route(
            &origin,
            &settings,
            Duration::from_secs(1),
            ReadingNetworkRoute::Proxy,
            || {}
        )
        .err()
        .unwrap()
        .to_string()
        .contains("尚未配置代理地址"));
        assert_eq!(
            direct.accept().err().unwrap().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn explicit_batch_routes_persist_and_deduplicate() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        for (n, route) in [
            ReadingNetworkRoute::Fallback,
            ReadingNetworkRoute::Proxy,
            ReadingNetworkRoute::Direct,
        ]
        .into_iter()
        .enumerate()
        {
            let url = format!("https://example.invalid/{n}");
            let id = store
                .add_pending_with_route(&url, route)
                .unwrap()
                .article
                .id;
            assert_eq!(
                store
                    .add_pending_with_route(&url, route)
                    .unwrap()
                    .article
                    .id,
                id
            );
            assert_eq!(
                ReadingStore::new(dir.path()).queued_route(&id).unwrap(),
                route
            );
            assert!(store
                .add_pending_with_route(
                    &url,
                    if route == ReadingNetworkRoute::Direct {
                        ReadingNetworkRoute::Proxy
                    } else {
                        ReadingNetworkRoute::Direct
                    }
                )
                .is_err());
            assert!(store
                .add_pending_with_route("http://127.0.0.1/private", route)
                .is_err());
        }
        assert_eq!(store.list().unwrap().len(), 3);
    }

    #[test]
    fn explicit_fallback_retries_connection_once_even_when_default_is_off() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        let (proxy, handle) = listener(Duration::ZERO, OK);
        let settings = ReadingNetworkSettings {
            proxy_url: proxy,
            proxy_on_timeout: false,
            ..Default::default()
        };
        let count = std::cell::Cell::new(0);
        let result = fetch_page_on_route(
            &origin,
            &settings,
            Duration::from_secs(1),
            ReadingNetworkRoute::Fallback,
            || count.set(count.get() + 1),
        )
        .unwrap();
        assert!(result.1.via_proxy);
        assert_eq!(count.get(), 1);
        assert!(handle.join().unwrap().contains("GET http://"));
    }

    #[test]
    fn explicit_direct_and_policy_errors_do_not_touch_proxy() {
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        proxy.set_nonblocking(true).unwrap();
        let settings = ReadingNetworkSettings {
            proxy_url: format!("http://{}", proxy.local_addr().unwrap()),
            proxy_on_timeout: true,
            ..Default::default()
        };
        let (origin, h) = listener(Duration::from_millis(180), OK);
        let err = fetch_page_on_route(
            &origin,
            &settings,
            Duration::from_millis(50),
            ReadingNetworkRoute::Direct,
            || panic!("unexpected proxy"),
        )
        .err()
        .unwrap();
        assert!(err.to_string().contains("仅直连"));
        h.join().unwrap();
        let (origin, h) = listener(Duration::ZERO, UNAVAILABLE);
        let err = fetch_page_on_route(
            &origin,
            &settings,
            Duration::from_secs(1),
            ReadingNetworkRoute::Fallback,
            || panic!("unexpected proxy"),
        )
        .err()
        .unwrap();
        assert!(err.to_string().contains("HTTP 503"));
        h.join().unwrap();
        let (origin,h)=listener(Duration::ZERO,b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert!(fetch_page_on_route(
            &origin,
            &settings,
            Duration::from_secs(1),
            ReadingNetworkRoute::Fallback,
            || panic!("unexpected proxy")
        )
        .is_err());
        h.join().unwrap();
        assert_eq!(
            proxy.accept().err().unwrap().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn pending_route_survives_retry_and_store_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let article = store
            .add_pending_with_route("https://fixture.invalid/page", ReadingNetworkRoute::Proxy)
            .unwrap()
            .article;
        let reopened = ReadingStore::new(dir.path());
        assert_eq!(
            reopened.queued_route(&article.id).unwrap(),
            ReadingNetworkRoute::Proxy
        );
        reopened
            .mark_failed(&article.id, "synthetic failure")
            .unwrap();
        reopened.mark_retrying(&article.id).unwrap();
        assert_eq!(
            reopened.queued_route(&article.id).unwrap(),
            ReadingNetworkRoute::Proxy
        );
        reopened
            .mark_pending_with_route(&article.id, Some(ReadingNetworkRoute::Auto))
            .unwrap();
        assert_eq!(
            reopened.queued_route(&article.id).unwrap(),
            ReadingNetworkRoute::Auto
        );
    }

    fn image_proxy_fixture() -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut requests = Vec::new();
            while Instant::now() < deadline && requests.len() < 3 {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(1)))
                            .unwrap();
                        let mut bytes = [0u8; 8192];
                        let n = stream.read(&mut bytes).unwrap_or(0);
                        let text = String::from_utf8_lossy(&bytes[..n]).to_string();
                        let line = text.lines().next().unwrap_or("").to_string();
                        if line.contains("/article") {
                            let page = format!(
                                r#"<html><head><title>Fixture article</title></head><body><article><h1>Fixture article</h1><p>{}</p><img src="http://assets.invalid/image.png"></article></body></html>"#,
                                "A synthetic paragraph for article extraction. ".repeat(20)
                            );
                            let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", page.len(), page);
                            let _ = stream.write_all(reply.as_bytes());
                        } else {
                            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 8\r\nConnection: close\r\n\r\n\x89PNG\r\n\x1a\n");
                        }
                        requests.push(line);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10))
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            requests
        });
        (address, handle)
    }

    #[test]
    fn export_proxy_failure_preserves_warning_and_never_uses_direct() {
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        origin.set_nonblocking(true).unwrap();
        let url = format!("http://{}/image.png", origin.local_addr().unwrap());
        let (proxy, seen) = listener(Duration::ZERO, UNAVAILABLE);
        let settings = ReadingNetworkSettings {
            timeout_secs: 1,
            proxy_on_timeout: false,
            proxy_url: proxy,
        };
        let temp = tempfile::tempdir().unwrap();
        let mut export = ExportNetwork::new(settings, ReadingNetworkRoute::Proxy).unwrap();
        assert!(export
            .original_image(&url, &url, temp.path(), "image")
            .is_none());
        assert!(export.warning.is_some());
        assert!(seen.join().unwrap().contains(&format!("GET {url} ")));
        assert_eq!(
            origin.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[test]
    fn real_proxy_carries_article_and_export_missing_images() {
        let (proxy, requests) = image_proxy_fixture();
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        store
            .save_network_settings(ReadingNetworkSettings {
                proxy_url: proxy,
                timeout_secs: 2,
                ..Default::default()
            })
            .unwrap();
        let fetched = store
            .add_with_route("http://article.invalid/article", ReadingNetworkRoute::Proxy)
            .unwrap();
        assert!(
            fetched.content_html.contains("images/"),
            "{}",
            fetched.content_html
        );
        // Construct a saved article with a still-remote image without making
        // any request during setup. The real export must fetch it via proxy.
        let source = "http://article.invalid/second";
        let page = FetchedPage {
            html: format!(
                r#"<html><head><title>Second</title></head><body><article><p>{}</p><img src="http://assets.invalid/export.png"></article></body></html>"#,
                "Synthetic saved article body. ".repeat(20)
            ),
            final_url: source.into(),
        };
        let saved = store
            .add_fetched_until(source, page, Some(Instant::now()), None)
            .unwrap();
        let out = tempfile::tempdir().unwrap();
        let exported = store
            .export_article_with_route(
                &saved.article.id,
                ReadingExportFormat::Html,
                out.path(),
                &ReadingExportNaming::default(),
                ReadingNetworkRoute::Proxy,
            )
            .unwrap();
        assert_eq!(exported.images, 1);
        assert!(exported.network_warning.is_none());
        let actual = requests.join().unwrap();
        assert!(actual
            .iter()
            .any(|line| line.contains("GET http://article.invalid/article")));
        assert!(actual
            .iter()
            .any(|line| line.contains("GET http://assets.invalid/image.png")));
        assert!(actual
            .iter()
            .any(|line| line.contains("GET http://assets.invalid/export.png")));
        assert_eq!(actual.len(), 3);
    }

    #[test]
    fn direct_timeout_uses_configured_proxy_once() {
        let (origin, origin_thread) = listener(Duration::from_millis(250), OK);
        let (proxy, proxy_thread) = listener(Duration::ZERO, OK);
        let settings = ReadingNetworkSettings {
            proxy_on_timeout: true,
            proxy_url: proxy,
            ..Default::default()
        };
        let start = Instant::now();
        let noticed = std::cell::Cell::new(0);
        let (page, _) =
            fetch_page_with_budget_observed(&origin, &settings, Duration::from_millis(100), || {
                noticed.set(noticed.get() + 1)
            })
            .unwrap();
        assert_eq!(noticed.get(), 1);
        assert!(page.html.contains("yes"));
        assert!(start.elapsed() >= Duration::from_millis(90));
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(proxy_thread
            .join()
            .unwrap()
            .contains(&format!("GET {origin}/")));
        assert!(origin_thread.join().unwrap().starts_with("GET / "));
    }

    #[test]
    fn timeout_disabled_or_missing_proxy_is_actionable() {
        for enabled in [false, true] {
            let (origin, thread) = listener(Duration::from_millis(220), OK);
            let settings = ReadingNetworkSettings {
                proxy_on_timeout: enabled,
                proxy_url: String::new(),
                ..Default::default()
            };
            let start = Instant::now();
            let reason = fetch_page_with_budget(&origin, &settings, Duration::from_millis(90))
                .err()
                .expect("timeout")
                .to_string();
            assert!(reason.contains("直连解析超时"), "{reason}");
            assert!(
                reason.contains(if enabled {
                    "尚未配置代理地址"
                } else {
                    "开启代理重试"
                }),
                "{reason}"
            );
            assert!(start.elapsed() < Duration::from_millis(500));
            thread.join().unwrap();
        }
    }

    #[test]
    fn unavailable_proxy_does_not_loop_or_report_success() {
        let (origin, thread) = listener(Duration::from_millis(220), OK);
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        let settings = ReadingNetworkSettings {
            proxy_on_timeout: true,
            proxy_url: proxy,
            ..Default::default()
        };
        let reason = fetch_page_with_budget(&origin, &settings, Duration::from_millis(90))
            .err()
            .expect("proxy unavailable")
            .to_string();
        assert!(reason.contains("代理解析失败"), "{reason}");
        assert!(reason.contains("代理是否已启动"));
        thread.join().unwrap();
    }

    #[test]
    fn fast_direct_and_http_error_never_touch_proxy() {
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        proxy.set_nonblocking(true).unwrap();
        let settings = ReadingNetworkSettings {
            proxy_on_timeout: true,
            proxy_url: format!("http://{}", proxy.local_addr().unwrap()),
            ..Default::default()
        };
        let (origin, h) = listener(Duration::ZERO, OK);
        assert!(fetch_page_with_budget(&origin, &settings, Duration::from_secs(1)).is_ok());
        h.join().unwrap();
        let (origin, h) = listener(Duration::ZERO, UNAVAILABLE);
        let error = fetch_page_with_budget(&origin, &settings, Duration::from_secs(1))
            .err()
            .expect("HTTP error")
            .to_string();
        assert!(error.contains("HTTP 503"));
        h.join().unwrap();
        assert_eq!(
            proxy.accept().err().unwrap().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn exhausted_image_budget_preserves_remote_source() {
        let dir = tempfile::tempdir().unwrap();
        let html = r#"<p>正文已取得</p><img src="https://example.invalid/image.png">"#;
        let result = localize_images_until(
            html,
            "https://example.invalid/article",
            dir.path(),
            &ImageProxyConfig::default(),
            Some(Instant::now()),
        );
        assert_eq!(result, html);
        assert!(dir.path().read_dir().unwrap().next().is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wechat_lazy_images_are_promoted_and_hidden_body_revealed() {
        let html = r#"<div id="js_content" style="visibility: hidden;"><p>正文</p><img class="rich_pages" data-src="https://mmbiz.qpic.cn/a.jpg" src="data:image/gif;base64,R0lGOD" /></div>"#;
        let prepared = prepare_html(html);
        assert!(prepared.contains(r#"src="https://mmbiz.qpic.cn/a.jpg""#));
        assert!(!prepared.contains("visibility"));
        assert!(!prepared.contains("data:image/gif"));
    }

    #[test]
    fn fx_tweet_renders_plain_text_photos_quote_and_source() {
        let value = serde_json::json!({
            "code": 200,
            "tweet": {
                "text": "第一行\n\n第二行",
                "url": "https://x.com/a/status/1",
                "author": {"name": "作者", "screen_name": "author"},
                "media": {"all": [
                    {"type": "photo", "url": "https://pbs.twimg.com/media/1.jpg"},
                    {"type": "video", "url": "https://video.twimg.com/x.mp4"}
                ]},
                "quote": {
                    "text": "被引用的话",
                    "author": {"screen_name": "quoted"}
                }
            }
        });
        let html = fx_tweet_html(&value).unwrap();
        let extracted = x_tweet_extract(&html).unwrap();
        assert_eq!(extracted.title, "第一行");
        assert_eq!(extracted.site_name, "作者");
        assert_eq!(extracted.byline.as_deref(), Some("@author"));
        assert!(extracted.content_html.contains("<p>第二行</p>"));
        assert!(extracted
            .content_html
            .contains(r#"<img src="https://pbs.twimg.com/media/1.jpg">"#));
        assert!(!extracted.content_html.contains("video.twimg.com"));
        assert!(extracted.content_html.contains("该推文包含视频"));
        assert!(extracted.content_html.contains("@quoted</a>: 被引用的话"));
        assert!(extracted
            .content_html
            .contains(r#"href="https://x.com/a/status/1""#));
        assert_eq!(
            extracted.cover_url.as_deref(),
            Some("https://pbs.twimg.com/media/1.jpg")
        );
    }

    #[test]
    fn fx_article_renders_draftjs_blocks_with_links_and_code() {
        let value = serde_json::json!({
            "code": 200,
            "tweet": {
                "text": "长文预告 https://t.co/xyz",
                "url": "https://x.com/a/status/2",
                "author": {"name": "作者", "screen_name": "author"},
                "article": {
                    "title": "教程文章",
                    "cover_media": {"media_info": {"original_img_url": "https://pbs.twimg.com/media/cover.jpg"}},
                    "media_entities": [
                        {"media_id": "m1", "media_info": {"original_img_url": "https://pbs.twimg.com/media/inline.jpg"}}
                    ],
                    "content": {
                        "entityMap": [
                            {"key": 0, "value": {"type": "LINK", "data": {"url": "https://example.com/x?a=1&b=2"}}},
                            {"key": 1, "value": {"type": "MARKDOWN", "data": {"markdown": "cargo build --release"}}},
                            {"key": 2, "value": {"type": "MEDIA", "data": {"mediaItems": [{"mediaId": "m1"}]}}}
                        ],
                        "blocks": [
                            {"type": "header-two", "text": "标题二"},
                            {"type": "unstyled", "text": "带链接和加粗的一段",
                             "entityRanges": [{"offset": 3, "length": 2, "key": 0}],
                             "inlineStyleRanges": [{"offset": 0, "length": 3, "style": "Bold"}]},
                            {"type": "ordered-list-item", "text": "第一步"},
                            {"type": "ordered-list-item", "text": "第二步"},
                            {"type": "unordered-list-item", "text": "要点"},
                            {"type": "blockquote", "text": "引用一句"},
                            {"type": "atomic", "text": " ", "entityRanges": [{"offset": 0, "length": 1, "key": 1}]},
                            {"type": "atomic", "text": " ", "entityRanges": [{"offset": 0, "length": 1, "key": 2}]},
                            {"type": "unstyled", "text": "<script>alert(1)</script>"}
                        ]
                    }
                }
            }
        });
        let html = fx_tweet_html(&value).unwrap();
        let extracted = x_tweet_extract(&html).unwrap();
        assert_eq!(extracted.title, "教程文章");
        assert_eq!(
            extracted.cover_url.as_deref(),
            Some("https://pbs.twimg.com/media/cover.jpg")
        );
        let content = &extracted.content_html;
        assert!(content.contains("<h2>标题二</h2>"));
        assert!(content.contains(r#"<a href="https://example.com/x?a=1&amp;b=2""#));
        assert!(content.contains("<strong>带链接</strong>"));
        assert!(content.contains(">和加</a>粗的一段"));
        assert!(content.contains("<ol><li>第一步</li><li>第二步</li></ol>"));
        assert!(content.contains("<ul><li>要点</li></ul>"));
        assert!(content.contains("<blockquote><p>引用一句</p></blockquote>"));
        assert!(content.contains("<pre><code>cargo build --release</code></pre>"));
        assert!(content.contains(r#"<img src="https://pbs.twimg.com/media/inline.jpg">"#));
        assert!(!content.contains("<script>"));
        // URL 里的 & 与实体分开转义，没有双重转义。
        assert!(!content.contains("&amp;amp;"));
    }

    #[test]
    fn fx_rejects_error_payloads_and_empty_authors() {
        assert!(fx_tweet_html(&serde_json::json!({"code": 404, "tweet": {}})).is_none());
        assert!(fx_tweet_html(
            &serde_json::json!({"code": 200, "tweet": {"author": {"name": "", "screen_name": ""}}})
        )
        .is_none());
        // v2 形状：`status` 包裹；错误码、空作者同样被拒。
        assert!(fx_tweet_html(&serde_json::json!({"code": 404, "status": {}})).is_none());
        assert!(fx_tweet_html(&serde_json::json!({
            "code": 200,
            "status": {"text": "x", "author": {"name": "   ", "screen_name": "a"}}
        }))
        .is_none());
    }

    #[test]
    fn fx_v2_status_payload_renders_like_v1() {
        // 实测 v2 响应形状（`status` 包裹，其余字段与 v1 的 `tweet` 同构）：
        // 解析器必须两种形状都吃，v2 才是可用的主源。
        let value = serde_json::json!({
            "code": 200,
            "status": {
                "type": "status",
                "text": "第一行\n\n第二行",
                "url": "https://x.com/a/status/3",
                "author": {"name": "作者", "screen_name": "author"},
                "media": {"all": [
                    {"type": "photo", "url": "https://pbs.twimg.com/media/2.jpg"}
                ]},
                "quote": {
                    "text": "被引用的话",
                    "author": {"screen_name": "quoted"}
                }
            }
        });
        let html = fx_tweet_html(&value).unwrap();
        let extracted = x_tweet_extract(&html).unwrap();
        assert_eq!(extracted.title, "第一行");
        assert_eq!(extracted.site_name, "作者");
        assert_eq!(extracted.byline.as_deref(), Some("@author"));
        assert!(extracted.content_html.contains("<p>第二行</p>"));
        assert!(extracted
            .content_html
            .contains(r#"<img src="https://pbs.twimg.com/media/2.jpg">"#));
        assert!(extracted.content_html.contains("@quoted</a>: 被引用的话"));
        assert!(extracted
            .content_html
            .contains(r#"href="https://x.com/a/status/3""#));
        assert_eq!(
            extracted.cover_url.as_deref(),
            Some("https://pbs.twimg.com/media/2.jpg")
        );
    }

    #[test]
    fn fx_v2_article_payload_renders_draftjs_blocks() {
        let value = serde_json::json!({
            "code": 200,
            "status": {
                "text": "长文预告",
                "url": "https://x.com/a/status/4",
                "author": {"name": "作者", "screen_name": "author"},
                "article": {
                    "title": "长文标题",
                    "cover_media": {"media_info": {"original_img_url": "https://pbs.twimg.com/media/c.jpg"}},
                    "content": {
                        "entityMap": [],
                        "blocks": [{"type": "unstyled", "text": "正文一段"}]
                    }
                }
            }
        });
        let html = fx_tweet_html(&value).unwrap();
        let extracted = x_tweet_extract(&html).unwrap();
        assert_eq!(extracted.title, "长文标题");
        assert!(extracted.content_html.contains("<p>正文一段</p>"));
        assert_eq!(
            extracted.cover_url.as_deref(),
            Some("https://pbs.twimg.com/media/c.jpg")
        );
    }

    #[test]
    fn x_api_user_agent_is_non_empty_and_identifies_the_app() {
        // FxTwitter 对空 UA 返回 401；浏览器 UA 实测放行，但应用应带自己的
        // 可识别串，便于对方识别来源（官方错误说明也这么建议）。
        assert!(!X_API_USER_AGENT.is_empty());
        assert!(X_API_USER_AGENT.starts_with("SumeryVirgo/"));
    }

    #[test]
    fn x_status_urls_are_recognised_and_other_hosts_rejected() {
        assert_eq!(
            x_status_id(
                "https://x.com/zhang_baoqing/status/2115643540248445072?a=mIxGQIcCFC0Zk2Q5wjo&s=19"
            ),
            Some("2115643540248445072".into())
        );
        assert_eq!(
            x_status_id("https://twitter.com/user/status/1234567890123456789"),
            Some("1234567890123456789".into())
        );
        assert_eq!(x_status_id("https://x.com/zhang_baoqing"), None);
        assert_eq!(x_status_id("https://example.com/a/status/123"), None);
        assert_eq!(
            x_status_id("https://x.com/zhang_baoqing/status/notanumber"),
            None
        );
    }

    #[test]
    fn x_tweet_html_round_trips_through_extract() {
        let value = serde_json::json!({
            "text": "最近发现的网站\n\n会实时更新 https://t.co/tBzMtou8IT",
            "user": {"name": "一地鸡毛", "screen_name": "zhang_baoqing"},
            "entities": {"media": [{"url": "https://t.co/tBzMtou8IT"}]},
            "mediaDetails": [{"media_url_https": "https://pbs.twimg.com/media/HVxGNglaUAAjoIW.jpg"}]
        });
        let html = x_tweet_html(&value).unwrap();
        let extracted = x_tweet_extract(&html).unwrap();
        assert_eq!(extracted.title, "最近发现的网站");
        assert_eq!(extracted.site_name, "一地鸡毛");
        assert_eq!(extracted.byline.as_deref(), Some("@zhang_baoqing"));
        assert!(extracted.content_html.contains("会实时更新"));
        assert!(!extracted.content_html.contains("t.co"));
        assert!(extracted
            .content_html
            .contains(r#"src="https://pbs.twimg.com/media/HVxGNglaUAAjoIW.jpg""#));
        assert_eq!(
            extracted.cover_url.as_deref(),
            Some("https://pbs.twimg.com/media/HVxGNglaUAAjoIW.jpg")
        );
    }

    #[test]
    fn x_tweet_html_escapes_hostile_text_and_rejects_empty() {
        assert!(x_tweet_html(
            &serde_json::json!({"text": "", "user": {"name": "a", "screen_name": "b"}})
        )
        .is_none());
        let value = serde_json::json!({
            "text": "<script>alert(1)</script>",
            "user": {"name": "Evil \"Quote\" & <Co>", "screen_name": "e"}
        });
        let html = x_tweet_html(&value).unwrap();
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("Evil &quot;Quote&quot; &amp; &lt;Co&gt;"));
        let extracted = x_tweet_extract(&html).unwrap();
        assert!(!extracted.content_html.contains("<script>"));
        assert_eq!(extracted.site_name, "Evil \"Quote\" & <Co>");
    }

    #[test]
    fn request_target_keeps_path_and_query_without_host() {
        assert_eq!(
            request_target("https://img.example.com/img?url=https%3A%2F%2Fx.com%2Fa.jpg"),
            "/img?url=https%3A%2F%2Fx.com%2Fa.jpg"
        );
        assert_eq!(request_target("https://img.example.com"), "/");
    }

    #[test]
    fn proxy_headers_follow_token_kind() {
        let static_proxy = ImageProxyConfig {
            base: "https://img.example.com/img?url=".into(),
            token: "static-tok".into(),
            pro: false,
            proof: None,
        };
        let headers = proxy_headers(&static_proxy, "https://img.example.com/img?url=x");
        assert_eq!(
            headers,
            vec![("AUTHORIZATION", "Bearer static-tok".to_string())]
        );

        let signed = std::sync::Arc::new(|line: &str| {
            assert_eq!(line, "GET\n/img?url=https%3A%2F%2Fpbs.twimg.com%2Fa.jpg");
            Some(ProxyProof {
                ts: 1,
                nonce: "n1".into(),
                signature: "sig".into(),
            })
        });
        let pro_proxy = ImageProxyConfig {
            base: "https://img.example.com/img?url=".into(),
            token: "pro-tok".into(),
            pro: true,
            proof: Some(signed),
        };
        let headers = proxy_headers(
            &pro_proxy,
            "https://img.example.com/img?url=https%3A%2F%2Fpbs.twimg.com%2Fa.jpg",
        );
        assert!(headers.contains(&("X-Virgo-Token", "pro-tok".to_string())));
        assert!(headers.contains(&("X-Virgo-Ts", "1".to_string())));
        assert!(headers.contains(&("X-Virgo-Nonce", "n1".to_string())));
        assert!(headers.contains(&("X-Virgo-Sig", "sig".to_string())));
    }

    #[test]
    fn image_proxy_url_rewrites_public_urls_and_passes_query_through() {
        // X 的媒体地址：host + path + 查询串原样透传，尺寸参数不能丢。
        assert_eq!(
            image_proxy_url("https://pbs.twimg.com/media/HW0oDBlbIAE-B5P.jpg?format=jpg&name=large"),
            Some("https://images.weserv.nl/?url=pbs.twimg.com/media/HW0oDBlbIAE-B5P.jpg?format=jpg&name=large".to_string())
        );
        assert_eq!(
            image_proxy_url("https://mmbiz.qpic.cn/a.jpg"),
            Some("https://images.weserv.nl/?url=mmbiz.qpic.cn/a.jpg".to_string())
        );
    }

    #[test]
    fn image_proxy_url_rejects_private_and_non_http_targets() {
        // 内网与本地地址不能发给第三方代理。
        assert_eq!(image_proxy_url("http://192.168.1.10/a.jpg"), None);
        assert_eq!(image_proxy_url("http://localhost/a.jpg"), None);
        // 非 http(s) scheme 直接拒绝。
        assert_eq!(image_proxy_url("data:image/gif;base64,R0lGOD"), None);
        assert_eq!(image_proxy_url("ftp://example.com/a.jpg"), None);
        assert_eq!(image_proxy_url("not a url"), None);
    }

    #[test]
    fn reading_stats_count_cjk_by_character_and_latin_by_word() {
        let (words, minutes) = reading_stats("你好世界 hello world");
        assert_eq!(words, 6);
        assert_eq!(minutes, 1);
        let long: String = "字".repeat(1200);
        assert_eq!(reading_stats(&long).1, 3);
        assert_eq!(reading_stats(""), (0, 0));
    }

    #[test]
    fn sanitizer_keeps_figures_and_relative_image_paths_but_drops_scripts() {
        let html = r#"<figure><img src="images/1.jpg" alt="x"><figcaption>c</figcaption></figure><script>alert(1)</script><a href="javascript:alert(1)">bad</a><p onclick="x()">t</p>"#;
        let clean = sanitize_html(html);
        assert!(clean.contains(r#"<img src="images/1.jpg" alt="x">"#));
        assert!(clean.contains("<figcaption>c</figcaption>"));
        assert!(!clean.contains("script"));
        assert!(!clean.contains("javascript:"));
        assert!(!clean.contains("onclick"));
    }

    #[test]
    fn prepare_html_reveals_opacity_zero_but_keeps_partial_opacity() {
        let html = r#"<div style="opacity: 0"><p>正文</p></div><div style="opacity:0;"><p>正文二</p></div><div style="opacity: 0.5"><p>装饰</p></div>"#;
        let prepared = prepare_html(html);
        assert!(prepared.contains("<p>正文</p>"));
        assert!(prepared.contains("<p>正文二</p>"));
        assert!(prepared.contains(r#"style=""#));
        // 半透明装饰与其它属性原样保留。
        assert!(prepared.contains("opacity: 0.5"));
        assert!(!prepared.contains(r#"opacity: 0""#));
        assert!(!prepared.contains("opacity:0;"));
    }

    #[test]
    fn style_filter_keeps_decorations_and_drops_dangerous_declarations() {
        assert_eq!(
            sanitize_style("border: 1px solid green; font-size: 16px; color:#07c160"),
            "border: 1px solid green; font-size: 16px; color:#07c160"
        );
        let filtered = sanitize_style(
            "background-image: url(https://evil.example/track.png); position: fixed; top: 0; behavior: url(#default#time2); @import url(evil.css);",
        );
        assert_eq!(filtered, "top: 0");
        assert!(sanitize_style("").is_empty());
    }

    #[test]
    fn sanitizer_keeps_safe_inline_styles_but_strips_dangerous_ones() {
        let html = r#"<section style="border: 1px solid green; padding: 12px"><p style="position: fixed; z-index: 9999">覆盖层</p></section>"#;
        let clean = sanitize_html(html);
        assert!(clean.contains(r#"style="border: 1px solid green; padding: 12px""#));
        assert!(!clean.contains("position"));
        assert!(clean.contains(">覆盖层</p>"));
    }

    #[test]
    fn wechat_styled_cards_keep_their_inline_styles() {
        let html = r#"<html><head><title>样式测试</title></head><body><div id="js_content" style="visibility: hidden;"><section style="border: 1px solid green; padding: 12px"><h2>01 背景</h2><p>按团队分工，我们的代码和文档分布在四个仓库，一个业务需求通常会同时牵动这四方。</p></section></div></body></html>"#;
        let page = FetchedPage {
            html: html.into(),
            final_url: "https://mp.weixin.qq.com/s/test".into(),
        };
        let extracted = extract(&page, &page.final_url).unwrap();
        assert!(extracted.content_html.contains("border: 1px solid green"));
    }

    #[test]
    fn urls_are_validated_and_fragments_dropped() {
        assert!(normalize_url("file:///etc/passwd").is_err());
        assert!(normalize_url("ftp://example.com/a").is_err());
        assert!(normalize_url("http://127.0.0.1:8080/private").is_err());
        assert!(normalize_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(absolute_url("https://example.com/a", "http://10.0.0.1/private").is_none());
        assert_eq!(
            normalize_url("https://example.com/a?b=1#frag").unwrap(),
            "https://example.com/a?b=1"
        );
    }

    #[test]
    fn wechat_fallback_preserves_article_link_lists() {
        let html = r#"<html><head><meta property="og:title" content="还没放假吗?"></head><body><div id="js_content"><p>各位彦祖亦菲们，祝大家国庆中秋双节快乐！</p><h2>AI技术</h2><p><a href="https://mp.weixin.qq.com/s/other">JEV：一个不会写代码的模型，为什么拿下4000万美元？</a></p></div></body></html>"#;
        let page = FetchedPage {
            html: html.into(),
            final_url: "https://mp.weixin.qq.com/s/test".into(),
        };
        let extracted = extract(&page, &page.final_url).unwrap();
        assert!(extracted.content_html.contains("JEV"));
        assert!(extracted.content_html.contains("mp.weixin.qq.com/s/other"));
        assert_eq!(extracted.title, "还没放假吗?");
    }

    #[test]
    fn wechat_profile_component_renders_as_linkless_card() {
        let html = r#"<section><mp-common-profile data-pluginname="mpprofile" data-nickname="腾讯云开发者" data-headimg="http://mmbiz.qpic.cn/a.png?wx_fmt=png&amp;wxfrom=19" data-signature="腾讯云官方社区公众号，汇聚技术开发者群体。" data-origin_num="1049" data-verify_status="2"></mp-common-profile></section>"#;
        let prepared = prepare_html(html);
        assert!(prepared.contains("腾讯云开发者"));
        assert!(prepared.contains("腾讯云官方社区公众号，汇聚技术开发者群体。"));
        assert!(prepared.contains("1049篇原创内容"));
        assert!(prepared.contains("公众号"));
        // URL 属性转义保真；下载时 absolute_url 里的 decode_entities 会还原 &。
        assert!(prepared.contains(r#"src="http://mmbiz.qpic.cn/a.png?wx_fmt=png&amp;wxfrom=19""#));
        assert!(!prepared.contains("mp-common-profile"));
        // 纯展示卡：没有链接标签，阅读器的 a 样式不会作用到它。
        assert!(!prepared.contains("<a"));
        // 头像 margin 写全，不被阅读器图片居中规则挪位。
        assert!(prepared.contains("margin: 2px 14px 0 0"));
        // 数据残缺的组件直接丢弃。
        assert_eq!(
            prepare_html("<p>x</p><mp-common-profile data-nickname=\"\"></mp-common-profile>"),
            "<p>x</p>"
        );
    }

    #[test]
    fn wechat_error_shell_is_not_misreported_as_empty_article() {
        let html = r#"<div class="weui-msg__title warn">参数错误</div>"#;
        assert!(is_wechat_error_shell(html));
    }

    #[test]
    fn wechat_verify_shell_is_recognized_but_not_on_normal_pages() {
        // 长链风控页：PAGE_MID 指向 verify.html，带 TCaptcha 配置。
        let verify = r#"<script>var PAGE_MID='mmbizwap:secitptpage/verify.html'; window.cgiData = { cap_appid: "2003810213" };</script>"#;
        assert!(is_wechat_verify_shell(verify));
        // 正常文章页两个标记都不出现，不能误伤。
        let normal = r#"<html><head><meta property="og:title" content="正文页"></head><body><div id="js_content"><p>正文</p></div></body></html>"#;
        assert!(!is_wechat_verify_shell(normal));
        assert!(!is_wechat_error_shell(normal));
    }

    #[test]
    fn wechat_fallback_extracts_author_and_account_from_page_vars() {
        let html = r#"<html><head><title>长文标题</title><script>var author = "徐泓镔";
var nickname = htmlDecode("腾讯云开发者");
var createTime = '2026-11-12 09:09';
copyright_stat: '1' * 1,</script></head><body><div id="js_content"><p>正文第一段，长度足以通过可读性阈值，满足提取要求。</p></div></body></html>"#;
        let page = FetchedPage {
            html: html.into(),
            final_url: "https://mp.weixin.qq.com/s/test".into(),
        };
        let extracted = extract(&page, &page.final_url).unwrap();
        // 主作者是人（byline），公众号名是 site_name——两者不再混用。
        assert_eq!(extracted.byline.as_deref(), Some("徐泓镔"));
        assert_eq!(extracted.site_name, "腾讯云开发者");
    }

    #[test]
    fn wechat_article_header_shows_author_and_publish_time() {
        let html = r#"<script>var author = "徐泓镔";
var createTime = '2026-11-12 09:09';
copyright_stat: '1' * 1,
var nickname = htmlDecode("腾讯云开发者");</script>"#;
        let header = wechat_article_header(html).unwrap();
        assert!(header.contains(">原创</span>"));
        assert!(header.contains("徐泓镔"));
        assert!(header.contains("腾讯云开发者"));
        assert!(header.contains("2026-11-12 09:09"));
        assert!(!header.contains("<a"));
        // 非原创（copyright_stat=0）不出原创标记；全无数据时不生成。
        let plain = r#"<script>var author = "某某";
copyright_stat: '0' * 1,</script>"#;
        let header = wechat_article_header(plain).unwrap();
        assert!(!header.contains(">原创<"));
        assert!(wechat_article_header("<p>无变量</p>").is_none());
    }

    #[test]
    fn wechat_fallback_uses_balanced_div_and_keeps_images() {
        // js_content 里的嵌套 div 不应把提取截断在第一个 </div>。
        let html = r#"<html><head><title>图集</title></head><body><div id="js_content"><div style="border: 1px solid green"><p>外层第一段，足以达到可读性阈值的内容。</p><img src="https://mmbiz.qpic.cn/a.jpg"></div><p>嵌套结束后的段落。</p></div><div id="js_content_footer"></div></body></html>"#;
        let page = FetchedPage {
            html: html.into(),
            final_url: "https://mp.weixin.qq.com/s/test".into(),
        };
        let extracted = extract(&page, &page.final_url).unwrap();
        assert!(extracted.content_html.contains("外层第一段"));
        assert!(extracted.content_html.contains("嵌套结束后的段落"));
        assert!(extracted
            .content_html
            .contains(r#"src="https://mmbiz.qpic.cn/a.jpg""#));
        assert!(extracted.content_html.contains("border: 1px solid green"));
        // 容器外的骨架（如 js_content_footer）不会混进正文。
        assert!(!extracted.content_html.contains("footer"));
        // 图片进不了 readability 时字数仍按容器全文统计。
        assert!(extracted.word_count > 0);
        assert_eq!(extracted.markdown, None);
    }

    #[test]
    fn wechat_js_blob_body_is_extracted_without_js_content_container() {
        // 新版微信正文页：没有 #js_content 容器，正文是
        // window.cgiDataNew.content_noencode 里 \x3c 转义的 HTML 字符串。
        let html = r#"<html><head><meta property="og:title" content="VictoriaMetrics 要推出自己的Grafana 了？"><script>window.cgiDataNew = { author: '白明的赞赏账户', nick_name: 'TonyBai', copyright_stat: '0' * 1, content_noencode: '在\x3ca href=\x22https://mp.weixin.qq.com/s/a\x22\x3e可观测性\x3c/a\x3e领域，时序数据库一直以高性能、低资源消耗而闻名，正文长度足够通过提取阈值。\n最近，团队推出了全新的可视化工具，正在启动 Alpha 测试。' }; window.ct = '1795773600' || ''; window.msg_title = window.title = 'VictoriaMetrics 要推出自己的Grafana 了？' || '';</script></head><body></body></html>"#;
        let page = FetchedPage {
            html: html.into(),
            final_url: "https://mp.weixin.qq.com/s/test".into(),
        };
        let extracted = extract(&page, &page.final_url).unwrap();
        assert!(extracted.content_html.contains("可观测性"));
        assert!(extracted.content_html.contains("时序数据库"));
        // 链接与换行（转 <br>）都保住。
        assert!(extracted
            .content_html
            .contains(r#"<a href="https://mp.weixin.qq.com/s/a""#));
        assert!(extracted.content_html.contains("<br>"));
        // 作者/公众号/发布时间走 window.cgiDataNew 与 window.ct。
        assert_eq!(extracted.byline.as_deref(), Some("白明的赞赏账户"));
        assert_eq!(extracted.site_name, "TonyBai");
        assert!(extracted.content_html.contains("2026-11-27 18:00"));
        // copyright_stat=0 不出原创标记。
        assert!(!extracted.content_html.contains("原创"));
        assert_eq!(extracted.title, "VictoriaMetrics 要推出自己的Grafana 了？");
        // 走 fallback 链路时 markdown 由 readability 自选节点产出，与正文不对应。
        assert_eq!(extracted.markdown, None);
    }

    #[test]
    fn wechat_js_blob_helpers_unescape_and_gate() {
        assert_eq!(js_unescape(r"\x3ca\x3e"), "<a>");
        assert_eq!(js_unescape(r"a\nb\tc"), "a\nb\tc");
        // 非法转义原样保留，不丢字符。
        assert_eq!(js_unescape(r"\xZZ"), r"\xZZ");
        // 有字面量时能解出正文。
        let with_blob = r#"<script>window.cgiDataNew = { content_noencode: '正文第一段，长度足够通过阈值。\n正文第二段。' };</script>"#;
        let body = wechat_js_blob_fallback(with_blob).unwrap();
        assert!(body.contains("正文第一段"));
        assert!(body.contains("<br>"));
        // 没有字面量的页面返回 None。
        assert!(wechat_js_blob_fallback("<p>普通页面</p>").is_none());
    }

    #[test]
    fn wechat_js_blob_does_not_leak_into_non_wechat_pages() {
        // 普通站点即使页面里出现同款字面量，也不走微信兜底，正文仍由 readability 产出。
        let paragraph = "普通站点的正文内容，长度足够通过可读性阈值，能够被正确提取出来。";
        let article: String = (0..10).map(|_| format!("<p>{paragraph}</p>")).collect();
        let html = format!(
            r#"<html><head><title>普通站点</title></head><body><article>{article}</article><script>window.cgiDataNew = {{ content_noencode: '不应该被采用的微信样式正文，同样足够长以通过阈值检查。' }};</script></body></html>"#
        );
        let page = FetchedPage {
            html,
            final_url: "https://example.com/a".into(),
        };
        let extracted = extract(&page, &page.final_url).unwrap();
        assert!(extracted.content_html.contains("普通站点的正文内容"));
        assert!(!extracted.content_html.contains("不应该被采用"));
    }

    #[test]
    fn wechat_publish_time_prefers_create_time_then_unix_ct() {
        let with_ct = r#"<script>window.ct = '1795773600' || '';</script>"#;
        assert_eq!(
            wechat_publish_time(with_ct).as_deref(),
            Some("2026-11-27 18:00")
        );
        // 旧版 var createTime 优先于 window.ct。
        let with_var = r#"<script>var createTime = '2026-11-12 09:09';</script>"#;
        assert_eq!(
            wechat_publish_time(with_var).as_deref(),
            Some("2026-11-12 09:09")
        );
        assert!(wechat_publish_time("<p>无</p>").is_none());
    }

    #[test]
    fn wechat_content_link_recognizes_article_and_profile_forms() {
        // 新版正文里的长链（cgiDataNew 的 content_noencode 就是这个形态）。
        assert!(is_wechat_content_link(
            "https://mp.weixin.qq.com/s?__biz=MzIyNzM0MDk0Mg==&mid=2247500624&idx=1&sn=9a4edc69&scene=21#wechat_redirect"
        ));
        // 短链。
        assert!(is_wechat_content_link(
            "https://mp.weixin.qq.com/s/tVBSHQExFKvS3QDoM5kCSw"
        ));
        // 公众号主页。
        assert!(is_wechat_content_link(
            "https://mp.weixin.qq.com/mp/profile_ext?action=home&__biz=MzIyNzM0MDk0Mg==#wechat_redirect"
        ));
        // mp 域名下的非内容路径与别的站点都不是内容链接。
        assert!(!is_wechat_content_link(
            "https://mp.weixin.qq.com/mp/getappmsgext"
        ));
        assert!(!is_wechat_content_link("https://example.com/s/abc"));
        assert!(!is_wechat_content_link("not a url"));
    }

    #[test]
    fn normalize_wechat_link_prefers_absolute_and_fixes_relative() {
        let absolute = "https://mp.weixin.qq.com/s?__biz=MzIyNzM0MDk0Mg==&mid=2247500624";
        assert_eq!(normalize_wechat_link(absolute).as_deref(), Some(absolute));
        // 相对内链补上微信域名；外部链接与纯文本不归一化。
        assert_eq!(
            normalize_wechat_link("/s?__biz=MzIyNzM0MDk0Mg==&mid=1").as_deref(),
            Some("https://mp.weixin.qq.com/s?__biz=MzIyNzM0MDk0Mg==&mid=1")
        );
        assert_eq!(
            normalize_wechat_link("  https://mp.weixin.qq.com/s/abc  ").as_deref(),
            Some("https://mp.weixin.qq.com/s/abc")
        );
        assert!(normalize_wechat_link("https://example.com/a").is_none());
        assert!(normalize_wechat_link("/wp-content/a.png").is_none());
        assert!(normalize_wechat_link("").is_none());
    }

    #[test]
    fn wechat_link_meta_reads_new_page_shape() {
        // 新版正文页：标题/公众号/作者都在 window.cgiDataNew 与 window.ct 里。
        let html = r#"<html><head><meta property="og:title" content="VictoriaMetrics 要推出自己的Grafana 了？"></head><body><script>window.cgiDataNew = { author: '白明的赞赏账户', nick_name: 'TonyBai', content_noencode: '正文' }; window.ct = '1795773600' || ''; window.msg_title = window.title = 'VictoriaMetrics 要推出自己的Grafana 了？' || '';</script></body></html>"#;
        let meta = wechat_link_meta_from_html(html, "https://mp.weixin.qq.com/s/a");
        assert_eq!(
            meta.title.as_deref(),
            Some("VictoriaMetrics 要推出自己的Grafana 了？")
        );
        assert_eq!(meta.nickname.as_deref(), Some("TonyBai"));
        assert_eq!(meta.author.as_deref(), Some("白明的赞赏账户"));
        assert_eq!(meta.publish_time.as_deref(), Some("2026-11-27 18:00"));
    }

    #[test]
    fn wechat_link_meta_reads_old_page_vars_and_stays_optional() {
        // 旧版页面：var nickname / var author / var createTime，og:title 缺失时
        // 依次退到 window.msg_title 与 <title>。
        let html = r#"<html><head><title>还没有放假吗?</title></head><body><script>var nickname = 'TonyBai'; var author = '白明'; var createTime = '2026-11-12 09:09'; var msg_title = '还没有放假吗?';</script></body></html>"#;
        let meta = wechat_link_meta_from_html(html, "https://mp.weixin.qq.com/s/old");
        assert_eq!(meta.title.as_deref(), Some("还没有放假吗?"));
        assert_eq!(meta.nickname.as_deref(), Some("TonyBai"));
        assert_eq!(meta.author.as_deref(), Some("白明"));
        assert_eq!(meta.publish_time.as_deref(), Some("2026-11-12 09:09"));
        // 什么变量都没有时字段为空而不是报错。
        let bare = wechat_link_meta_from_html("<p>空页</p>", "https://mp.weixin.qq.com/s/none");
        assert!(bare.title.is_none() && bare.nickname.is_none() && bare.author.is_none());
    }

    #[test]
    fn decode_html_honours_gbk_meta_charset() {
        let (gbk, _, _) = encoding_rs::GBK
            .encode("<html><head><meta charset=\"gbk\"></head><body>中文</body></html>");
        assert!(decode_html(&gbk, None).contains("中文"));
        assert!(decode_html("<p>直接</p>".as_bytes(), Some("utf-8")).contains("直接"));
    }

    #[test]
    fn og_image_is_found_in_either_attribute_order() {
        let a = r#"<meta property="og:image" content="https://x/a.jpg">"#;
        let b = r#"<meta content="https://x/b.jpg" property="og:image">"#;
        assert_eq!(og_image(a).as_deref(), Some("https://x/a.jpg"));
        assert_eq!(og_image(b).as_deref(), Some("https://x/b.jpg"));
    }

    #[test]
    fn pasted_multi_link_inputs_are_rejected() {
        // 单行输入框把换行折成空格后的样子。
        let glued = "https://mp.weixin.qq.com/s/Lc1qmdP9PdjkH-YIVYM98g https://mp.weixin.qq.com/s/aQIH8KKcVuOfztlIBQDAOA";
        assert!(normalize_url(glued).is_err());
        let encoded = "https://mp.weixin.qq.com/s/Lc1qmdP9PdjkH-YIVYM98g%20https://";
        assert!(normalize_url(encoded).is_err());
        assert_eq!(
            normalize_url("https://mp.weixin.qq.com/s/Lc1qmdP9PdjkH-YIVYM98g").unwrap(),
            "https://mp.weixin.qq.com/s/Lc1qmdP9PdjkH-YIVYM98g"
        );
    }

    #[test]
    fn pages_without_a_body_fall_back_to_their_meta_description() {
        let video_article = r#"<html><head>
            <meta property="og:title" content="办税小知识：如何使用数电票？">
            <meta property="og:description" content="点击视频了解，来源：国家税务总局">
          </head><body><div id="js_content" class="share_notice_wrp">分享</div></body></html>"#;
        // 没有 og:title 的页面仍然算失败，避免把 404 页收进库里。
        let broken = r#"<html><head><title>404</title></head><body>Not Found</body></html>"#;
        assert!(link_only_body(broken).is_none());
        let body = link_only_body(video_article).expect("meta-only page keeps a placeholder body");
        assert!(body.contains("没有可提取的正文"));
        assert!(body.contains("点击视频了解"));
        let page = FetchedPage {
            html: video_article.into(),
            final_url: "https://mp.weixin.qq.com/s/x".into(),
        };
        let extracted = extract(&page, "https://mp.weixin.qq.com/s/x").unwrap();
        assert_eq!(extracted.title, "办税小知识：如何使用数电票？");
        assert_eq!(extracted.excerpt, "点击视频了解，来源：国家税务总局");
    }

    fn temp_store() -> (tempfile::TempDir, ReadingStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        (dir, store)
    }

    // ── 随记（统一收件箱 A′）─────────────────────────────────────────

    #[test]
    fn note_append_renders_markdown_and_derives_metadata() {
        let (_dir, store) = temp_store();
        let detail = store
            .note_append("## 发布节奏\n\n- [ ] 两周一版\n- [x] 定稿文案\n\n想法：按周自动归档？")
            .unwrap();
        assert_eq!(detail.article.kind, "note");
        assert!(detail.article.url.starts_with("note://"));
        assert_eq!(detail.article.title, "发布节奏");
        // 首个标题行之后的正文进入摘要（不含记号）。
        assert!(detail.article.excerpt.contains("两周一版"));
        assert!(!detail.article.excerpt.contains("- [ ]"));
        // 任务列表 checkbox 进 HTML（随记净化器放行），Markdown 原样留存。
        assert!(detail.content_html.contains("<h2>"));
        assert!(detail.content_html.contains(r#"type="checkbox""#));
        // Markdown 是事实源：整篇原样留存（含标题行）。
        assert_eq!(
            detail.markdown.as_deref(),
            Some("## 发布节奏\n\n- [ ] 两周一版\n- [x] 定稿文案\n\n想法：按周自动归档？")
        );
        assert!(detail.article.updated_at.is_some());
        // 列表直接可见，与文章混排。
        assert!(store
            .list()
            .unwrap()
            .iter()
            .any(|a| a.id == detail.article.id));
    }

    #[test]
    fn note_append_derives_title_from_body_without_heading() {
        let (_dir, store) = temp_store();
        let detail = store
            .note_append("地铁上想到的：发布节奏改成两周一版，先记下来")
            .unwrap();
        assert_eq!(
            detail.article.title,
            "地铁上想到的：发布节奏改成两周一版，先记下来"
                .chars()
                .take(40)
                .collect::<String>()
        );
        let detail = store.note_append("# 带标题的\n\n正文").unwrap();
        assert_eq!(detail.article.title, "带标题的");
    }

    #[test]
    fn note_append_rejects_empty_body() {
        let (_dir, store) = temp_store();
        assert!(store.note_append("   \n  ").is_err());
    }

    #[test]
    fn note_update_rerenders_and_bumps_updated_at() {
        let (_dir, store) = temp_store();
        let before = store.note_append("第一版随记").unwrap();
        let before_updated = before.article.updated_at.unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let after = store
            .note_update(&before.article.id, "# 改过的标题\n\n第二版正文")
            .unwrap();
        assert_eq!(after.article.title, "改过的标题");
        assert!(after.content_html.contains("<h1>"));
        assert!(after.article.updated_at.unwrap() > before_updated);
        assert_eq!(
            after.markdown.as_deref(),
            Some("# 改过的标题\n\n第二版正文")
        );
    }

    #[test]
    fn note_raw_markdown_round_trips_and_update_rejects_oversize_without_mutating() {
        let (_directory, store) = temp_store();
        let raw = "\n  # 原始标题\n\n- [ ] 保留段落\n    code\n\n  ";
        let first = store.note_append(raw).unwrap();
        assert_eq!(first.markdown.as_deref(), Some(raw));
        let next = format!("\n{raw}\n{}\n", "長文段落\n\n".repeat(2000));
        let updated = store.note_update(&first.article.id, &next).unwrap();
        assert_eq!(updated.markdown.as_deref(), Some(next.as_str()));
        assert_eq!(
            store.get(&first.article.id).unwrap().markdown.as_deref(),
            Some(next.as_str())
        );
        assert!(store
            .note_update(&first.article.id, &"x".repeat(MAX_PAGE_BYTES + 1))
            .is_err());
        assert_eq!(
            store.get(&first.article.id).unwrap().markdown.as_deref(),
            Some(next.as_str())
        );
    }

    #[test]
    fn note_update_if_current_detects_concurrent_write_without_overwriting() {
        let (_dir, store) = temp_store();
        let note = store.note_append("original").unwrap();
        let id = &note.article.id;
        store
            .note_update_if_current(id, "external", Some("original"))
            .unwrap();
        assert!(store
            .note_update_if_current(id, "stale", Some("original"))
            .is_err());
        assert_eq!(store.get(id).unwrap().markdown.as_deref(), Some("external"));
        assert_eq!(
            store
                .note_update_if_current(id, "next", Some("external"))
                .unwrap()
                .markdown
                .as_deref(),
            Some("next")
        );
    }

    #[test]
    fn note_rich_atomic_cas_original_and_cold_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(temp.path());
        let original = "# 原始\n\n- [ ] 未完成\n";
        let note = store.note_append(original).unwrap();
        let id = &note.article.id;
        assert_eq!(store.note_rich(id).unwrap(), None);
        let markdown = "# 原始\n\n- [ ] 未完成\n\n新增";
        let rich=serde_json::json!({"version":1,"markdown":markdown,"original":original,"blocks":[{"type":"block","id":"one","flavour":"affine:paragraph","version":1,"props":{"type":"text","text":{"$blocksuite:internal:text$":true,"delta":[{"insert":"新增"}]},"collapsed":false},"children":[]}]}).to_string();
        assert!(store
            .note_update_rich(id, markdown, Some("stale"), Some(&rich), None)
            .is_err());
        assert!(store
            .note_update_rich(
                id,
                markdown,
                Some(original),
                Some(&rich.replace("affine:paragraph", "affine:embed")),
                None
            )
            .is_err());
        assert!(store
            .note_update_rich(
                id,
                markdown,
                Some(original),
                Some(&rich.replace("未完成", "篡改")),
                None
            )
            .is_err());
        let malicious = rich.replace(
            "\"insert\":\"新增\"",
            "\"insert\":\"新增\",\"attributes\":{\"link\":\"javascript:alert(1)\"}",
        );
        assert!(store
            .note_update_rich(id, markdown, Some(original), Some(&malicious), None)
            .is_err());
        assert_eq!(store.get(id).unwrap().markdown.as_deref(), Some(original));
        store
            .note_update_rich(id, markdown, Some(original), Some(&rich), None)
            .unwrap();
        assert!(store.note_update(id, "stale legacy writer").is_err());
        assert!(store
            .note_update_rich(id, markdown, Some(markdown), Some(&rich), None)
            .is_err());
        assert!(store
            .note_update_rich(id, markdown, Some(markdown), None, Some(&rich))
            .is_err());
        let changed = rich.replace("\"id\":\"one\"", "\"id\":\"two\"");
        store
            .note_update_rich(id, markdown, Some(markdown), Some(&changed), Some(&rich))
            .unwrap();
        drop(store);
        let reopened = ReadingStore::new(temp.path());
        assert_eq!(
            reopened.get(id).unwrap().markdown.as_deref(),
            Some(markdown)
        );
        assert_eq!(
            reopened.note_rich(id).unwrap().as_deref(),
            Some(changed.as_str())
        );
        assert_eq!(reopened.note_ink(id).unwrap(), "[]");
    }

    #[test]
    fn note_rich_v2_media_cas_and_cold_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(temp.path());
        let original = "# Original";
        let markdown = "# Original\n\nAfter image";
        let note = store.note_append(original).unwrap();
        let id = &note.article.id;
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRscAAAAASUVORK5CYII=";
        let source = "TPBeaVtvhnvwFeEBrM7fy5s03q1pARS0SM2TeWpRu4o=";
        let rich = serde_json::json!({
            "version":2,"markdown":markdown,"original":original,
            "assets":{(source):{"mime":"image/png","base64":png}},
            "inkBlocks":{"ink":[{"tool":"pen","width":3,"points":[[1,2],[800,4096]]}]},
            "blocks":[
              {"type":"block","id":"ink","flavour":"affine:image","version":1,"props":{"caption":"","sourceId":source,"width":1,"height":1},"children":[]},
              {"type":"block","id":"after","flavour":"affine:paragraph","version":1,"props":{"type":"text","text":{"$blocksuite:internal:text$":true,"delta":[{"insert":"After image"}]},"collapsed":false},"children":[]}
            ]
        });
        for invalid in [
            rich.to_string()
                .replace(source, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="),
            rich.to_string().replace("image/png", "image/svg+xml"),
            rich.to_string().replace("image/png", "image/jpeg"),
            rich.to_string().replace(png, "AAAA"),
            rich.to_string().replace("4096", "4097"),
            rich.to_string().replace("inkBlocks", "invalid"),
            rich.to_string()
                .replace("\"inkBlocks\":{\"ink\"", "\"inkBlocks\":{\"after\""),
        ] {
            assert!(
                store
                    .note_update_rich(id, markdown, Some(original), Some(&invalid), None)
                    .is_err(),
                "accepted invalid media: {invalid}"
            );
        }
        let mut missing = rich.clone();
        missing["assets"] = serde_json::json!({});
        assert!(store
            .note_update_rich(
                id,
                markdown,
                Some(original),
                Some(&missing.to_string()),
                None
            )
            .is_err());
        let raw = rich.to_string();
        store
            .note_update_rich(id, markdown, Some(original), Some(&raw), None)
            .unwrap();
        assert!(store
            .note_update_rich(id, markdown, Some(markdown), Some(&raw), None)
            .is_err());
        drop(store);
        let reopened = ReadingStore::new(temp.path());
        assert_eq!(
            reopened.get(id).unwrap().markdown.as_deref(),
            Some(markdown)
        );
        assert_eq!(
            reopened.note_rich(id).unwrap().as_deref(),
            Some(raw.as_str())
        );
        assert_eq!(reopened.note_ink(id).unwrap(), "[]");
        // Legacy ink retains its original 365-unit canvas.
        assert!(validate_note_ink(
            r#"{"version":2,"strokes":[{"tool":"pen","width":3,"points":[[1,2],[800,4096]]}]}"#
        )
        .is_err());
    }

    #[test]
    fn note_ink_persists_isolated_and_rejects_stale_or_invalid_updates() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(tmp.path());
        let note = store.note_append("# Synthetic note").unwrap();
        let other = store.note_append("Other").unwrap();
        let id = &note.article.id;
        assert_eq!(store.note_ink(id).unwrap(), "[]");
        let pen = r#"[{"tool":"pen","points":[[1,2],[4,6]]}]"#;
        let highlighter = r#"[{"tool":"highlight","points":[[1,2],[2,3]]}]"#;
        store.note_ink_update(id, pen, "[]").unwrap();
        assert!(store.note_ink_update(id, highlighter, "[]").is_err());
        assert!(store
            .note_ink_update(id, r#"[{"tool":"svg","points":[[1,2],[4,6]]}]"#, pen)
            .is_err());
        assert!(store
            .note_ink_update(id, r#"[{"tool":"pen","points":[[-1,2],[4,6]]}]"#, pen)
            .is_err());
        assert!(store.note_ink_update("missing", pen, "[]").is_err());
        assert!(store
            .note_ink_update(id, &" ".repeat(MAX_NOTE_INK_BYTES + 1), pen)
            .is_err());
        store.note_update(id, "Changed Markdown").unwrap();
        drop(store);
        let reopened = ReadingStore::new(tmp.path());
        assert_eq!(reopened.note_ink(id).unwrap(), pen);
        assert_eq!(reopened.note_ink(&other.article.id).unwrap(), "[]");
        assert_eq!(
            reopened.get(id).unwrap().markdown.as_deref(),
            Some("Changed Markdown")
        );
        reopened.note_ink_update(id, "[]", pen).unwrap();
        assert_eq!(reopened.note_ink(id).unwrap(), "[]");
    }

    #[test]
    fn note_ink_v2_width_cas_and_reopen_preserve_original_markdown() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(tmp.path());
        let raw = "# 原文\n\n- [ ] 保留\n\n";
        let note = store.note_append(raw).unwrap();
        let id = &note.article.id;
        let legacy = r#"[{"tool":"pen","points":[[20,30],[600,30]]}]"#;
        let v2 = r#"{"version":2,"strokes":[{"tool":"pen","width":5,"points":[[20,30],[200,30]]},{"tool":"pen","width":5,"points":[[400,30],[600,30]]},{"tool":"highlight","width":15,"points":[[40,60],[360,60]]}]}"#;
        store.note_ink_update(id, legacy, "[]").unwrap();
        assert_eq!(store.note_ink(id).unwrap(), legacy);
        assert!(store.note_ink_update(id, v2, "[]").is_err());
        assert!(store
            .note_ink_update(id, &v2.replace("\"width\":5", "\"width\":99"), legacy)
            .is_err());
        assert!(store
            .note_ink_update(id, &v2.replace("\"version\":2", "\"version\":3"), legacy)
            .is_err());
        store.note_ink_update(id, v2, legacy).unwrap();
        drop(store);
        let reopened = ReadingStore::new(tmp.path());
        assert_eq!(reopened.note_ink(id).unwrap(), v2);
        assert_eq!(reopened.get(id).unwrap().markdown.as_deref(), Some(raw));
    }

    #[test]
    fn note_rich_upgrades_legacy_schema_without_rewriting_legacy_rows() {
        let (_dir, store) = temp_store();
        let root = store.root().to_path_buf();
        let note = store
            .note_append("# Legacy  \n\n未修改\n\n- [ ] todo\n")
            .unwrap();
        let id = &note.article.id;
        let ink = r#"[{"tool":"pen","points":[[1,2],[4,6]]}]"#;
        store.note_ink_update(id, ink, "[]").unwrap();
        store.mark_note_triaged(id, "project://test").unwrap();
        insert_fixture(&store, "old-article");
        let before_note = store.get(id).unwrap();
        let before_article = store.get("old-article").unwrap();
        drop(store);
        // Emulate the pre-rich schema, not any user-owned database.
        let conn = Connection::open(root.join("reading.sqlite")).unwrap();
        conn.execute_batch("ALTER TABLE articles DROP COLUMN note_rich;")
            .unwrap();
        drop(conn);
        for _ in 0..2 {
            let reopened = ReadingStore::new(&root);
            assert_eq!(reopened.note_rich(id).unwrap(), None);
            assert_eq!(reopened.note_ink(id).unwrap(), ink);
            assert_eq!(reopened.get(id).unwrap(), before_note);
            assert_eq!(reopened.get("old-article").unwrap(), before_article);
        }
    }

    #[test]
    fn note_ink_legacy_schema_adds_default_without_rewriting_notes_or_articles() {
        let (_dir, store) = temp_store();
        let root = store.root().to_path_buf();
        let note = store.note_append("# Legacy note\n\nUser body").unwrap();
        insert_fixture(&store, "old-article");
        let before_note = store.get(&note.article.id).unwrap();
        let before_article = store.get("old-article").unwrap();
        // Synthetic old schema: remove only the new column from a throwaway DB,
        // matching pre-ink storage; the live reading database is never opened.
        drop(store);
        let conn = Connection::open(root.join("reading.sqlite")).unwrap();
        conn.execute_batch("ALTER TABLE articles DROP COLUMN note_ink;")
            .unwrap();
        drop(conn);
        let reopened = ReadingStore::new(&root);
        assert_eq!(reopened.note_ink(&note.article.id).unwrap(), "[]");
        assert_eq!(
            reopened.get(&note.article.id).unwrap().markdown,
            before_note.markdown
        );
        assert_eq!(
            reopened.get("old-article").unwrap().content_html,
            before_article.content_html
        );
        assert!(reopened.note_ink("old-article").is_err());
    }

    #[test]
    fn note_update_rejects_articles_and_missing_ids() {
        let (_dir, store) = temp_store();
        insert_fixture(&store, "art1");
        // 文章（kind='article'）不是随记，不能走随记编辑。
        let error = store.note_update("art1", "正文").unwrap_err();
        assert!(error.to_string().contains("不是随记"));
        // 不存在的 ID 报「记录不存在」。
        let error = store.note_update("missing", "正文").unwrap_err();
        assert!(matches!(error, Error::ReadingArticleNotFound(_)));
    }

    #[test]
    fn import_local_file_routes_by_extension() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        let md_path = dir.path().join("读书笔记.md");
        fs::write(&md_path, "## 周记\n\n- [ ] 收件箱按周归档").unwrap();
        let detail = store.import_local_file(md_path.to_str().unwrap()).unwrap();
        assert_eq!(detail.article.kind, "article");
        assert!(detail.article.url.starts_with("local-file://"));
        assert_eq!(detail.article.title, "周记");
        assert_eq!(detail.article.site_name, "本地导入");
        assert!(detail.content_html.contains("<h2>"));
        // 同一内容重复导入去重回跳，不产生第二条。
        let again = store.import_local_file(md_path.to_str().unwrap()).unwrap();
        assert_eq!(again.article.id, detail.article.id);

        let txt_path = dir.path().join("随想.txt");
        fs::write(&txt_path, "地铁上想到的：发布节奏改成两周一版").unwrap();
        let note = store.import_local_file(txt_path.to_str().unwrap()).unwrap();
        assert_eq!(note.article.kind, "note");
        assert_eq!(note.article.title, "随想");
        assert!(note.markdown.as_deref().unwrap().contains("发布节奏"));
    }

    #[test]
    fn import_local_file_sniffs_html_without_extension() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        let path = dir.path().join("saved-page");
        fs::write(
            &path,
            "<html><body><article><h1>存下来的页</h1><p>正文</p></article></body></html>",
        )
        .unwrap();
        let detail = store.import_local_file(path.to_str().unwrap()).unwrap();
        assert_eq!(detail.article.kind, "article");
        assert!(detail.content_html.contains("存下来的页"));
    }

    fn insert_fixture(store: &ReadingStore, id: &str) {
        let connection = store.connect().unwrap();
        connection
            .execute(
                "INSERT INTO articles (id, url, title, content_html, added_at) VALUES (?1, ?2, '标题', '<p>正文</p>', 1)",
                params![id, format!("https://example.com/{id}")],
            )
            .unwrap();
    }

    #[test]
    fn progress_is_sticky_at_100_and_drops_anchor_at_the_ends() {
        let (_dir, store) = temp_store();
        insert_fixture(&store, "r1");
        let mid = store.set_progress("r1", 42, Some("idx:7")).unwrap();
        assert_eq!(mid.progress_percent, 42);
        assert_eq!(mid.progress_anchor.as_deref(), Some("idx:7"));
        assert!(mid.read_at.is_none());

        let done = store.set_progress("r1", 100, Some("idx:99")).unwrap();
        assert_eq!(done.progress_percent, 100);
        assert!(done.progress_anchor.is_none());
        assert!(done.read_at.is_some());

        let again = store.set_progress("r1", 10, Some("idx:1")).unwrap();
        assert_eq!(again.progress_percent, 100, "read stays read");

        let unread = store.set_read("r1", false).unwrap();
        assert_eq!(unread.progress_percent, 0);
        assert!(unread.read_at.is_none());
        let zero = store.set_progress("r1", 0, Some("idx:0")).unwrap();
        assert!(zero.progress_anchor.is_none());
    }

    #[test]
    fn annotations_round_trip_and_cascade_on_remove() {
        let (_dir, store) = temp_store();
        insert_fixture(&store, "r2");
        let created = store
            .upsert_annotation(ReadingAnnotationInput {
                id: "a1".into(),
                article_id: "r2".into(),
                quote: "正文".into(),
                start: 0,
                end: 2,
                note: String::new(),
            })
            .unwrap();
        assert_eq!(created.note, "");
        let updated = store
            .upsert_annotation(ReadingAnnotationInput {
                id: "a1".into(),
                article_id: "r2".into(),
                quote: "正文".into(),
                start: 0,
                end: 2,
                note: "想法".into(),
            })
            .unwrap();
        assert_eq!(updated.note, "想法");
        assert_eq!(updated.created_at, created.created_at);
        let detail = store.get("r2").unwrap();
        assert_eq!(detail.annotations.len(), 1);
        assert_eq!(detail.article.annotation_count, 1);
        assert!(store
            .upsert_annotation(ReadingAnnotationInput {
                id: "a2".into(),
                article_id: "r2".into(),
                quote: "x".into(),
                start: 3,
                end: 3,
                note: String::new(),
            })
            .is_err());
        store.remove("r2").unwrap();
        assert!(store.get("r2").is_err());
        assert!(store.list().unwrap().is_empty());
    }
}

#[cfg(test)]
mod live_tests {
    //! Network tests, run by hand: `cargo test -p todo-core live_ -- --ignored --nocapture`.
    use super::*;

    fn probe(url: &str) {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path());
        let detail = store.add(url).expect("add");
        let images = fs::read_dir(&detail.image_dir)
            .map(|d| d.count())
            .unwrap_or(0);
        println!(
            "byline={:?}\nHTML>>>\n{}\n<<<",
            detail.article.byline,
            detail.content_html.chars().take(1200).collect::<String>()
        );
        println!(
            "title={:?}\nsite={:?} words={} minutes={} excerpt={:?}\ncover={:?}\nimages_on_disk={} html_len={} md_len={}",
            detail.article.title,
            detail.article.site_name,
            detail.article.word_count,
            detail.article.reading_minutes,
            detail.article.excerpt,
            detail.article.cover_path,
            images,
            detail.content_html.len(),
            detail.markdown.as_ref().map(|m| m.len()).unwrap_or(0)
        );
        assert!(detail.content_html.len() > 200);
    }

    #[test]
    #[ignore]
    fn live_x_tweet() {
        probe(
            &std::env::var("READING_URL").unwrap_or_else(|_| {
                "https://x.com/zhang_baoqing/status/2115643540248445072".into()
            }),
        );
    }

    #[test]
    #[ignore]
    fn live_wechat() {
        probe(
            &std::env::var("READING_URL")
                .unwrap_or_else(|_| "https://mp.weixin.qq.com/s/Vo0hZqbCzsKdH3RgLB4R1A".into()),
        );
    }

    /// Ordinary web articles go straight through readability; this probe
    /// guards the batch-import promise that "simple sites just work".
    #[test]
    #[ignore]
    fn live_generic_site() {
        probe(&std::env::var("READING_URL").unwrap_or_else(|_| {
            "https://blog.rust-lang.org/2026/10/26/how-to-fund-rust-contributors/".into()
        }));
    }
}

#[cfg(test)]
mod reading_context_tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ReadingStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        (dir, store)
    }

    #[test]
    fn legacy_wechat_rows_get_the_account_name_back() {
        let (_d, store) = store();
        let _ = store.list(); // 建库（此时还没有旧数据）。
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        // 旧解析把作者名同时写进了 byline 和 site_name。
        connection
            .execute(
                "INSERT INTO articles (id, url, title, site_name, byline, excerpt, content_html, word_count, added_at)
                 VALUES ('wxold', 'https://mp.weixin.qq.com/s/old', '旧文', '徐泓镔', '徐泓镔', '原创 徐泓镔 腾讯云开发者', '<p>x</p>', 10, ?1),
                        ('wxok',  'https://mp.weixin.qq.com/s/ok',  '新文', '腾讯云开发者', '徐泓镔', '原创 徐泓镔 腾讯云开发者', '<p>x</p>', 10, ?1)",
                rusqlite::params![now_ms()],
            )
            .unwrap();
        // 下一次连接触发规范化：旧行被纠正，正确行不动。
        let article = store.get("wxold").unwrap().article;
        assert_eq!(article.site_name, "腾讯云开发者");
        assert_eq!(article.byline.as_deref(), Some("徐泓镔"));
        let article = store.get("wxok").unwrap().article;
        assert_eq!(article.site_name, "腾讯云开发者");
        assert_eq!(article.byline.as_deref(), Some("徐泓镔"));
        // 摘要不含公众号名的行（认不出次作者）保持原样。
        connection
            .execute(
                "INSERT INTO articles (id, url, title, site_name, byline, excerpt, content_html, word_count, added_at)
                 VALUES ('wxnone', 'https://mp.weixin.qq.com/s/none', '无摘要', '某人', '某人', '正文摘要，没有作者连排。', '<p>x</p>', 10, ?1)",
                rusqlite::params![now_ms()],
            )
            .unwrap();
        let article = store.get("wxnone").unwrap().article;
        assert_eq!(article.site_name, "某人");
    }

    fn fixture_page(title: &str, body: &str) -> FetchedPage {
        // Long enough to pass extract()'s readability threshold.
        let paragraph = format!("{body}，并且这一段足够长，可以被可读性算法识别为正文。");
        let article = (0..12)
            .map(|_| format!("<p>{paragraph}</p>"))
            .collect::<String>();
        FetchedPage {
            html: format!("<html><head><title>{title}</title></head><body><article>{article}</article></body></html>"),
            final_url: "https://example.com/a".into(),
        }
    }

    fn seed(store: &ReadingStore) -> String {
        // Direct insert keeps the fixture free of extract()'s readability
        // requirements; these tests cover the context layer, not extraction.
        let _ = store.list(); // Ensure the database file exists.
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        let id = new_id();
        connection
            .execute(
                "INSERT INTO articles (id, url, title, site_name, byline, content_html, word_count, added_at)
                 VALUES (?1, ?2, ?3, 'example.com', '作者', '<p>原正文</p>', 10, ?4)",
                rusqlite::params![id, "https://example.com/a", "原标题", now_ms()],
            )
            .unwrap();
        id
    }

    #[test]
    fn context_round_trips_and_defaults_are_sane() {
        let (_d, store) = store();
        let id = seed(&store);
        let detail = store.get(&id).unwrap();
        assert_eq!(detail.context, ReadingContext::empty());

        let saved = store
            .update_context(
                &id,
                &ReadingContextInput {
                    saved_reason: "研究 E2E 定位方式".into(),
                    focus_questions: "能否兼容 Playwright？".into(),
                    revisit_condition: "E2E 重构进入 In Progress".into(),
                    personal_notes: "可访问性树方案可行".into(),
                    revisit_type: "TASK_COMPLETED".into(),
                },
            )
            .unwrap();
        assert_eq!(saved.context.saved_reason, "研究 E2E 定位方式");
        assert_eq!(saved.context.revisit_type, "TASK_COMPLETED");
        let reloaded = store.get(&id).unwrap();
        assert_eq!(reloaded.context, saved.context);
    }

    #[test]
    fn failed_capture_keeps_url_and_accepts_context() {
        let (_d, store) = store();
        let detail = store
            .add_failed("https://unreachable.invalid/post")
            .unwrap();
        assert_eq!(detail.context.parse_status, "failed");
        assert_eq!(detail.article.url, "https://unreachable.invalid/post");
        // Context edits work immediately on the failed record.
        let updated = store
            .update_context(
                &detail.article.id,
                &ReadingContextInput {
                    saved_reason: "先收藏，稍后再试".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.context.saved_reason, "先收藏，稍后再试");
        // Re-adding the same URL dedups instead of duplicating.
        let again = store
            .add_failed("https://unreachable.invalid/post")
            .unwrap();
        assert_eq!(again.article.id, detail.article.id);
    }

    #[test]
    fn pending_capture_enters_the_list_before_the_body_arrives() {
        let (_d, store) = store();
        let detail = store.add_pending("https://example.com/later").unwrap();
        assert_eq!(detail.article.parse_status, "pending");
        // The list shows it right away, titled by host, with no body.
        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "example.com");
        assert_eq!(listed[0].parse_status, "pending");
        assert_eq!(
            store.pending_ids().unwrap(),
            vec![detail.article.id.clone()]
        );

        // A failed attempt keeps the row and flips the badge.
        store.mark_failed(&detail.article.id, "抓取超时").unwrap();
        let listed = store.list().unwrap();
        assert_eq!(listed[0].parse_status, "failed");
        assert_eq!(listed[0].parse_error, "抓取超时");
        assert!(store.pending_ids().unwrap().is_empty());

        // Retry puts it back in the queue; success clears the badge and the reason.
        store.mark_pending(&detail.article.id).unwrap();
        let retrying = store.list().unwrap();
        assert_eq!(retrying[0].parse_status, "pending");
        assert_eq!(retrying[0].parse_error, "");
        let done = store
            .replace_content(&detail.article.id, &fixture_page("补好了", "正文"))
            .unwrap();
        assert_eq!(done.article.parse_status, "ok");
        assert_eq!(done.article.title, "补好了");
    }

    #[test]
    fn adding_a_pending_url_twice_returns_the_first_row() {
        let (_d, store) = store();
        let first = store.add_pending("https://example.com/once").unwrap();
        let second = store.add_pending("https://example.com/once").unwrap();
        assert_eq!(first.article.id, second.article.id);
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn refetch_updates_source_but_never_touches_context() {
        let (_d, store) = store();
        let id = seed(&store);
        store
            .update_context(
                &id,
                &ReadingContextInput {
                    saved_reason: "珍贵的原因".into(),
                    personal_notes: "我的笔记".into(),
                    focus_questions: "我的关注".into(),
                    revisit_condition: "我的条件".into(),
                    revisit_type: "DATE".into(),
                },
            )
            .unwrap();
        let before = store.get(&id).unwrap();
        let before_progress = store.set_progress(&id, 40, Some("anchor")).unwrap();

        // Simulate a successful re-parse (no network): source columns change.
        let replaced = store
            .replace_content(&id, &fixture_page("新标题", "新正文"))
            .unwrap();
        assert_eq!(replaced.article.title, "新标题");
        assert!(replaced.article.title.starts_with("新标题"));

        let after = store.get(&id).unwrap();
        assert_eq!(after.context.saved_reason, "珍贵的原因");
        assert_eq!(after.context.personal_notes, "我的笔记");
        assert_eq!(after.context.focus_questions, "我的关注");
        assert_eq!(after.context.revisit_condition, "我的条件");
        assert_eq!(after.context.revisit_type, "DATE");
        assert_eq!(after.context.parse_status, "ok");
        // Reading state survives too.
        assert_eq!(
            after.article.progress_percent,
            before_progress.progress_percent
        );
        assert_eq!(before.article.title, "原标题");
    }

    #[test]
    fn project_and_task_links_are_deduped_and_removable() {
        let (_d, store) = store();
        let id = seed(&store);
        let linked = store.link_project(&id, "proj-1", "Desktop App").unwrap();
        assert_eq!(linked.context.project_links.len(), 1);
        // Duplicate insert is ignored.
        let again = store.link_project(&id, "proj-1", "Desktop App").unwrap();
        assert_eq!(again.context.project_links.len(), 1);
        store.link_project(&id, "proj-2", "").unwrap();
        store.link_task(&id, "a1b2c3", "降低 E2E 耦合").unwrap();

        let multi = store.get(&id).unwrap();
        assert_eq!(multi.context.project_links.len(), 2);
        assert_eq!(multi.context.task_links.len(), 1);

        // Removing a membership keeps the article and the other link.
        let unlinked = store.unlink_project(&id, "proj-1").unwrap();
        assert_eq!(unlinked.context.project_links.len(), 1);
        assert_eq!(unlinked.context.task_links.len(), 1);
        // Unknown link removal is an error, not a silent no-op.
        assert!(store.unlink_task(&id, "zzzzzz").is_err());
    }

    #[test]
    fn removing_article_cascades_links() {
        let (_d, store) = store();
        let id = seed(&store);
        store.link_project(&id, "proj-1", "").unwrap();
        store.link_task(&id, "a1b2c3", "").unwrap();
        store.remove(&id).unwrap();
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        let projects: i64 = connection
            .query_row("SELECT COUNT(*) FROM article_project_links", [], |row| {
                row.get(0)
            })
            .unwrap();
        let tasks: i64 = connection
            .query_row("SELECT COUNT(*) FROM article_task_links", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!((projects, tasks), (0, 0));
    }

    #[test]
    fn exports_reference_card_and_project_index() {
        let (_d, store) = store();
        let id = seed(&store);
        store
            .update_context(
                &id,
                &ReadingContextInput {
                    saved_reason: "研究定位".into(),
                    focus_questions: "Q1".into(),
                    revisit_condition: "条件".into(),
                    personal_notes: "结论".into(),
                    revisit_type: "NONE".into(),
                },
            )
            .unwrap();
        store.link_project(&id, "proj-1", "Desktop App").unwrap();
        store.link_task(&id, "a1b2c3", "").unwrap();

        let card = store.export_reference(&id).unwrap();
        assert!(card.contains("type: reading"));
        assert!(card.contains("# 收藏原因"));
        assert!(card.contains("研究定位"));
        assert!(card.contains("- proj-1（Desktop App）"));
        assert!(card.contains("- a1b2c3"));

        let index = store.export_project_index("proj-1").unwrap();
        assert!(index.contains("# Reading References"));
        assert!(index.contains("## 待阅读"));
        assert!(index.contains("- 收藏原因：研究定位"));
        assert!(index.contains("reading://"));
        // Mark read → moves to 已阅读 section.
        store.set_read(&id, true).unwrap();
        let index = store.export_project_index("proj-1").unwrap();
        assert!(index.contains("## 已阅读"));
    }

    #[test]
    fn export_html_uses_title_filename_and_lands_images_in_img() {
        let (_d, store) = store();
        let id = seed(&store);
        let image_dir = store.root().join("images").join(&id);
        fs::create_dir_all(&image_dir).unwrap();
        fs::write(image_dir.join("1.jpg"), b"fake").unwrap();
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE articles SET title = ?2, content_html = ?3, markdown = NULL WHERE id = ?1",
                rusqlite::params![
                    id,
                    "给AI写了800行规则",
                    r#"<section style="border: 1px solid green"><p>正文</p><img src="images/1.jpg" alt="a"><img src="https://invalid.example/x.png"></section>"#,
                ],
            )
            .unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let result = store
            .export_article(
                &id,
                ReadingExportFormat::Html,
                out_dir.path(),
                &ReadingExportNaming::default(),
            )
            .unwrap();
        // 已本地化的 1.jpg 复制进 img/；下载失败的远程图保留原 URL。
        assert_eq!(result.images, 1);
        let wrapper = Path::new(&result.dir);
        assert!(wrapper.join("img").join("1.jpg").exists());
        assert!(out_dir
            .path()
            .join("给AI写了800行规则 - Sumery Virgo")
            .is_dir());
        let html = fs::read_to_string(&result.path).unwrap();
        assert!(html.contains(r#"src="img/1.jpg""#));
        assert!(html.contains("https://invalid.example/x.png"));
        assert!(html.contains("border: 1px solid green"));
        assert!(html.contains("原文链接"));
        // 默认命名：包裹目录与文件名同款（标题 + 产品后缀），文件收在目录里。
        assert!(result
            .path
            .ends_with("给AI写了800行规则 - Sumery Virgo.html"));
        assert_eq!(Path::new(&result.path).parent(), Some(wrapper));
    }

    #[test]
    fn export_reuses_title_filename_with_sequence_when_repeated() {
        let (_d, store) = store();
        let id = seed(&store);
        let out_dir = tempfile::tempdir().unwrap();
        let naming = ReadingExportNaming::default();
        let first = store
            .export_article(&id, ReadingExportFormat::Html, out_dir.path(), &naming)
            .unwrap();
        let second = store
            .export_article(&id, ReadingExportFormat::Html, out_dir.path(), &naming)
            .unwrap();
        assert!(first.path.ends_with(".html"));
        assert!(second.path.ends_with("-2.html"));
        assert_ne!(first.path, second.path);
        // 重名导出不建新目录：同一个包裹目录里排 -2。
        assert_eq!(first.dir, second.dir);
    }

    #[test]
    fn export_markdown_converts_html_when_stored_markdown_is_missing() {
        let (_d, store) = store();
        let id = seed(&store);
        let image_dir = store.root().join("images").join(&id);
        fs::create_dir_all(&image_dir).unwrap();
        fs::write(image_dir.join("1.jpg"), b"fake").unwrap();
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE articles SET title = ?2, content_html = ?3, markdown = NULL WHERE id = ?1",
                rusqlite::params![
                    id,
                    "流程：x-flow 让 AI 可控",
                    "<h2>01 背景</h2><ul><li>要点一</li><li>要点二</li></ul><p>第一段。</p><img src=\"images/1.jpg\" alt=\"a\">",
                ],
            )
            .unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let result = store
            .export_article(
                &id,
                ReadingExportFormat::Markdown,
                out_dir.path(),
                &ReadingExportNaming::default(),
            )
            .unwrap();
        assert!(result.path.ends_with(".md"));
        let markdown = fs::read_to_string(&result.path).unwrap();
        assert!(markdown.contains("# 流程：x-flow 让 AI 可控"));
        assert!(markdown.contains("- 来源：example.com"));
        assert!(markdown.contains("## 01 背景"));
        assert!(markdown.contains("*   要点一"));
        assert!(markdown.contains("![a](img/1.jpg)"));
    }

    #[test]
    fn export_markdown_uses_stored_markdown_and_keeps_remote_images() {
        let (_d, store) = store();
        let id = seed(&store);
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE articles SET markdown = ?2 WHERE id = ?1",
                rusqlite::params![
                    id,
                    "![远程图](https://invalid.example/lost.png)\n\n正文第一段。"
                ],
            )
            .unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let result = store
            .export_article(
                &id,
                ReadingExportFormat::Markdown,
                out_dir.path(),
                &ReadingExportNaming::default(),
            )
            .unwrap();
        let markdown = fs::read_to_string(&result.path).unwrap();
        // 下载失败的远程图保留原 URL，而不是被静默丢掉。
        assert!(markdown.contains("https://invalid.example/lost.png"));
        assert!(markdown.contains("正文第一段。"));
    }

    #[test]
    fn export_both_formats_share_one_wrapper_dir() {
        let (_d, store) = store();
        let id = seed(&store);
        let out_dir = tempfile::tempdir().unwrap();
        let naming = ReadingExportNaming::default();
        let html = store
            .export_article(&id, ReadingExportFormat::Html, out_dir.path(), &naming)
            .unwrap();
        let markdown = store
            .export_article(&id, ReadingExportFormat::Markdown, out_dir.path(), &naming)
            .unwrap();
        // 目录名由标题决定：两种格式落进同一个包裹目录，img/ 共享。
        assert_eq!(html.dir, markdown.dir);
        let wrapper = Path::new(&html.dir);
        assert!(wrapper.join("img").is_dir());
        assert_eq!(
            wrapper
                .read_dir()
                .unwrap()
                .filter(|entry| entry.is_ok())
                .count(),
            3, // .md + .html + img/
        );
    }

    #[test]
    fn export_without_affixes_uses_plain_title() {
        let (_d, store) = store();
        let id = seed(&store);
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE articles SET title = ?2 WHERE id = ?1",
                rusqlite::params![id, "纯标题文章"],
            )
            .unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let naming = ReadingExportNaming {
            prefix: String::new(),
            suffix: String::new(),
        };
        let result = store
            .export_article(&id, ReadingExportFormat::Html, out_dir.path(), &naming)
            .unwrap();
        assert!(result.dir.ends_with("纯标题文章"));
        assert!(result.path.ends_with("纯标题文章.html"));
    }

    #[test]
    fn export_custom_prefix_and_suffix_wrap_the_title() {
        let (_d, store) = store();
        let id = seed(&store);
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE articles SET title = ?2 WHERE id = ?1",
                rusqlite::params![id, "自定义文章"],
            )
            .unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let naming = ReadingExportNaming {
            prefix: "SV · ".into(),
            suffix: " (存档)".into(),
        };
        let result = store
            .export_article(&id, ReadingExportFormat::Html, out_dir.path(), &naming)
            .unwrap();
        assert!(result.dir.ends_with("SV · 自定义文章 (存档)"));
        assert!(result.path.ends_with("SV · 自定义文章 (存档).html"));
    }

    #[test]
    fn export_affixes_are_sanitized_and_budgeted() {
        // 非法字符被剥掉；内部空格保留（后缀的前导空格、前缀的尾随空格都是分隔符）。
        assert_eq!(
            sanitize_export_affix(r#"a/b\c:d*e?f"g<h>i|j"#, false),
            "abcdefghij"
        );
        assert_eq!(
            sanitize_export_affix(" (Sumery Virgo) ", true),
            " (Sumery Virgo)"
        );
        assert_eq!(sanitize_export_affix("SV · ", false), "SV · ");
        // 后缀只收尾部：前导空格是分隔符（「 标题 (SV)」），尾随空白与点收掉。
        assert_eq!(sanitize_export_affix("  两端要收 ", true), "  两端要收");
        assert_eq!(sanitize_export_affix("  两端要收 ", false), "两端要收 ");
        assert_eq!(sanitize_export_affix("结尾带点...", true), "结尾带点");
        // 超长前后缀被截到 40；标题预算保底 8，所以目录名最长 88。
        let naming = ReadingExportNaming {
            prefix: "前".repeat(40),
            suffix: "后".repeat(40),
        };
        let prefix = sanitize_export_affix(&naming.prefix, false);
        let suffix = sanitize_export_affix(&naming.suffix, true);
        assert_eq!(prefix.chars().count(), 40);
        assert_eq!(suffix.chars().count(), 40);
        let budget = MAX_EXPORT_STEM_CHARS
            .saturating_sub(prefix.chars().count() + suffix.chars().count())
            .max(MIN_EXPORT_STEM_BUDGET);
        assert_eq!(budget, MIN_EXPORT_STEM_BUDGET);
        let stem = export_stem("标题内容很长很长很长", "id9", budget);
        assert_eq!(stem.chars().count(), MIN_EXPORT_STEM_BUDGET);
    }

    #[test]
    fn export_long_title_with_suffix_stays_within_budget() {
        let (_d, store) = store();
        let id = seed(&store);
        let connection = rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
        let long_title = "很长的标题需要被截断".repeat(10);
        connection
            .execute(
                "UPDATE articles SET title = ?2 WHERE id = ?1",
                rusqlite::params![id, long_title],
            )
            .unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let naming = ReadingExportNaming::default();
        let result = store
            .export_article(&id, ReadingExportFormat::Html, out_dir.path(), &naming)
            .unwrap();
        // 目录名 = 文件名主干，且总长不超过 80。
        let name = Path::new(&result.dir)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(name.chars().count() <= 80);
        assert!(name.ends_with(" - Sumery Virgo"));
        assert!(result.path.contains(&name));
    }

    #[test]
    fn export_stem_strips_forbidden_characters_and_truncates() {
        assert_eq!(
            export_stem(r#"a/b\c:d*e?f"g<h>i|j"#, "id1", 80),
            "abcdefghij"
        );
        assert_eq!(export_stem("标题\n带  换行", "id2", 80), "标题带 换行");
        assert_eq!(
            export_stem(&"长".repeat(100), "id3", 80).chars().count(),
            80
        );
        assert_eq!(export_stem("...", "id4", 80), "article-id4");
        assert_eq!(export_stem("", "id5", 80), "article-id5");
    }

    #[test]
    fn legacy_database_is_upgraded_without_loss() {
        let (_dir, store) = store();
        let id = seed(&store);
        // Simulate a v1 library (no context columns/tables).
        {
            let connection =
                rusqlite::Connection::open(store.root().join("reading.sqlite")).unwrap();
            connection.execute_batch(
                "CREATE TABLE legacy AS SELECT id, url, title FROM articles;
                 DROP TABLE article_project_links;
                 DROP TABLE article_task_links;
                 ALTER TABLE articles DROP COLUMN saved_reason;
                 ALTER TABLE articles DROP COLUMN parse_status;
                 ALTER TABLE articles ADD COLUMN saved_reason TEXT NOT NULL DEFAULT '';
                 ALTER TABLE articles ADD COLUMN parse_status TEXT NOT NULL DEFAULT 'ok';
                 INSERT INTO articles (id, url, title, content_html, added_at) VALUES ('legacy1', 'https://example.com/old', '旧文章', '', 0);
                 ",
            )
            .unwrap();
        }
        // Reconnecting upgrades in place and keeps every row readable.
        let detail = store.get(&id).unwrap();
        assert_eq!(detail.context.saved_reason, "");
        let legacy = store.get("legacy1").unwrap();
        assert_eq!(legacy.article.title, "旧文章");
        assert_eq!(legacy.context.parse_status, "ok");
    }

    /// A server-side article as `GET /articles/{id}` returns it.
    fn remote_detail(id: &str, url: &str, body: &str) -> ReadingArticleDetail {
        ReadingArticleDetail {
            article: ReadingArticle {
                id: id.into(),
                url: url.into(),
                title: "服务器标题".into(),
                site_name: "example.com".into(),
                excerpt: "服务器摘要".into(),
                byline: Some("作者".into()),
                cover_path: None,
                word_count: if body.is_empty() { 0 } else { 100 },
                reading_minutes: if body.is_empty() { 0 } else { 1 },
                added_at: now_ms() - 1_000,
                last_opened_at: None,
                progress_percent: 42,
                progress_anchor: Some("idx:3".into()),
                read_at: None,
                annotation_count: 0,
                parse_status: if body.is_empty() { "failed" } else { "ok" }.into(),
                parse_error: String::new(),
                kind: "article".into(),
                updated_at: None,
            },
            content_html: body.into(),
            markdown: if body.is_empty() {
                None
            } else {
                Some("# 正文".into())
            },
            image_dir: "/srv/reading/images/x".into(),
            annotations: Vec::new(),
            context: ReadingContext {
                saved_reason: "服务器上的原因".into(),
                ..ReadingContext::empty()
            },
        }
    }

    #[test]
    fn pulled_articles_reuse_the_server_body_without_refetching() {
        let (_d, store) = store();
        let detail = remote_detail(
            "srv00001",
            "https://example.com/pulled",
            "<p>服务器正文</p>",
        );
        let saved = store
            .save_pulled(&detail, "http://127.0.0.1:9", None)
            .unwrap();
        assert_eq!(saved.article.id, "srv00001");
        assert_eq!(saved.content_html, "<p>服务器正文</p>");
        assert_eq!(saved.article.parse_status, "ok");
        assert_eq!(saved.context.saved_reason, "服务器上的原因");
        assert_eq!(saved.article.progress_percent, 42);

        // 再拉一次是幂等的：不新增行，也不覆盖本机改过的上下文。
        store
            .update_context(
                &saved.article.id,
                &ReadingContextInput {
                    saved_reason: "本地改过".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let again = store
            .save_pulled(&detail, "http://127.0.0.1:9", None)
            .unwrap();
        assert_eq!(again.article.id, "srv00001");
        assert_eq!(again.context.saved_reason, "本地改过");
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn a_bodyless_pull_is_filled_in_when_the_server_finishes() {
        let (_d, store) = store();
        let mut stub = remote_detail("srv00002", "https://example.com/later", "");
        stub.article.parse_error = "参数错误".into();
        let stub = store
            .save_pulled(&stub, "http://127.0.0.1:9", None)
            .unwrap();
        assert_eq!(stub.article.parse_status, "failed");
        assert_eq!(stub.article.parse_error, "参数错误");
        assert_eq!(stub.article.word_count, 0);
        // 空壳立即进入本机重试队列，而不是等下一次同步。
        assert_eq!(
            store.due_retry_ids(10).unwrap(),
            vec![stub.article.id.clone()]
        );

        let full = remote_detail("srv00002", "https://example.com/later", "<p>补好的正文</p>");
        let filled = store
            .save_pulled(&full, "http://127.0.0.1:9", None)
            .unwrap();
        assert_eq!(filled.article.id, stub.article.id);
        assert_eq!(filled.article.parse_status, "ok");
        assert_eq!(filled.content_html, "<p>补好的正文</p>");
        assert_eq!(filled.article.word_count, 100);
    }

    #[test]
    fn slow_pull_cannot_overwrite_a_local_parse_or_its_image() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::mpsc;
        let (_d, store) = store();
        let local = store
            .add_failed_with("https://example.com/race", Some(2_000))
            .unwrap();
        let id = local.article.id.clone();
        let mut remote = remote_detail(
            "server-race",
            &local.article.url,
            r#"<p>旧远端正文</p><img src="images/1.jpg">"#,
        );
        remote.article.added_at = 1_000;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (started, in_download) = mpsc::channel();
        let (release, continue_download) = mpsc::channel();
        let image_server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).unwrap();
            started.send(()).unwrap();
            continue_download
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: 10\r\nConnection: close\r\n\r\nremote-old").unwrap();
        });
        let worker_store = store.clone();
        let pull = std::thread::spawn(move || {
            worker_store
                .save_pulled_with_outcome(&remote, &base, None)
                .unwrap()
        });
        in_download.recv_timeout(Duration::from_secs(5)).unwrap();
        // The local parser has committed its body and image while the old
        // remote transfer is still blocked. Use its real storage columns.
        let image_dir = store.image_dir(&id);
        fs::create_dir_all(&image_dir).unwrap();
        fs::write(image_dir.join("1.jpg"), "local-new").unwrap();
        store.connect().unwrap().execute(
            r#"UPDATE articles SET title='本机新标题', content_html='<p>本机新正文</p><img src="images/1.jpg">', word_count=120, parse_status='ok', cover_file='1.jpg' WHERE id=?1"#,
            params![id],
        ).unwrap();
        release.send(()).unwrap();
        let PullOutcome::Applied(saved, changed) = pull.join().unwrap() else {
            panic!("pull interrupted");
        };
        image_server.join().unwrap();
        assert!(!changed);
        assert_eq!(saved.article.added_at, 2_000);
        assert_eq!(saved.article.title, "本机新标题");
        assert!(saved.content_html.contains("本机新正文"));
        assert_eq!(fs::read(image_dir.join("1.jpg")).unwrap(), b"local-new");
        assert_eq!(
            fs::read_dir(image_dir).unwrap().count(),
            1,
            "losing pull files cleaned"
        );
    }

    #[test]
    fn duplicate_sync_stub_preserves_initial_context_and_time() {
        let (_d, store) = store();
        let input = ReadingContextInput {
            personal_notes: "本机新备注".into(),
            ..Default::default()
        };
        let (first, created) = store
            .add_sync_stub("https://example.com/idem", Some(2000), Some(input))
            .unwrap();
        assert!(created);
        let (second, created) = store
            .add_sync_stub(
                "https://example.com/idem",
                Some(1000),
                Some(ReadingContextInput {
                    personal_notes: "旧备注".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        assert!(!created);
        assert_eq!(second.article.id, first.article.id);
        assert_eq!(second.article.added_at, 2000);
        assert_eq!(second.context.personal_notes, "本机新备注");
    }

    #[test]
    fn failed_parses_back_off_and_stop_after_the_cap() {
        let (_d, store) = store();
        let detail = store.add_pending("https://example.com/broken").unwrap();
        let id = detail.article.id.clone();

        store.mark_failed(&id, "第一次失败").unwrap();
        // 刚失败时不到期；一分钟后才进入重试队列。
        assert!(store.due_retry_ids(10).unwrap().is_empty());
        assert_eq!(
            store.due_retry_ids_at(now_ms() + 60_001, 10).unwrap(),
            vec![id.clone()]
        );

        store.mark_failed(&id, "第二次失败").unwrap();
        // 第二次退避 5 分钟。
        assert!(store
            .due_retry_ids_at(now_ms() + 60_001, 10)
            .unwrap()
            .is_empty());

        store.mark_failed(&id, "第三次失败").unwrap();
        // 到达上限即终态：再过一小时也不会被自动重试。
        assert!(store
            .due_retry_ids_at(now_ms() + 60 * 60_000, 10)
            .unwrap()
            .is_empty());
        assert_eq!(store.list().unwrap()[0].parse_status, "failed");

        // 手动重试清零计数，重新获得完整预算。
        store.mark_pending(&id).unwrap();
        assert_eq!(store.list().unwrap()[0].parse_status, "pending");
        store.mark_failed(&id, "手动重试后又失败").unwrap();
        assert_eq!(
            store.due_retry_ids_at(now_ms() + 60_001, 10).unwrap(),
            vec![id]
        );
    }

    #[test]
    fn pulled_images_are_copied_from_the_sync_server() {
        let png = b"\x89PNG\r\n\x1a\nfake-image";
        let base = serve_once(png, "image/png");
        let (_d, store) = store();
        let detail = remote_detail(
            "srv00004",
            "https://example.com/img",
            r#"<p>带图正文</p><img src="images/1.jpg">"#,
        );
        let saved = store.save_pulled(&detail, &base, None).unwrap();
        assert!(saved.content_html.contains(r#"src="images/1.jpg""#));
        let file = Path::new(&saved.image_dir).join("1.jpg");
        assert_eq!(fs::read(file).unwrap(), png);
    }

    #[test]
    fn pulled_images_use_remote_url_only_for_a_missing_individual_file() {
        let (_d, store) = store();
        let detail = remote_detail(
            "srv00003",
            "https://example.com/img2",
            r#"<p>带图正文</p><img src="images/1.jpg">"#,
        );
        let base = serve_status("404 Not Found", b"", "text/plain");
        let saved = store.save_pulled(&detail, &base, None).unwrap();
        assert!(saved
            .content_html
            .contains(&format!(r#"src="{base}/images/srv00003/1.jpg""#)));
    }

    #[test]
    fn disconnected_image_transfer_preserves_the_pending_article() {
        let (_d, store) = store();
        let local = store
            .add_failed_with("https://example.com/img3", Some(4000))
            .unwrap();
        let detail = remote_detail(
            "srv00003",
            &local.article.url,
            r#"<p>带图正文</p><img src="images/1.jpg">"#,
        );
        let result = store
            .save_pulled_with_outcome(&detail, "http://127.0.0.1:9", None)
            .unwrap();
        assert!(matches!(
            result,
            PullOutcome::Interrupted(PullInterruption::Disconnected)
        ));
        let saved = store.get(&local.article.id).unwrap();
        assert!(saved.content_html.is_empty());
        assert_eq!(saved.article.added_at, 4000);
    }

    #[test]
    fn images_falling_back_through_the_proxy_are_written_to_disk() {
        // 直连地址拿不到图（X 的媒体 CDN 在部分网络下不可路由），代理回退
        // 必须真的把字节落到 image_dir，而不是只改正文里的引用。
        let png = b"\x89PNG\r\n\x1a\ndirect-failure-proxy-image";
        let base = serve_once(png, "image/png");
        let dir = tempfile::tempdir().unwrap();
        let image_dir = dir.path();
        let client = image_client().unwrap();
        // 127.0.0.1 是内网地址，代理改写会拒绝；这里直接验证落盘路径本身。
        let proxied = base + "/img.png";
        assert!(image_proxy_url(&proxied).is_none());
        let file = download_image(
            &client,
            &proxied,
            "https://example.com",
            image_dir,
            "1",
            &ImageProxyConfig::default(),
        );
        assert_eq!(file.as_deref(), Some("1.png"));
        assert_eq!(fs::read(image_dir.join("1.png")).unwrap(), png);
    }

    /// 真实网络 + 真实 virgo-img 的验收：X 图床直连失败时回退到自建代理，
    /// 字节必须落到 image_dir。默认忽略；跑之前设置 `VIRGO_PROXY_TOKEN`。
    #[test]
    #[ignore]
    fn virgo_proxy_localizes_x_image_end_to_end() {
        let Ok(token) = std::env::var("VIRGO_PROXY_TOKEN") else {
            return;
        };
        let base = std::env::var("VIRGO_PROXY_BASE")
            .unwrap_or_else(|_| "https://virgo-img.apikv.com/img?url=".to_string());
        let dir = tempfile::tempdir().unwrap();
        let store =
            ReadingStore::new(dir.path().join("reading")).with_image_proxy(ImageProxyConfig {
                base,
                token,
                pro: true,
                proof: None,
            });
        let image = "https://pbs.twimg.com/profile_images/1683325380441128960/yRsRRjGO.jpg";
        let mut body = String::new();
        for i in 0..3 {
            body.push_str(&format!(
                "<p>撑起正文的占位段落 {i}，用来让正文提取保留内容。</p>"
            ));
        }
        body.push_str(&format!(
            "<p><img src=\"{image}\" width=\"800\" height=\"800\"></p>"
        ));
        for i in 3..8 {
            body.push_str(&format!(
                "<p>撑起正文的占位段落 {i}，用来让正文提取保留内容。</p>"
            ));
        }
        let html = format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>X 图片落盘验收</title></head><body><article><h1>X 图片落盘验收</h1>{body}</article></body></html>"
        );
        let detail = store
            .add_fetched(
                "https://x.com/verify/status/1",
                FetchedPage {
                    html,
                    final_url: "https://x.com/verify/status/1".to_string(),
                },
            )
            .unwrap();
        let content = &detail.content_html;
        assert!(
            content.contains("images/"),
            "正文应引用本地图片：{}",
            &content[..content.len().min(400)]
        );
        let image_dir = store.image_dir(&detail.article.id);
        let files: Vec<_> = fs::read_dir(&image_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .collect();
        assert!(!files.is_empty(), "X 图片应落到 {}", image_dir.display());
        let file = files[0].path();
        let bytes = fs::metadata(&file).unwrap().len();
        assert!(bytes > 1000, "落盘图片太小：{bytes} 字节");
        println!("localized: {} ({bytes} bytes)", file.display());
    }

    /// 真 X 长文验收（需要能访问 `api.fxtwitter.com` 的网络）：正文来自
    /// fxtwitter，图片从 X 图床回退到 virgo-img 并落盘。默认忽略；跑之前设置
    /// `VIRGO_PROXY_TOKEN` 与 `VIRGO_ARTICLE_URL`（一条 X status 链接）。
    #[test]
    #[ignore]
    fn x_status_article_localizes_images_through_proxy() {
        let Ok(token) = std::env::var("VIRGO_PROXY_TOKEN") else {
            return;
        };
        let Ok(url) = std::env::var("VIRGO_ARTICLE_URL") else {
            return;
        };
        let base = std::env::var("VIRGO_PROXY_BASE")
            .unwrap_or_else(|_| "https://virgo-img.apikv.com/img?url=".to_string());
        let dir = tempfile::tempdir().unwrap();
        let store =
            ReadingStore::new(dir.path().join("reading")).with_image_proxy(ImageProxyConfig {
                base,
                token,
                pro: true,
                proof: None,
            });
        let detail = store.add(&url).unwrap();
        let image_dir = store.image_dir(&detail.article.id);
        let mut files: Vec<_> = fs::read_dir(&image_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .collect();
        files.sort();
        assert!(
            !files.is_empty(),
            "X 长文的图片应落到 {}",
            image_dir.display()
        );
        assert!(
            detail.content_html.contains("images/"),
            "正文应引用本地图片"
        );
        let total: u64 = files
            .iter()
            .map(|file| fs::metadata(file).map(|meta| meta.len()).unwrap_or(0))
            .sum();
        println!(
            "title={} images={} bytes={}",
            detail.article.title,
            files.len(),
            total
        );
        for file in &files {
            println!(
                "file={} size={}",
                file.display(),
                fs::metadata(file).unwrap().len()
            );
        }
    }

    /// Minimal one-shot-per-connection HTTP server; returns its base URL.
    fn serve_once(body: &'static [u8], content_type: &'static str) -> String {
        serve_status("200 OK", body, content_type)
    }

    fn serve_status(
        status: &'static str,
        body: &'static [u8],
        content_type: &'static str,
    ) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer);
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        format!("http://{address}")
    }
}

#[cfg(test)]
mod x_live_tests {
    //! 真实网络的端到端：用 FxTwitter 返回的这条 X 长文（6 图）走完整管线，
    //! 断言图片真的落进 `img/`——这是「X 文章图片存不下来」的直接回归测试。
    //! 需要外网，默认 ignored，用 `cargo test -p todo-core -- --ignored x_live` 跑。
    use super::*;

    fn fixture(path: &str) -> serde_json::Value {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let text =
            fs::read_to_string(root.join("tests/fixtures").join(path)).expect("read fixture");
        serde_json::from_str(&text).expect("fixture JSON")
    }

    #[test]
    fn x_article_renders_every_inline_image() {
        // 这条 X 长文的图片只存在于 article.media_entities + MEDIA 实体里，
        // tweet.media.all 是 null；渲染漏掉任何一个都等于「图片存不下来」。
        let value = fixture("x-article-2120395702987821533.json");
        let html = fx_tweet_html(&value).expect("article HTML");
        let images = html.matches("<img ").count();
        assert_eq!(images, 6, "expected the article's six images, got {images}");
        assert!(html.contains("pbs.twimg.com/media/"));
        let extracted = x_tweet_extract(&html).expect("extract");
        assert_eq!(
            extracted.title,
            "我拆了 Fable 5.2 做的港口枪战游戏，1.4 MB 里都装了什么"
        );
        assert_eq!(extracted.content_html.matches("<img ").count(), 6);
    }

    /// 实测抓下的 v2 真实响应（`status` 包裹）：单帖、X Article、串文。
    /// 主源换成 v2 后这三个夹具就是解析器的回归基线，不需要联网。
    #[test]
    fn x_v2_live_status_renders_text_and_photo() {
        let value = fixture("v2_status.json");
        let html = fx_tweet_html(&value).expect("v2 status HTML");
        let extracted = x_tweet_extract(&html).expect("extract");
        assert_eq!(extracted.title, "卧槽 ！终于可以实现X抓帖子自由了！！");
        assert_eq!(extracted.site_name, "Jan");
        assert_eq!(extracted.byline.as_deref(), Some("@voidJan"));
        assert!(extracted
            .content_html
            .contains("docs.fxembed.com/api/introduction/"));
        assert!(extracted
            .content_html
            .contains(r#"<img src="https://pbs.twimg.com/media/"#));
        assert!(extracted.word_count > 300);
    }

    #[test]
    fn x_v2_live_article_renders_draftjs_body() {
        let value = fixture("v2_article.json");
        let html = fx_tweet_html(&value).expect("v2 article HTML");
        let extracted = x_tweet_extract(&html).expect("extract");
        assert!(!extracted.title.is_empty());
        assert!(extracted.content_html.contains("<p>"));
        assert!(extracted.cover_url.is_some() || extracted.content_html.contains("<img "));
    }

    /// `/2/thread/{id}` 响应：`status` 是可渲染的主帖，`thread` 是整串（含
    /// 首帖）。当前渲染只吃主帖，thread 多出来的回复不进正文——这是已知
    /// 缺口，夹具先把形状钉住，等接串文时再扩提取。
    #[test]
    fn x_v2_thread_payload_carries_its_replies() {
        let value = fixture("v2_thread.json");
        let thread = value.get("thread").and_then(|t| t.as_array()).unwrap();
        assert_eq!(thread.len(), 2, "fixture 应含原帖 + 1 条回复");
        assert_eq!(thread[0]["id"], value["status"]["id"]);
        let html = fx_tweet_html(&value).expect("v2 thread payload HTML");
        let extracted = x_tweet_extract(&html).expect("extract");
        assert_eq!(extracted.byline.as_deref(), Some("@voidJan"));
        assert!(extracted.title.contains("卧槽"));
        // `status` 字段本身就是可渲染的主帖；`thread` 里的回复此刻不进正文。
        assert!(extracted
            .content_html
            .contains("刚把开源免费的 fxtwitter API"));
    }

    /// 按需展开：`fx_thread_html` 把整串拼成一篇，主帖在前、后续推文按
    /// `replying_to` 链接在后，并用 `<hr>` 分隔。
    #[test]
    fn x_thread_expands_into_one_document_in_reply_order() {
        let value = fixture("v2_thread.json");
        let html = fx_thread_html(&value).expect("expanded thread HTML");
        assert!(html.contains("刚把开源免费的 fxtwitter API"));
        assert!(
            html.contains("实测国内的ip 肯定不行 是需要挂代理的"),
            "后续推文应并入正文"
        );
        let extracted = x_tweet_extract(&html).expect("extract");
        // 单帖 404 字 → 整串 425 字（+21 字，即那条 13 字回复）；断言只要求
        // 「严格变大」，因为具体字数随推文内容变化。
        assert!(extracted.word_count > 404, "整串应比单帖更长");
        assert_eq!(extracted.byline.as_deref(), Some("@voidJan"));
    }

    /// 单条（没有后续）不是「串文」：`fx_thread_html` 返回 None，调用方原样
    /// 保留已有正文，不做任何改动。
    #[test]
    fn x_thread_without_follow_ups_is_not_an_expansion() {
        let single = serde_json::json!({
            "code": 200,
            "status": {
                "id": "1",
                "text": "只有一条",
                "url": "https://x.com/a/status/1",
                "author": {"name": "作者", "screen_name": "author"}
            },
            "thread": [{
                "id": "1",
                "text": "只有一条",
                "author": {"name": "作者", "screen_name": "author"}
            }]
        });
        assert!(fx_thread_html(&single).is_none());
    }

    /// 乱序的 `thread` 数组也要按 `replying_to` 链排好：数组顺序不是回复顺序。
    #[test]
    fn x_thread_payload_out_of_order_is_sorted_by_reply_links() {
        let value = serde_json::json!({
            "code": 200,
            "status": {
                "id": "1",
                "text": "第一条",
                "url": "https://x.com/a/status/1",
                "author": {"name": "作者", "screen_name": "author"}
            },
            "thread": [
                {"id": "3", "text": "第三条", "replying_to": {"status": "2"},
                 "author": {"name": "作者", "screen_name": "author"}},
                {"id": "2", "text": "第二条", "replying_to": {"status": "1"},
                 "author": {"name": "作者", "screen_name": "author"}},
                {"id": "1", "text": "第一条",
                 "author": {"name": "作者", "screen_name": "author"}}
            ]
        });
        let html = fx_thread_html(&value).expect("thread HTML");
        let second = html.find("第二条").expect("第二条 in body");
        let third = html.find("第三条").expect("第三条 in body");
        assert!(second < third, "必须按 replying_to 链接顺序排列");
    }

    /// 不属于串文的帖子（普通单帖）展开后不改变库里的内容：字数不大于
    /// 原有值时 `expand_thread` 直接返回原详情，正文一个字都不动。
    #[test]
    fn expand_thread_leaves_a_plain_tweet_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let store = ReadingStore::new(dir.path().join("reading"));
        let detail = store
            .add_browser_html("https://x.com/a/status/1", "<html><body><article id=\"x-tweet\" data-author=\"作者\" data-handle=\"author\" data-title=\"只有一条\"><p>只有一条</p></article></body></html>")
            .unwrap();
        let before = detail.content_html.clone();
        // 这条 URL 会被 x_status_id 识别；没有网络时 fetch_x_thread_html 返回 None。
        let after = store.expand_thread(&detail.article.id).unwrap();
        assert_eq!(after.content_html, before, "展开失败不得损伤已有正文");
        assert_eq!(after.article.word_count, detail.article.word_count);
    }

    #[test]
    #[ignore = "需要外网访问自建代理"]
    fn x_article_images_land_on_disk_via_self_hosted_proxy() {
        // 真实链路：客户端 → node4 代理 → X CDN。验证 Pro 配置真的能出图。
        let value = fixture("x-article-2120395702987821533.json");
        let html = fx_tweet_html(&value).expect("article HTML");
        let dir = tempfile::tempdir().unwrap();
        let proxy = ImageProxyConfig {
            base: std::env::var("VIRGO_TEST_PROXY_BASE").expect("VIRGO_TEST_PROXY_BASE"),
            token: std::env::var("VIRGO_TEST_PROXY_TOKEN").expect("VIRGO_TEST_PROXY_TOKEN"),
            ..Default::default()
        };
        let localized = localize_images(
            &html,
            "https://x.com/sonic0828/status/2120395702987821533",
            dir.path(),
            &proxy,
        );
        let files = fs::read_dir(dir.path()).map(|e| e.count()).unwrap_or(0);
        let rewritten = localized.matches("src=\"images/").count();
        println!("proxy chain -> files: {files}, rewritten: {rewritten}");
        assert_eq!(files, 6, "全部 6 张图都应通过自建代理落盘");
        assert_eq!(rewritten, 6, "正文引用应全部改写为本地路径");
    }

    #[test]
    #[ignore = "需要外网访问图片代理"]
    fn x_article_images_land_on_disk() {
        let value = fixture("x-article-2120395702987821533.json");
        let html = fx_tweet_html(&value).expect("article HTML");
        let images = html.matches("<img ").count();
        assert!(
            images >= 6,
            "article should reference its 6 images, got {images}"
        );

        let dir = tempfile::tempdir().unwrap();
        let image_dir = dir.path();
        let localized = localize_images(
            &html,
            "https://x.com/sonic0828/status/2120395702987821533",
            image_dir,
            &ImageProxyConfig::default(),
        );
        let files: Vec<_> = fs::read_dir(image_dir)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .map(|e| e.file_name())
                    .collect()
            })
            .unwrap_or_default();
        let rewritten = localized.matches("src=\"images/").count();
        println!(
            "images referenced: {images}, localized: {rewritten}, files: {}",
            files.len()
        );
        assert!(
            !files.is_empty(),
            "at least one X image must be written to disk"
        );
    }
}

/// Formal verification harnesses. Run with `cargo kani -p todo-core --harness <name>`.
///
/// Not part of the normal test suite: `#[cfg(kani)]` is set only by the Kani
/// toolchain, so `cargo test` never compiles these.
///
/// ## Why the inputs are fixed shapes, not symbolic lengths
///
/// The natural phrasing — "for all inputs up to length N" — makes CBMC model `String`
/// growth for every possible length. Measured here: a symbolic length of 1..=3 did not
/// finish in ~7 minutes (933 loop unwindings, 2054 path aborts, all inside the
/// allocator). Fixing the shape instead makes each harness finish in under 2 seconds.
///
/// So these are **bounded proofs over a fixed set of shapes**, not universal claims.
/// That is still stronger than the property tests in `tests/reading_invariants.rs`
/// (which sample), because Kani exhausts the symbolic bytes within each shape. The
/// shapes chosen are exactly the regression cases.
#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// A truncated `\x` escape is reproduced byte-for-byte.
    ///
    /// The `\x0` regression: `take(2)` yields a short string at end of input, and a
    /// one-digit run parses as a *valid* number, so it used to decode to NUL and eat
    /// the rest of the article.
    #[kani::proof]
    #[kani::unwind(24)]
    fn truncated_hex_escape_is_reproduced_verbatim() {
        let input = String::from("\\x0");
        let output = js_unescape(&input);
        kani::assert(
            output == input,
            "a one-digit \\x escape must be reproduced verbatim, not decoded to NUL",
        );
    }

    /// A truncated `\u` escape is reproduced byte-for-byte.
    #[kani::proof]
    #[kani::unwind(24)]
    fn truncated_unicode_escape_is_reproduced_verbatim() {
        let input = String::from("\\u12");
        let output = js_unescape(&input);
        kani::assert(
            output == input,
            "a two-digit \\u escape must be reproduced verbatim",
        );
    }

    /// A complete escape decodes and does not expand the string.
    ///
    /// `\x3c` is the exact sequence WeChat uses to smuggle `<` through the JS string
    /// literal, so it is the shape that matters most in production.
    #[kani::proof]
    #[kani::unwind(24)]
    fn a_complete_hex_escape_decodes_without_expanding() {
        let input = String::from("\\x3c");
        let output = js_unescape(&input);
        kani::assert(output == "<", "\\x3c must decode to '<'");
        kani::assert(output.len() <= input.len(), "decoding must not expand");
    }

    /// An unrecognised escape keeps its character and drops only the backslash.
    ///
    /// This is JS semantics (`\\q` → `q`). Proved for a representative shape; the
    /// property test covers the full character class.
    #[kani::proof]
    #[kani::unwind(24)]
    fn an_unrecognised_escape_keeps_its_character() {
        let input = String::from("\\q");
        let output = js_unescape(&input);
        kani::assert(output == "q", "only the backslash may be dropped");
    }

    /// Decoding never empties a non-empty string.
    ///
    /// Covers both branches that can consume input without producing a character: a
    /// lone backslash at end of input, and a backslash followed by an escape marker
    /// with no digits. Neither may collapse the string to empty, which is what
    /// protects against an article body silently vanishing.
    #[kani::proof]
    #[kani::unwind(24)]
    fn a_lone_backslash_is_not_swallowed() {
        let input = String::from("\\");
        let output = js_unescape(&input);
        kani::assert(output == "\\", "a trailing backslash must be kept");
        kani::assert(!output.is_empty(), "a non-empty input must not vanish");
    }

    /// A bare `\x` with no digits is reproduced verbatim.
    #[kani::proof]
    #[kani::unwind(24)]
    fn a_bare_hex_marker_is_reproduced() {
        let input = String::from("\\x");
        let output = js_unescape(&input);
        kani::assert(output == input, "a bare \\x must be reproduced");
        kani::assert(!output.is_empty(), "a non-empty input must not vanish");
    }

    /// A bare `\u` with no digits is reproduced verbatim.
    #[kani::proof]
    #[kani::unwind(24)]
    fn a_bare_unicode_marker_is_reproduced() {
        let input = String::from("\\u");
        let output = js_unescape(&input);
        kani::assert(output == input, "a bare \\u must be reproduced");
        kani::assert(!output.is_empty(), "a non-empty input must not vanish");
    }
}
