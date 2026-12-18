use std::{io, path::PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error for {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("file is not valid UTF-8")]
    InvalidUtf8,
    #[error("git conflict marker found on line {line}; file is read-only")]
    ConflictMarker { line: usize },
    #[error("not a TODO.md task file: missing frontmatter with todo-spec: 1")]
    NotTaskFile,
    /// The desktop backend has no project open. Distinct from `NotTaskFile` so
    /// a fresh launch is never reported as a broken file.
    #[error("no project is open")]
    NoProject,
    #[error("unsupported todo-spec version {version}; upgrade required")]
    UnsupportedVersion { version: String },
    #[error("invalid frontmatter: {0}")]
    InvalidFrontmatter(String),
    #[error("task not found: {0}")]
    TaskNotFound(String),
    #[error("task has no stable ID; select it by index or assign an ID first")]
    MissingTaskId,
    #[error("column not found: {0}")]
    ColumnNotFound(String),
    #[error("invalid task ID `{0}`; expected at least 6 lowercase base36 characters")]
    InvalidTaskId(String),
    #[error("duplicate task ID: {0}")]
    DuplicateTaskId(String),
    #[error("edit ranges overlap")]
    OverlappingEdits,
    #[error("invalid edit range")]
    InvalidRange,
    #[error("optimistic lock failed: file changed since it was read; rebase required")]
    ConcurrentModification,
    #[error(
        "write validation failed: changed lines {actual:?} exceeded expected lines {expected:?}"
    )]
    UnexpectedLineChanges {
        expected: Vec<usize>,
        actual: Vec<usize>,
    },
    #[error("operation would create an invalid task line: {0}")]
    InvalidTaskLine(String),
    #[error("SQLite projection error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("timed out after {timeout_ms}ms waiting for advisory lock {path}")]
    LockTimeout { path: PathBuf, timeout_ms: u64 },
    #[error("{path} already exists; use `todo init --adopt` to take over the existing list and backfill stable IDs (a restore point is created first)")]
    FileAlreadyExists { path: PathBuf },
    #[error("operating system random source failed: {0}")]
    RandomSource(String),
    #[error("invalid configuration {path}: {message}")]
    InvalidConfiguration { path: PathBuf, message: String },
    #[error("capture inbox {path} is corrupt: {message}")]
    InvalidCaptureFile { path: PathBuf, message: String },
    #[error("could not resolve the current user's home directory")]
    HomeDirectoryUnavailable,
    #[error("history version {0} not found")]
    HistoryVersionNotFound(u64),
    #[error("could not encode history entry: {0}")]
    HistoryEncode(String),
    #[error("invalid alignment response: {0}")]
    InvalidAlignment(String),
    #[error("invalid LLM configuration: {0}")]
    InvalidLlmConfiguration(String),
    /// A host sent a record that violates `docs/ai-feed-spec.md`; nothing was written.
    #[error("invalid ai-feed record: {0}")]
    InvalidAiFeed(String),
    #[error("ai feed store {path} is corrupt: {message}")]
    InvalidAiFile { path: PathBuf, message: String },
    #[error("ai session not found: {0}")]
    AiSessionNotFound(String),
    /// The record carries a params digest, so a blind ack is refused.
    #[error("此记录需要参数摘要确认；先用 `todo ai get` 查看最新参数，再用 --confirm-digest <摘要> 确认")]
    AiConfirmationRequired,
    /// The provided digest does not match the stored one: the params changed.
    #[error("参数摘要不匹配（期望 {0}）；记录参数已变化，旧审批失效，请查看最新参数后重新确认")]
    AiParamsChanged(String),
    #[error("阅读记录不存在: {0}")]
    ReadingArticleNotFound(String),
    #[error("{0}")]
    InvalidReadingUrl(String),
    #[error("抓取失败: {0}")]
    ReadingFetch(String),
    #[error("无法提取正文: {0}")]
    ReadingExtract(String),
    #[error("标记无效: {0}")]
    InvalidReadingAnnotation(String),
    #[error("{0}")]
    ReadingNote(String),
    #[error("工作空间不存在: {0}")]
    WorkspaceNotFound(String),
    #[error("注册项目不存在: {0}")]
    WorkspaceProjectNotFound(String),
    #[error("工作空间注册表无效: {0}")]
    WorkspaceInvalid(String),
    #[error("路径已被其他项目注册: {0}")]
    WorkspacePathAlreadyRegistered(String),
    #[error(
        "intelligence database schema v{stored} is newer than this build (v{current}): {path}"
    )]
    IntelligenceSchema {
        path: PathBuf,
        stored: i64,
        current: i64,
    },
    #[error("raw-write preview fingerprint changed for {path}; re-run the preview")]
    RawPreviewMismatch { path: PathBuf },
    #[error("raw-write verification failed for {path}; original content was restored")]
    RawWriteVerification { path: PathBuf },
    #[error("raw-write backup `{id}` was not found")]
    RawBackupMissing { id: String },
    #[error("知识文档不存在: {0}")]
    KnowledgeNotFound(String),
    #[error("知识文档只读: {0}")]
    KnowledgeReadOnly(String),
    #[error("知识文档超过 {limit} 字节上限")]
    KnowledgeTooLarge { limit: u64 },
    #[error("知识文档还原点不存在: {0}")]
    KnowledgeHistoryVersionNotFound(u64),
}

impl Error {
    pub(crate) fn history_encode(source: serde_json::Error) -> Self {
        Self::HistoryEncode(source.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn io_error(path: impl Into<PathBuf>, source: io::Error) -> Error {
    Error::Io {
        path: path.into(),
        source,
    }
}
