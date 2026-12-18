#![allow(clippy::large_unopt_stack_frames)]

mod hooks;

use todo_cli::serve;

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use todo_core::{
    atomic_write, generate_task_id, parse_file, set_priority_changes, AiListFilter, AiOutcome,
    AiPruneOutcome, AiRecord, AiState, AiStore, AiUpsert, Change, CompletionOutcome,
    CompletionPolicy, DiffKind, Error, History, InsertPosition, KnowledgeDocument,
    KnowledgeDocumentContent, KnowledgeFrontmatterEdit, KnowledgeHistoryEntry, KnowledgeSaveResult,
    KnowledgeScanReport, KnowledgeSearchHit, LlmSemanticReconciler, LockedWriter, PriorityScope,
    ReconcileOptions, ReconcileReport, Reconciler, TextDiff, TokenKind, WorkspaceStore,
    AI_FEED_SPEC, AI_PRUNE_DAYS,
};

/// Overrides the global `~/.todo/ai/sessions.json` path. Tests use it so they
/// never touch the developer's real store.
const AI_STORE_ENV: &str = "TODO_AI_STORE";

const TODO_TEMPLATE: &str = "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n  - {id: doing, name: Doing}\n  - {id: done, name: Done, type: done}\n---\n\n# Project tasks\n\n## Todo\n\n## Doing\n\n## Done\n";
const ARCHIVE_TEMPLATE: &str = "---\ntodo-spec: 1\ncolumns:\n  - {id: archived, name: Archived, type: done}\n---\n\n# Archived project tasks\n\n## Archived\n";

#[derive(Parser)]
#[command(
    name = "todo",
    version,
    about = "TODO.md canonical CLI",
    after_help = "Exit codes: 0 success; 1 general error; 2 usage error; 3 not initialized; 4 lock timeout; 5 optimistic conflict; 6 findings (lint issues or reconcile findings); 7 checks incomplete (a check could not run — unverified, not clean)"
)]
struct Cli {
    #[arg(long, global = true, default_value_t = 2000)]
    lock_timeout_ms: u64,
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum ProjectCommand {
    /// Adoption wizard: scan candidate documents, propose the contract and
    /// integrations. Without `--yes` this is a dry run.
    Adopt {
        /// Project root. Defaults to the current directory.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Apply the planned writes (with backups). Omit to preview only.
        #[arg(long)]
        yes: bool,
        /// Restore the files captured by the most recent adoption backup.
        #[arg(long, conflicts_with = "yes")]
        restore_last: bool,
    },
}

#[derive(Subcommand)]
enum ContractCommand {
    /// Validate `.virgo/project.yaml` against the project root (offline, deterministic).
    Check {
        /// Project root to check. Defaults to the current directory.
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// Install the managed agent-instructions block and the project memory skill.
    /// Without `--yes` this is a dry run: it previews the planned writes.
    Install {
        /// Project root. Defaults to the current directory.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Apply the planned writes. Omit to preview only.
        #[arg(long)]
        yes: bool,
    },
    /// Remove the managed agent-instructions block. User-owned content stays.
    Uninstall {
        /// Project root. Defaults to the current directory.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Apply the planned writes. Omit to preview only.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum KnowledgeCommand {
    /// Scan a registered project and refresh the knowledge index.
    Scan {
        /// Project ID or directory path.
        #[arg(long)]
        project: String,
    },
    /// List indexed documents, including tombstones.
    List {
        /// Project ID or directory path.
        #[arg(long)]
        project: String,
    },
    /// Full-text search over one project's documents.
    Search {
        /// Project ID or directory path.
        #[arg(long)]
        project: String,
        query: String,
    },
    /// Print one document's text and CAS token.
    Read {
        #[arg(long)]
        document: String,
    },
    /// Save one document with CAS. Provide --content or --frontmatter.
    Save {
        #[arg(long)]
        document: String,
        /// Hash returned by `knowledge read`; the save is refused when the file changed.
        #[arg(long)]
        base_hash: String,
        /// New whole-file content. `-` reads stdin.
        #[arg(long, conflicts_with = "frontmatter")]
        content: Option<PathBuf>,
        /// Edit known scalar frontmatter keys instead, as key=value. Repeatable.
        #[arg(long = "frontmatter", conflicts_with = "content")]
        frontmatter: Vec<String>,
    },
    /// Print restore points for one document.
    History {
        #[arg(long)]
        document: String,
    },
    /// Show the left/right diff between the current file and one restore point.
    Diff {
        #[arg(long)]
        document: String,
        #[arg(long)]
        version: u64,
    },
    /// Restore a version. Prints the diff and does nothing without --yes.
    Restore {
        #[arg(long)]
        document: String,
        #[arg(long)]
        version: u64,
        #[arg(long)]
        base_hash: String,
        #[arg(long)]
        yes: bool,
    },
    /// Confirm (or override) a document's logical type.
    Confirm {
        #[arg(long)]
        document: String,
        #[arg(long = "type")]
        logical_type: String,
    },
}

#[derive(Subcommand)]
enum Command {
    Init {
        #[arg(long)]
        adopt: bool,
    },
    /// Read or update the project's completion policy.
    Policy {
        #[arg(value_enum)]
        policy: Option<PolicyValue>,
    },
    List {
        #[arg(long)]
        column: Option<String>,
        #[arg(long)]
        all: bool,
    },
    Add {
        body: String,
        #[arg(long)]
        column: Option<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        due: Option<String>,
        #[arg(long)]
        priority: Option<u8>,
    },
    Done {
        id: String,
        #[arg(long)]
        note: Option<String>,
        /// Record the suggested commit range when it is available.
        #[arg(long)]
        evidence: bool,
    },
    Undone {
        id: String,
    },
    /// Set one task priority: 1 最高 / 2 高 / 3 中 / 4 低.
    Priority {
        id: String,
        value: Option<u8>,
        #[arg(long, conflicts_with = "value")]
        clear: bool,
        /// Apply the same priority to the task and all descendants.
        #[arg(long)]
        subtree: bool,
    },
    /// Record partial completion: `todo progress <id> 60 --note "…"`; `--clear` removes it.
    Progress {
        id: String,
        /// Percent complete, 1-99. Omit when using --clear.
        percent: Option<u8>,
        /// Remove the partial-completion marker.
        #[arg(long, conflicts_with = "percent")]
        clear: bool,
        #[arg(long)]
        note: Option<String>,
    },
    /// Record that an attempt failed, without moving the task backwards.
    Fail {
        id: String,
        #[arg(long)]
        note: Option<String>,
    },
    /// Write or clear the `↳` note line under a task.
    Note {
        id: String,
        text: Option<String>,
        #[arg(long)]
        clear: bool,
    },
    Evidence {
        id: String,
        #[arg(long)]
        from: String,
        #[arg(long, default_value = "HEAD")]
        to: String,
    },
    Next,
    Lint,
    /// Move completed top-level task subtrees to TODO.archive.md.
    Archive,
    Reconcile {
        #[arg(long)]
        apply: bool,
        /// Run the configured Anthropic or OpenAI semantic layer.
        #[arg(long, conflicts_with = "no_semantic")]
        semantic: bool,
        /// Backward-compatible explicit structural-only mode.
        #[arg(long, hide = true)]
        no_semantic: bool,
    },
    Hooks {
        #[command(subcommand)]
        command: HooksCommand,
    },
    /// Agent session state published by a host (contract: docs/ai-feed-spec.md).
    /// Stored globally under ~/.todo/ai/, never in TODO.md.
    Ai {
        #[command(subcommand)]
        command: AiCommand,
    },
    /// Knowledge documents in the global workspace store: scan, read, edit, restore.
    Knowledge {
        #[command(subcommand)]
        command: KnowledgeCommand,
    },
    /// Run and inspect Project Intelligence audits (shared AuditContext).
    Audit {
        /// Project root. Defaults to the current directory.
        #[arg(long, global = true)]
        root: Option<PathBuf>,
        /// Force a full audit.
        #[arg(long, conflicts_with = "incremental")]
        full: bool,
        /// Request incremental scope (1G currently executes a full-equivalent audit).
        #[arg(long)]
        incremental: bool,
        #[command(subcommand)]
        command: Option<AuditCommand>,
    },
    /// List restore points recorded before each write.
    History {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Delete all but the newest N restore points.
        #[arg(long)]
        prune_to: Option<usize>,
    },
    /// Show the left/right diff between a restore point and the current file.
    Diff {
        version: u64,
    },
    /// Restore a previous version. Prints the diff and does nothing without --yes.
    Restore {
        version: u64,
        #[arg(long)]
        yes: bool,
    },
    /// Find untracked work across the repository. Reports only unless --import.
    Scan {
        /// Restrict to loose checkboxes in other Markdown files.
        #[arg(long)]
        markdown_only: bool,
        /// Restrict to TODO/FIXME/HACK/XXX markers in source comments.
        #[arg(long)]
        comments_only: bool,
        /// Show the diff of importing the findings as tasks.
        #[arg(long)]
        import: bool,
        /// Column that imported tasks land in.
        #[arg(long, default_value = "todo")]
        column: String,
        /// Apply the import. Without it, --import only previews.
        #[arg(long)]
        yes: bool,
    },
    /// Print the repository-alignment prompt for an agent to run.
    Align {
        /// Validate an agent's reply instead of printing the prompt.
        /// Pass a file path, or `-` to read stdin.
        #[arg(long)]
        review: Option<String>,
    },
    /// Project adoption (scan documents, propose the contract).
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Project Contract operations (`.virgo/project.yaml`).
    Contract {
        #[command(subcommand)]
        command: ContractCommand,
    },
    /// Development sessions: the cross-day context recovery records.
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// Validate session/document hygiene (offline, deterministic).
    Docs {
        #[command(subcommand)]
        command: DocsCommand,
    },
    /// Serve the HTTP API, and optionally the Web UI, for this project.
    Serve {
        #[arg(long, default_value_t = 3017)]
        port: u16,
        /// Interface to bind. Loopback by default: a task file is repository
        /// working state, and exposing it on every interface should be deliberate.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Refuse every mutating endpoint. Intended for mobile clients.
        #[arg(long)]
        read_only: bool,
        /// Directory of built Web UI assets to serve at `/`.
        #[arg(long)]
        web_root: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum AuditCommand {
    /// List persisted audit runs.
    History {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Show one audit run, its rule states, and findings.
    Show { run_id: String },
    /// Print the built-in ruleset.
    Rules,
    /// Print a review prompt for the latest (or given) audit run.
    Prompt {
        #[arg(long)]
        run: Option<String>,
    },
    /// Validate an external review file against a run. Never writes findings.
    Review {
        file: PathBuf,
        #[arg(long)]
        run: Option<String>,
    },
    /// Garbage-collect unreferenced snapshots.
    Gc {
        #[arg(long, default_value_t = 50)]
        keep: u32,
        #[arg(long, default_value_t = 90)]
        days: i64,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PolicyValue {
    Normal,
    Strict,
}

impl From<PolicyValue> for CompletionPolicy {
    fn from(value: PolicyValue) -> Self {
        match value {
            PolicyValue::Normal => Self::Normal,
            PolicyValue::Strict => Self::Strict,
        }
    }
}

#[derive(Subcommand)]
enum SessionCommand {
    /// Begin a session. Refused while another session is active.
    Begin {
        /// Project root. Defaults to the current directory.
        #[arg(long)]
        root: Option<PathBuf>,
        /// What this session is trying to accomplish.
        #[arg(long)]
        goal: String,
    },
    /// Complete the active session and write the summary.
    Finish {
        #[arg(long)]
        root: Option<PathBuf>,
        /// Finished work, one item per flag occurrence.
        #[arg(long = "completed")]
        completed: Vec<String>,
        /// Architecture/behavior decisions taken, one per occurrence.
        #[arg(long = "decision")]
        decisions: Vec<String>,
        /// Validation evidence as `command|result|evidence`.
        #[arg(long = "validation")]
        validation: Vec<String>,
        /// Open problems left behind, one per occurrence.
        #[arg(long = "unresolved")]
        unresolved: Vec<String>,
        /// Explicit next steps, one per occurrence.
        #[arg(long)]
        next: Vec<String>,
        /// Task stable IDs this session worked on, one per occurrence.
        #[arg(long = "task")]
        task_ids: Vec<String>,
        /// Context the next session should load first.
        #[arg(long)]
        context: Option<String>,
    },
    /// Mark the active session interrupted so a new one can begin.
    Interrupt {
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// List sessions, newest first.
    List {
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// What the next session needs: latest summary and outstanding work.
    Resume {
        #[arg(long)]
        root: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum DocsCommand {
    /// Validate `.virgo/sessions/` hygiene. Errors exit 6 (CI can block).
    Validate {
        #[arg(long)]
        root: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum HooksCommand {
    Preview {
        #[arg(long, value_enum, default_value = "all")]
        agent: hooks::Agent,
        /// Print the full config file, which may contain API keys. Off by default.
        #[arg(long)]
        show_content: bool,
    },
    Install {
        #[arg(long, value_enum, default_value = "all")]
        agent: hooks::Agent,
        /// Print the full config file, which may contain API keys. Off by default.
        #[arg(long)]
        show_content: bool,
    },
    Uninstall {
        #[arg(long, value_enum, default_value = "all")]
        agent: hooks::Agent,
        /// Print the full config file, which may contain API keys. Off by default.
        #[arg(long)]
        show_content: bool,
    },
    Instructions {
        #[arg(long, value_enum, default_value = "all")]
        agent: hooks::Agent,
        #[arg(long)]
        write: bool,
        /// Print the full file body instead of a summary.
        #[arg(long)]
        show_content: bool,
    },
    /// Check whether the installed SessionStart command can find the todo CLI.
    Doctor,
    #[command(hide = true)]
    Context {
        #[arg(long, value_enum, default_value = "claude")]
        agent: hooks::Agent,
    },
}

#[derive(Subcommand)]
enum AiCommand {
    /// Publish one session's current state: a JSON record on stdin, or flags.
    Upsert {
        /// Read one JSON record (ai-feed-spec §1.1) from stdin.
        #[arg(
            long,
            conflicts_with_all = [
                "source", "session", "workspace", "state", "outcome", "title", "question",
                "reply", "reply_truncated", "changed_files", "changed_file_count", "open_url",
                "event_at", "action", "params",
            ]
        )]
        stdin: bool,
        /// Source identifier, e.g. `dsh`.
        #[arg(long, required_unless_present = "stdin")]
        source: Option<String>,
        /// Session ID, unique within the source.
        #[arg(long, required_unless_present = "stdin")]
        session: Option<String>,
        /// Absolute path of the session's working directory.
        #[arg(long, required_unless_present = "stdin")]
        workspace: Option<String>,
        /// running | waiting | unread | seen | failed | handled
        #[arg(long, required_unless_present = "stdin", value_parser = parse_ai_state)]
        state: Option<AiState>,
        /// completed | error | aborted | blocked | max-tokens | interrupted
        #[arg(long, value_parser = parse_ai_outcome)]
        outcome: Option<AiOutcome>,
        /// Session title.
        #[arg(long)]
        title: Option<String>,
        /// The latest human question.
        #[arg(long)]
        question: Option<String>,
        /// The closing reply to that question.
        #[arg(long)]
        reply: Option<String>,
        /// The reply was cut short by the source.
        #[arg(long)]
        reply_truncated: bool,
        /// A changed file, relative to the workspace. Repeatable.
        #[arg(long = "changed-file", value_name = "PATH")]
        changed_files: Vec<String>,
        /// Total changed files when more than the listed ones.
        #[arg(long)]
        changed_file_count: Option<u32>,
        /// http(s) link that opens the session in the host.
        #[arg(long)]
        open_url: Option<String>,
        /// Source-side event time, Unix epoch milliseconds. Defaults to now.
        #[arg(long)]
        event_at: Option<i64>,
        /// What the user is asked to approve; requires `--state waiting`.
        #[arg(long)]
        action: Option<String>,
        /// JSON object of the params to approve; digest is computed here.
        #[arg(long)]
        params: Option<String>,
    },
    /// List sessions in contract order. Hides handled and removed ones unless --all.
    List {
        /// Keep sessions whose workspace equals or lies under this path.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Keep only these states. Repeatable.
        #[arg(long, value_parser = parse_ai_state)]
        state: Vec<AiState>,
        /// Include handled and removed sessions.
        #[arg(long)]
        all: bool,
    },
    /// Show one session.
    Get { source: String, session: String },
    /// Mark one session as read in ToDo.
    Ack {
        source: String,
        session: String,
        /// Required for confirmation objects: the `params_digest` the user
        /// reviewed. Mismatching or missing digests are refused.
        #[arg(long = "confirm-digest")]
        confirm_digest: Option<String>,
    },
    /// Hide one session from `list`. The host may still update it.
    Remove { source: String, session: String },
    /// Link one session to a project task's stable ID.
    Link {
        source: String,
        session: String,
        task_id: String,
    },
    /// Delete handled or removed sessions older than N days.
    Prune {
        #[arg(long, default_value_t = AI_PRUNE_DAYS)]
        older_than: u64,
    },
}

fn parse_ai_state(value: &str) -> Result<AiState, String> {
    AiState::parse(value).ok_or_else(|| {
        format!(
            "unknown state `{value}`; expected one of {}",
            join_names(AiState::ALL.iter().map(|state| state.as_str()))
        )
    })
}

const AI_OUTCOMES: [AiOutcome; 6] = [
    AiOutcome::Completed,
    AiOutcome::Error,
    AiOutcome::Aborted,
    AiOutcome::Blocked,
    AiOutcome::MaxTokens,
    AiOutcome::Interrupted,
];

fn parse_ai_outcome(value: &str) -> Result<AiOutcome, String> {
    AiOutcome::parse(value).ok_or_else(|| {
        format!(
            "unknown outcome `{value}`; expected one of {}",
            join_names(AI_OUTCOMES.iter().map(|outcome| outcome.as_str()))
        )
    })
}

fn join_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    schema: &'static str,
    ok: bool,
    data: T,
}
#[derive(Serialize)]
struct Message {
    message: String,
}
#[derive(Serialize)]
struct PolicyData {
    policy: CompletionPolicy,
}
#[derive(Serialize, Clone)]
struct TaskView {
    id: Option<String>,
    body: String,
    completed: bool,
    column: Option<String>,
    indent_level: usize,
    parent_id: Option<String>,
    due: Option<String>,
    tags: Vec<String>,
    assignees: Vec<String>,
    priority: Option<u8>,
    order_key: Option<i64>,
    dependencies: Vec<String>,
    progress: Option<u8>,
    failed_on: Option<String>,
    note: Option<String>,
    line: usize,
}
#[derive(Serialize)]
struct ListData {
    tasks: Vec<TaskView>,
}
#[derive(Serialize)]
struct MutationData {
    task: TaskView,
}
#[derive(Serialize)]
struct NextData {
    task: Option<TaskView>,
}
#[derive(Serialize)]
struct ReconcileData {
    report: ReconcileReport,
    applied: usize,
    /// Findings that exist but have no safe automatic fix. Distinct from
    /// `report.checks_skipped`, which is about checks that never ran.
    findings_requiring_manual_action: usize,
}
#[derive(Serialize)]
struct LintData {
    issues: Vec<LintIssue>,
}
#[derive(Serialize)]
struct ArchiveData {
    archived: usize,
    path: String,
}
#[derive(Clone)]
struct ArchiveBlock {
    root_id: String,
    ids: Vec<String>,
    raw: String,
}
#[derive(Serialize)]
struct LintIssue {
    severity: &'static str,
    code: &'static str,
    line: Option<usize>,
    message: String,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            emit_error(&cli, &error);
            ExitCode::from(error_code(&error))
        }
    }
}

fn run(cli: &Cli) -> Result<u8, Error> {
    let path = PathBuf::from("TODO.md");
    match &cli.command {
        Command::Init { adopt } => init(cli, &path, *adopt),
        Command::Policy { policy: value } => policy(cli, &path, value.map(CompletionPolicy::from)),
        Command::List { column, all } => {
            let doc = load(&path)?;
            let mut tasks: Vec<_> = projected_views(&path, &doc)?
                .into_iter()
                .filter(|task| *all || (!task.completed && task.column.is_some()))
                .filter(|task| {
                    column
                        .as_ref()
                        .is_none_or(|column| task.column.as_ref() == Some(column))
                })
                .collect();
            tasks.sort_by_key(|task| task.line);
            emit(cli, "todo.list.v1", ListData { tasks }, |data| {
                if data.tasks.is_empty() {
                    // 用户在哪里迷路，就在哪里给路标（onboarding-spec §2.3）。
                    return format!("清单是空的（或没有未完成任务）。{NEXT_STEPS_HINT}");
                }
                data.tasks
                    .iter()
                    .map(human_task)
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(0)
        }
        Command::Add {
            body,
            column,
            tags,
            due,
            priority,
        } => add(cli, &path, body, column, tags, due, *priority),
        Command::Done { id, note, evidence } => {
            complete(cli, &path, id, note.as_deref(), *evidence)
        }
        Command::Undone { id } => toggle(cli, &path, id, false),
        Command::Priority {
            id,
            value,
            clear,
            subtree,
        } => priority(cli, &path, id, *value, *clear, *subtree),
        Command::Progress {
            id,
            percent,
            clear,
            note,
        } => progress(cli, &path, id, *percent, *clear, note.as_deref()),
        Command::Fail { id, note } => fail(cli, &path, id, note.as_deref()),
        Command::Note { id, text, clear } => set_note(cli, &path, id, text.as_deref(), *clear),
        Command::Evidence { id, from, to } => evidence(cli, &path, id, from, to),
        Command::Next => next(cli, &path),
        Command::Lint => lint(cli, &path),
        Command::Archive => archive(cli, &path),
        Command::Reconcile {
            apply,
            semantic,
            no_semantic,
        } => reconcile(cli, &path, *apply, *semantic && !*no_semantic, *no_semantic),
        Command::Hooks { command } => run_hooks(cli, command),
        // Global store: must work in any directory, TODO.md or not.
        Command::Ai { command } => run_ai(cli, command),
        Command::Knowledge { command } => run_knowledge(cli, command),
        Command::Audit {
            root,
            full,
            incremental,
            command,
        } => run_audit_cmd(
            cli,
            root.as_deref(),
            if *full {
                todo_core::AuditScope::Full
            } else {
                let _ = incremental;
                todo_core::AuditScope::Incremental
            },
            command.as_ref(),
        ),
        Command::History { limit, prune_to } => history_list(cli, &path, *limit, *prune_to),
        Command::Diff { version } => show_diff(cli, &path, *version),
        Command::Restore { version, yes } => restore(cli, &path, *version, *yes),
        Command::Scan {
            markdown_only,
            comments_only,
            import,
            column,
            yes,
        } => run_scan(
            cli,
            &path,
            *markdown_only,
            *comments_only,
            *import,
            column,
            *yes,
        ),
        Command::Align { review } => align(cli, &path, review.as_deref()),
        Command::Contract { command } => match command {
            ContractCommand::Check { root } => contract_check(cli, root.as_deref()),
            ContractCommand::Install { root, yes } => {
                contract_install(cli, root.as_deref(), *yes, false)
            }
            ContractCommand::Uninstall { root, yes } => {
                contract_install(cli, root.as_deref(), *yes, true)
            }
        },
        Command::Session { command } => match command {
            SessionCommand::Begin { root, goal } => {
                session_begin_cmd(cli, root.as_deref(), goal.as_str())
            }
            SessionCommand::Finish {
                root,
                completed,
                decisions,
                validation,
                unresolved,
                next,
                task_ids,
                context,
            } => session_finish_cmd(
                cli,
                root.as_deref(),
                completed,
                decisions,
                validation,
                unresolved,
                next,
                task_ids,
                context.as_deref(),
            ),
            SessionCommand::Interrupt { root } => session_interrupt_cmd(cli, root.as_deref()),
            SessionCommand::List { root } => session_list_cmd(cli, root.as_deref()),
            SessionCommand::Resume { root } => session_resume_cmd(cli, root.as_deref()),
        },
        Command::Docs { command } => match command {
            DocsCommand::Validate { root } => docs_validate_cmd(cli, root.as_deref()),
        },
        Command::Project { command } => match command {
            ProjectCommand::Adopt {
                root,
                yes,
                restore_last,
            } => project_adopt(cli, root.as_deref(), *yes, *restore_last),
        },
        Command::Serve {
            port,
            host,
            read_only,
            web_root,
        } => {
            let addr: std::net::SocketAddr = format!("{host}:{port}")
                .parse()
                .map_err(|_| Error::InvalidAlignment(format!("invalid host/port {host}:{port}")))?;
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|error| Error::InvalidAlignment(error.to_string()))?;
            runtime
                .block_on(serve::run(
                    PathBuf::from("."),
                    addr,
                    Duration::from_millis(cli.lock_timeout_ms),
                    *read_only,
                    web_root.clone(),
                ))
                .map_err(Error::InvalidAlignment)?;
            Ok(0)
        }
    }
}

fn align(cli: &Cli, path: &Path, review: Option<&str>) -> Result<u8, Error> {
    let Some(source) = review else {
        print!("{}", todo_core::ALIGNMENT_PROMPT);
        return Ok(0);
    };
    let raw = if source == "-" {
        use std::io::Read;
        let mut buffer = String::new();
        std::io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|error| Error::InvalidAlignment(error.to_string()))?;
        buffer
    } else {
        std::fs::read_to_string(source)
            .map_err(|error| Error::InvalidAlignment(format!("{source}: {error}")))?
    };
    let document = load(path)?;
    let result = todo_core::review_alignment(&document, &raw)?;
    // Rejections and gaps are findings in their own right: an agent that skipped
    // half the list has not aligned anything.
    let code = if !result.rejected.is_empty() || !result.missing.is_empty() {
        6
    } else {
        0
    };
    emit(cli, "todo.alignment.v1", result, |data| {
        let mut lines = Vec::new();
        for verdict in data.actionable() {
            lines.push(format!(
                "{:<16} {}  {}  [{}]",
                format!("{:?}", verdict.verdict).to_lowercase(),
                verdict.task_id,
                verdict.reason,
                verdict.citations.join(", ")
            ));
        }
        for rejected in &data.rejected {
            lines.push(format!(
                "REJECTED {} — {}",
                rejected.task_id, rejected.reason
            ));
        }
        if !data.missing.is_empty() {
            lines.push(format!(
                "NOT REVIEWED: {} task(s) got no verdict: {}",
                data.missing.len(),
                data.missing.join(", ")
            ));
        }
        if data.truncated {
            lines.push("the agent reported truncating its input; re-run for the rest".into());
        }
        lines.push(format!(
            "{} accepted, {} rejected, {} not reviewed — nothing was written",
            data.accepted.len(),
            data.rejected.len(),
            data.missing.len()
        ));
        lines.join("\n")
    });
    Ok(code)
}

#[derive(Serialize)]
struct ScanData {
    report: todo_core::ScanReport,
    diff: Option<todo_core::TextDiff>,
    applied: bool,
}

#[allow(clippy::too_many_arguments)]
fn run_scan(
    cli: &Cli,
    path: &Path,
    markdown_only: bool,
    comments_only: bool,
    import: bool,
    column: &str,
    yes: bool,
) -> Result<u8, Error> {
    let document = load(path)?;
    let options = todo_core::ScanOptions {
        markdown: !comments_only,
        comments: !markdown_only,
        task_file: path.to_path_buf(),
    };
    let root = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let report = todo_core::scan(root, &document, &options)?;

    if !import || report.is_empty() {
        emit(
            cli,
            "todo.scan.v1",
            ScanData {
                report,
                diff: None,
                applied: false,
            },
            scan_human,
        );
        return Ok(0);
    }

    let proposed = todo_core::import_text(&document, &report, column)?;
    let diff = todo_core::diff_lines(&document.source, &proposed);
    // An import can add hundreds of lines. It goes through the same confirm gate as
    // a restore: preview by default, write only when explicitly asked.
    if !yes {
        emit(
            cli,
            "todo.scan.v1",
            ScanData {
                report,
                diff: Some(diff),
                applied: false,
            },
            scan_human,
        );
        return Ok(0);
    }
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    writer.replace_all("scan-import", &proposed)?;
    emit(
        cli,
        "todo.scan.v1",
        ScanData {
            report,
            diff: Some(diff),
            applied: true,
        },
        scan_human,
    );
    Ok(0)
}

fn scan_human(data: &ScanData) -> String {
    let report = &data.report;
    if report.is_empty() {
        return format!(
            "no untracked work found ({} file(s) scanned, {} already tracked)",
            report.stats.files_scanned, report.stats.duplicates_filtered
        );
    }
    let mut lines = Vec::new();
    for item in &report.loose_checkboxes {
        lines.push(format!(
            "md      {}:{}  {}",
            item.path, item.line, item.text
        ));
    }
    for item in &report.code_comments {
        lines.push(format!(
            "{:<7} {}:{}  {}",
            item.marker.to_lowercase(),
            item.path,
            item.line,
            item.text
        ));
    }
    lines.push(format!(
        "{} candidate(s); {} file(s) scanned, {} skipped, {} already tracked",
        report.total(),
        report.stats.files_scanned,
        report.stats.files_skipped,
        report.stats.duplicates_filtered
    ));
    if let Some(diff) = &data.diff {
        lines.push(format!(
            "import would add {} line(s) and remove {}",
            diff.added, diff.removed
        ));
        lines.push(if data.applied {
            "imported; run `todo history` to find the restore point".into()
        } else {
            "nothing was written; re-run with --import --yes to apply".into()
        });
    } else {
        lines.push("re-run with --import to preview importing these as tasks".into());
    }
    lines.join("\n")
}

#[derive(Serialize)]
struct HistoryData {
    entries: Vec<todo_core::HistoryEntry>,
    pruned: usize,
}

#[derive(Serialize)]
struct DiffData {
    version: u64,
    diff: todo_core::TextDiff,
    applied: bool,
}

fn history_list(
    cli: &Cli,
    path: &Path,
    limit: usize,
    prune_to: Option<usize>,
) -> Result<u8, Error> {
    let history = History::for_file(path);
    let pruned = match prune_to {
        Some(keep) => history.prune(keep)?,
        None => 0,
    };
    let mut entries = history.entries()?;
    entries.reverse();
    entries.truncate(limit);
    emit(
        cli,
        "todo.history.v1",
        HistoryData { entries, pruned },
        |data| {
            if data.entries.is_empty() {
                return "no restore points yet".into();
            }
            let mut lines: Vec<String> = data
                .entries
                .iter()
                .map(|entry| {
                    format!(
                        "v{:<6} {}  {:<14} {} bytes",
                        entry.version, entry.at, entry.op, entry.bytes
                    )
                })
                .collect();
            if data.pruned > 0 {
                lines.push(format!("pruned {} older restore point(s)", data.pruned));
            }
            lines.join("\n")
        },
    );
    Ok(0)
}

/// Renders a diff for review. `version` is the left column, the current file the right.
fn build_diff(path: &Path, version: u64) -> Result<todo_core::TextDiff, Error> {
    let previous = History::for_file(path).read(version)?;
    let current = std::fs::read_to_string(path).unwrap_or_default();
    Ok(todo_core::diff_lines(&previous, &current))
}

fn diff_human(data: &DiffData) -> String {
    let mut lines = vec![format!(
        "left = v{} (restore point), right = current file",
        data.version
    )];
    for hunk in &data.diff.hunks {
        let left = hunk
            .left_line
            .map(|n| n.to_string())
            .unwrap_or_else(|| "    ".into());
        let right = hunk
            .right_line
            .map(|n| n.to_string())
            .unwrap_or_else(|| "    ".into());
        let marker = match hunk.kind {
            todo_core::DiffKind::Context => ' ',
            todo_core::DiffKind::Added => '+',
            todo_core::DiffKind::Removed => '-',
        };
        lines.push(format!("{left:>5} {right:>5} {marker} {}", hunk.text));
    }
    lines.push(format!(
        "{} line(s) only on the right, {} only on the left",
        data.diff.added, data.diff.removed
    ));
    if !data.applied {
        lines.push("nothing was written; re-run `todo restore <version> --yes` to apply".into());
    }
    lines.join("\n")
}

fn show_diff(cli: &Cli, path: &Path, version: u64) -> Result<u8, Error> {
    let diff = build_diff(path, version)?;
    emit(
        cli,
        "todo.diff.v1",
        DiffData {
            version,
            diff,
            applied: false,
        },
        diff_human,
    );
    Ok(0)
}

fn restore(cli: &Cli, path: &Path, version: u64, yes: bool) -> Result<u8, Error> {
    let diff = build_diff(path, version)?;
    // Without --yes this is a preview: a restore rewrites the whole file, so the
    // caller sees exactly what changes before anything is written.
    if !yes {
        emit(
            cli,
            "todo.diff.v1",
            DiffData {
                version,
                diff,
                applied: false,
            },
            diff_human,
        );
        return Ok(0);
    }
    let content = History::for_file(path).read(version)?;
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    writer.replace_all("restore", &content)?;
    emit(
        cli,
        "todo.diff.v1",
        DiffData {
            version,
            diff,
            applied: true,
        },
        |data| {
            format!(
                "restored v{}; the replaced state is itself a new restore point",
                data.version
            )
        },
    );
    Ok(0)
}

fn run_hooks(cli: &Cli, command: &HooksCommand) -> Result<u8, Error> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    match command {
        HooksCommand::Context { .. } => {
            print!("{}", hooks::context());
            Ok(0)
        }
        HooksCommand::Doctor => {
            let result = hooks::doctor();
            let exit = if result.available { 0 } else { 1 };
            emit(cli, "todo.hooks.doctor.v1", result, |data| {
                data.message.clone()
            });
            Ok(exit)
        }
        HooksCommand::Preview {
            agent,
            show_content,
        } => {
            let result = hooks::preview(&home, *agent)?;
            emit_hooks(cli, "todo.hooks.v1", result, *show_content);
            Ok(0)
        }
        HooksCommand::Install {
            agent,
            show_content,
        } => {
            let result = hooks::install(&home, *agent)?;
            emit_hooks(cli, "todo.hooks.v1", result, *show_content);
            Ok(0)
        }
        HooksCommand::Uninstall {
            agent,
            show_content,
        } => {
            let result = hooks::uninstall(&home, *agent)?;
            emit_hooks(cli, "todo.hooks.v1", result, *show_content);
            Ok(0)
        }
        HooksCommand::Instructions {
            agent,
            write,
            show_content,
        } => {
            let result = hooks::instructions(&home, *agent, *write)?;
            emit_hooks(cli, "todo.hooks.instructions.v1", result, *show_content);
            Ok(0)
        }
    }
}

#[derive(Serialize)]
struct AiListData {
    sessions: Vec<AiRecord>,
}

#[derive(Serialize)]
struct AiRecordData {
    record: AiRecord,
}

fn ai_store(cli: &Cli) -> Result<AiStore, Error> {
    let timeout = Duration::from_millis(cli.lock_timeout_ms);
    match std::env::var_os(AI_STORE_ENV).filter(|value| !value.is_empty()) {
        Some(path) => Ok(AiStore::new(PathBuf::from(path), timeout)),
        None => AiStore::global(timeout),
    }
}

fn run_ai(cli: &Cli, command: &AiCommand) -> Result<u8, Error> {
    let store = ai_store(cli)?;
    match command {
        AiCommand::Upsert {
            stdin,
            source,
            session,
            workspace,
            state,
            outcome,
            title,
            question,
            reply,
            reply_truncated,
            changed_files,
            changed_file_count,
            open_url,
            event_at,
            action,
            params,
        } => {
            let input = if *stdin {
                read_ai_upsert_stdin()?
            } else {
                // clap guarantees the four required flags in flag form.
                AiUpsert {
                    spec: AI_FEED_SPEC,
                    source: source.clone().unwrap_or_default(),
                    session_id: session.clone().unwrap_or_default(),
                    workspace: workspace.clone().unwrap_or_default(),
                    state: state.unwrap_or(AiState::Running),
                    outcome: *outcome,
                    title: title.clone(),
                    question: question.clone(),
                    reply: reply.clone(),
                    reply_truncated: *reply_truncated,
                    changed_files: changed_files.clone(),
                    changed_file_count: *changed_file_count,
                    open_url: open_url.clone(),
                    event_at: *event_at,
                    action: action.clone(),
                    params: params.clone(),
                }
            };
            let outcome = store.upsert(input)?;
            emit(cli, "todo.ai.upsert.v1", outcome, |data| {
                let key = ai_key(&data.record);
                if data.unchanged {
                    format!("unchanged {key} (stored event is newer)")
                } else {
                    format!("upserted {key} → {}", data.record.state.as_str())
                }
            });
            Ok(0)
        }
        AiCommand::List {
            workspace,
            state,
            all,
        } => {
            let workspace = workspace.as_ref().map(|path| {
                if path.is_absolute() {
                    path.clone()
                } else {
                    std::env::current_dir()
                        .map(|cwd| cwd.join(path))
                        .unwrap_or_else(|_| path.clone())
                }
            });
            let sessions = store.list(&AiListFilter {
                workspace,
                states: state.clone(),
                include_all: *all,
            })?;
            emit(cli, "todo.ai.list.v1", AiListData { sessions }, |data| {
                if data.sessions.is_empty() {
                    return "no ai sessions".into();
                }
                data.sessions
                    .iter()
                    .map(ai_record_line)
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(0)
        }
        AiCommand::Get { source, session } => {
            let record = store.get(source, session)?;
            emit(cli, "todo.ai.record.v1", AiRecordData { record }, |data| {
                ai_record_detail(&data.record)
            });
            Ok(0)
        }
        AiCommand::Ack {
            source,
            session,
            confirm_digest,
        } => {
            let record = store.ack(source, session, confirm_digest.as_deref())?;
            emit(cli, "todo.ai.record.v1", AiRecordData { record }, |data| {
                format!("acked {}", ai_key(&data.record))
            });
            Ok(0)
        }
        AiCommand::Remove { source, session } => {
            let record = store.remove(source, session)?;
            emit(cli, "todo.ai.record.v1", AiRecordData { record }, |data| {
                format!("removed {}", ai_key(&data.record))
            });
            Ok(0)
        }
        AiCommand::Link {
            source,
            session,
            task_id,
        } => {
            let record = store.link(source, session, task_id)?;
            emit(cli, "todo.ai.record.v1", AiRecordData { record }, |data| {
                format!(
                    "linked {} → {}",
                    ai_key(&data.record),
                    data.record.task_id.as_deref().unwrap_or_default()
                )
            });
            Ok(0)
        }
        AiCommand::Prune { older_than } => {
            let outcome: AiPruneOutcome = store.prune(*older_than)?;
            emit(cli, "todo.ai.prune.v1", outcome, |data| {
                format!("pruned {}, {} remaining", data.removed, data.remaining)
            });
            Ok(0)
        }
    }
}

/// One record, parse errors included, is a contract violation: exit code 2.
fn read_ai_upsert_stdin() -> Result<AiUpsert, Error> {
    use std::io::Read;
    let mut buffer = String::new();
    std::io::stdin()
        .read_to_string(&mut buffer)
        .map_err(|error| Error::InvalidAiFeed(format!("could not read stdin: {error}")))?;
    serde_json::from_str(&buffer)
        .map_err(|error| Error::InvalidAiFeed(format!("stdin is not a valid record: {error}")))
}

fn ai_key(record: &AiRecord) -> String {
    format!("{}/{}", record.source, record.session_id)
}

fn ai_record_line(record: &AiRecord) -> String {
    let workspace = Path::new(&record.workspace)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| record.workspace.clone());
    let mut line = format!(
        "[{}] {}  {}  ({workspace})",
        record.state.as_str(),
        ai_key(record),
        record.title.as_deref().unwrap_or("(untitled)")
    );
    match record.changed_file_count {
        0 => {}
        1 => line.push_str("  1 file"),
        n => line.push_str(&format!("  {n} files")),
    }
    if let Some(question) = record.question.as_deref() {
        line.push_str(&format!("\n  ↳ {}", truncate_chars(question, 120)));
    }
    line
}

fn ai_record_detail(record: &AiRecord) -> String {
    let mut lines = vec![ai_record_line(record)];
    lines.push(format!("  workspace: {}", record.workspace));
    if let Some(outcome) = record.outcome {
        lines.push(format!("  outcome: {}", outcome.as_str()));
    }
    if let Some(url) = &record.open_url {
        lines.push(format!("  url: {url}"));
    }
    if let Some(task_id) = &record.task_id {
        lines.push(format!("  task: {task_id}"));
    }
    if let Some(reply) = &record.reply {
        let suffix = if record.reply_truncated { " …" } else { "" };
        lines.push(format!("  reply: {}{suffix}", truncate_chars(reply, 400)));
    }
    lines.join("\n")
}

/// Single-line preview: newlines collapsed, cut at `max` chars with an ellipsis.
fn truncate_chars(text: &str, max: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max).collect();
    cut.push('…');
    cut
}

/// Agent config files hold API keys, so their contents are never printed unless
/// explicitly asked for. `preview`, `install` and `uninstall` all read the same
/// `settings.json`: warning about only one of them would imply the others are
/// safe to paste into an issue, which is exactly how a key leaks.
fn emit_hooks(cli: &Cli, schema: &'static str, mut result: hooks::HookResult, show_content: bool) {
    if !show_content {
        for target in &mut result.targets {
            target.content = format!(
                "<{} bytes hidden; re-run with --show-content to print it (may contain API keys)>",
                target.content.len()
            );
        }
    }
    emit(cli, schema, result, hooks_human);
}

fn hooks_human(result: &hooks::HookResult) -> String {
    result
        .targets
        .iter()
        .map(|target| {
            let mut line = format!(
                "target: {}\nagent: {}  changed: {}",
                target.path, target.agent, target.changed
            );
            if let Some(backup) = &target.backup {
                line.push_str(&format!("  backup: {backup}"));
            }
            line.push('\n');
            line.push_str(&target.content);
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn init(cli: &Cli, path: &Path, adopt: bool) -> Result<u8, Error> {
    // A legal v1 file does not exist yet, so `LockedWriter::update` cannot be used
    // for creation. `create_new` closes the create window in the kernel instead:
    // exactly one racing caller creates the file, every other one sees AlreadyExists.
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(TODO_TEMPLATE.as_bytes())
                .map_err(|source| todo_io(path, source))?;
            file.sync_all().map_err(|source| todo_io(path, source))?;
        }
        Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
            if !adopt {
                return Err(Error::FileAlreadyExists {
                    path: path.to_path_buf(),
                });
            }
            // Adoption rewrites an existing file, so it takes the same advisory lock
            // every other writer uses and re-reads under that lock. Reading before
            // locking would let a concurrent adopt clobber the user's tasks.
            let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
            let _guard = writer.lock()?;
            let original = fs::read_to_string(path).map_err(|source| todo_io(path, source))?;
            let adopted = adopt_source(&original)?;
            atomic_write(path, adopted.as_bytes())?;
        }
        Err(source) => return Err(todo_io(path, source)),
    }
    emit(
        cli,
        "todo.init.v1",
        Message {
            message: "initialized TODO.md".into(),
        },
        |data| format!("{}{NEXT_STEPS_HINT}", data.message),
    );
    Ok(0)
}

/// 首次运行的下一步提示（spec: docs/onboarding-spec.md §2.1）。只出现在
/// 人类可读输出里；`--json` 的 envelope 不受影响。`todo scan` 排第二位是
/// 刻意的：它是本产品最快的「哇」时刻，且完全不写盘。
const NEXT_STEPS_HINT: &str = "\n\n下一步：\n  todo add \"第一个任务\"     记一件事\n  todo scan                 扫描仓库里已经存在的 TODO 注释与 checkbox\n  todo hooks install        让 agent 每次会话自动读到任务清单";

fn add(
    cli: &Cli,
    path: &Path,
    body: &str,
    column: &Option<String>,
    tags: &[String],
    due: &Option<String>,
    priority: Option<u8>,
) -> Result<u8, Error> {
    if priority.is_some_and(|value| !(1..=4).contains(&value)) {
        return Err(Error::InvalidTaskLine("priority must be 1..4".into()));
    }
    if due.as_ref().is_some_and(|date| !valid_date(date)) {
        return Err(Error::InvalidTaskLine("due date must be YYYY-MM-DD".into()));
    }
    let existing = load(path)?
        .tasks
        .into_iter()
        .filter_map(|task| task.id)
        .collect();
    let id = generate_task_id(&existing)?;
    let column = column.clone().unwrap_or_else(|| "todo".into());
    let mut line = format!("- [ ] {body} <!--t:{id}-->");
    for tag in tags {
        line.push_str(&format!(" #{tag}"));
    }
    if let Some(due) = due {
        line.push_str(&format!(" 📅{due}"));
    }
    if let Some(priority) = priority {
        line.push_str(&format!(" !{priority}"));
    }
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    let result = writer.update_labeled("add", |_| {
        Ok(vec![Change::InsertTask {
            column: Some(column.clone()),
            position: InsertPosition::End,
            line,
        }])
    })?;
    let view = views(&result)
        .into_iter()
        .find(|task| task.id.as_deref() == Some(&id))
        .ok_or(Error::TaskNotFound(id))?;
    emit(
        cli,
        "todo.mutation.v1",
        MutationData { task: view },
        |data| format!("added {}", human_task(&data.task)),
    );
    Ok(0)
}

fn complete(
    cli: &Cli,
    path: &Path,
    id: &str,
    note: Option<&str>,
    with_evidence: bool,
) -> Result<u8, Error> {
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    let id_owned = id.to_string();
    let note_owned = note.map(str::to_string);
    let result = writer.update_labeled("done", |document| {
        let index = index_of(document, &id_owned)?;
        require_note(document, CompletionOutcome::Done, note_owned.as_deref())?;
        let evidence = with_evidence
            .then(|| suggested_evidence(document, index, path, &id_owned))
            .transpose()?;
        let mut changes = vec![Change::SetCompleted {
            task: index,
            completed: true,
        }];
        for (token, _) in document.tasks[index]
            .metadata
            .iter()
            .enumerate()
            .filter(|(_, token)| {
                matches!(token.kind, TokenKind::Progress(_) | TokenKind::Failure(_))
            })
        {
            changes.push(Change::RemoveMetadata { task: index, token });
        }
        if let Some(note) = &note_owned {
            changes.push(Change::SetNote {
                task: index,
                text: note.clone(),
            });
        } else if document.completion_policy() == CompletionPolicy::Normal {
            changes.push(Change::RemoveNote { task: index });
        }
        if let Some((from, to)) = &evidence {
            changes.push(Change::SetMetadata {
                task: index,
                kind: TokenKind::Evidence {
                    from: from.clone(),
                    to: to.clone(),
                },
                raw: format!("🔗{from}..{to}"),
            });
        }
        Ok(changes)
    })?;
    emit_task(cli, &result, id)
}

fn suggested_evidence(
    document: &todo_core::Document,
    index: usize,
    path: &Path,
    id: &str,
) -> Result<(String, String), Error> {
    let repository = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let resolve_here = |value: &str| {
        let output = std::process::Command::new("git")
            .args(["rev-parse", "--verify", &format!("{value}^{{commit}}")])
            .current_dir(repository)
            .output()
            .map_err(|error| {
                Error::InvalidTaskLine(format!("evidence unavailable: git failed: {error}"))
            })?;
        if !output.status.success() {
            return Err(Error::InvalidTaskLine(format!(
                "evidence unavailable: could not resolve commit {value}"
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    let head = resolve_here("HEAD")?;
    let from = if let Some((from, _)) = document.tasks[index].evidence() {
        resolve_here(from)?
    } else {
        let output = std::process::Command::new("git")
            .args([
                "log",
                "--reverse",
                "--format=%H",
                &format!("-S{id}"),
                "--",
                "TODO.md",
            ])
            .current_dir(repository)
            .output()
            .map_err(|error| {
                Error::InvalidTaskLine(format!("evidence unavailable: git failed: {error}"))
            })?;
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .map(str::to_string)
            .ok_or_else(|| {
                Error::InvalidTaskLine(format!(
                    "evidence unavailable: stable ID {id} was not found in TODO.md git history"
                ))
            })?
    };
    if from == head {
        return Err(Error::InvalidTaskLine(
            "evidence unavailable: evidence would be an empty HEAD..HEAD range".into(),
        ));
    }
    Ok((from, head))
}

fn toggle(cli: &Cli, path: &Path, id: &str, completed: bool) -> Result<u8, Error> {
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    let id_owned = id.to_string();
    let result = writer.update_labeled(if completed { "done" } else { "undone" }, |document| {
        let index = index_of(document, &id_owned)?;
        let mut changes = vec![Change::SetCompleted {
            task: index,
            completed,
        }];
        if completed {
            // A finished task carries no partial-progress claim. Leaving ◐/⚠ behind
            // would leave the line asserting two different states at once.
            for (token, _) in
                document.tasks[index]
                    .metadata
                    .iter()
                    .enumerate()
                    .filter(|(_, token)| {
                        matches!(token.kind, TokenKind::Progress(_) | TokenKind::Failure(_))
                    })
            {
                changes.push(Change::RemoveMetadata { task: index, token });
            }
            if document.completion_policy() == CompletionPolicy::Normal {
                changes.push(Change::RemoveNote { task: index });
            }
        }
        Ok(changes)
    })?;
    let view = views(&result)
        .into_iter()
        .find(|task| task.id.as_deref() == Some(id))
        .ok_or_else(|| Error::TaskNotFound(id.into()))?;
    emit(
        cli,
        "todo.mutation.v1",
        MutationData { task: view },
        |data| human_task(&data.task),
    );
    Ok(0)
}

/// Locate a task by stable id, or fail with the id the caller asked for.
fn index_of(document: &todo_core::Document, id: &str) -> Result<usize, Error> {
    document
        .tasks
        .iter()
        .position(|task| task.id.as_deref() == Some(id))
        .ok_or_else(|| Error::TaskNotFound(id.into()))
}

fn require_note(
    document: &todo_core::Document,
    outcome: CompletionOutcome,
    supplied: Option<&str>,
) -> Result<(), Error> {
    if !document.completion_policy().requires_note(outcome) {
        return Ok(());
    }
    if supplied.is_some_and(|note| !note.trim().is_empty()) {
        return Ok(());
    }
    Err(Error::InvalidTaskLine(format!(
        "{} completion requires a note for {}",
        document.completion_policy(),
        match outcome {
            CompletionOutcome::Done => "done",
            CompletionOutcome::Partial => "partial progress",
            CompletionOutcome::Failed => "failure",
        }
    )))
}

fn emit_task(cli: &Cli, document: &todo_core::Document, id: &str) -> Result<u8, Error> {
    let view = views(document)
        .into_iter()
        .find(|task| task.id.as_deref() == Some(id))
        .ok_or_else(|| Error::TaskNotFound(id.into()))?;
    emit(
        cli,
        "todo.mutation.v1",
        MutationData { task: view },
        |data| human_task(&data.task),
    );
    Ok(0)
}

fn priority(
    cli: &Cli,
    path: &Path,
    id: &str,
    value: Option<u8>,
    clear: bool,
    subtree: bool,
) -> Result<u8, Error> {
    if clear == value.is_some() {
        return Err(Error::InvalidTaskLine(
            "provide a priority from 1 to 4, or --clear".into(),
        ));
    }
    let scope = if subtree {
        PriorityScope::Subtree
    } else {
        PriorityScope::Task
    };
    let document = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms))
        .update_labeled("priority", |document| {
            set_priority_changes(document, id, value, scope)
        })?;
    emit_task(cli, &document, id)
}

fn progress(
    cli: &Cli,
    path: &Path,
    id: &str,
    percent: Option<u8>,
    clear: bool,
    note: Option<&str>,
) -> Result<u8, Error> {
    if clear == percent.is_some() {
        return Err(Error::InvalidTaskLine(
            "provide a progress from 1 to 99, or --clear".into(),
        ));
    }
    if let Some(percent) = percent {
        if !(1..=99).contains(&percent) {
            // 0 and 100 belong to the commands that own those states; clearing is a
            // distinct intent so it gets an explicit flag rather than a fake percent.
            return Err(Error::InvalidTaskLine(format!(
                "progress must be 1-99; got {percent}. Use `todo done` for complete, or `--clear` to remove progress"
            )));
        }
    }
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    let id_owned = id.to_string();
    let note_owned = note.map(str::to_string);
    let result = writer.update_labeled("progress", |document| {
        let index = index_of(document, &id_owned)?;
        let mut changes = Vec::new();
        if clear {
            for (token, _) in document.tasks[index]
                .metadata
                .iter()
                .enumerate()
                .filter(|(_, token)| matches!(token.kind, TokenKind::Progress(_)))
            {
                changes.push(Change::RemoveMetadata { task: index, token });
            }
        } else {
            let percent = percent.expect("validated above");
            require_note(document, CompletionOutcome::Partial, note_owned.as_deref())?;
            changes.push(Change::SetMetadata {
                task: index,
                kind: TokenKind::Progress(percent),
                raw: format!("◐{percent}"),
            });
        }
        if let Some(text) = &note_owned {
            changes.push(Change::SetNote {
                task: index,
                text: text.clone(),
            });
        }
        Ok(changes)
    })?;
    emit_task(cli, &result, id)
}

fn fail(cli: &Cli, path: &Path, id: &str, note: Option<&str>) -> Result<u8, Error> {
    let today = chrono::Local::now().date_naive().to_string();
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    let id_owned = id.to_string();
    let note_owned = note.map(str::to_string);
    let result = writer.update_labeled("fail", |document| {
        let index = index_of(document, &id_owned)?;
        require_note(document, CompletionOutcome::Failed, note_owned.as_deref())?;
        // Recording a failure never unchecks the task: status only moves forward
        // (spec §6.5.4). A failure on a done task is a signal for reconciliation,
        // not a licence to rewrite the completion claim.
        let mut changes = vec![Change::SetMetadata {
            task: index,
            kind: TokenKind::Failure(today.clone()),
            raw: format!("⚠{today}"),
        }];
        if let Some(text) = &note_owned {
            changes.push(Change::SetNote {
                task: index,
                text: text.clone(),
            });
        }
        Ok(changes)
    })?;
    emit_task(cli, &result, id)
}

fn set_note(
    cli: &Cli,
    path: &Path,
    id: &str,
    text: Option<&str>,
    clear: bool,
) -> Result<u8, Error> {
    if clear == text.is_some() {
        return Err(Error::InvalidTaskLine(
            "provide note text, or --clear to remove it".into(),
        ));
    }
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    let id_owned = id.to_string();
    let text_owned = text.map(str::to_string);
    let result = writer.update_labeled("note", |document| {
        let index = index_of(document, &id_owned)?;
        Ok(vec![match &text_owned {
            Some(text) => Change::SetNote {
                task: index,
                text: text.clone(),
            },
            None => Change::RemoveNote { task: index },
        }])
    })?;
    emit_task(cli, &result, id)
}

fn evidence(cli: &Cli, path: &Path, id: &str, from: &str, to: &str) -> Result<u8, Error> {
    let from = resolve_commit(from)?;
    let to = resolve_commit(to)?;
    let raw = format!("🔗{from}..{to}");
    let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    let id_owned = id.to_string();
    let result = writer.update_labeled("evidence", |document| {
        let index = document
            .tasks
            .iter()
            .position(|task| task.id.as_deref() == Some(&id_owned))
            .ok_or_else(|| Error::TaskNotFound(id_owned.clone()))?;
        Ok(vec![Change::SetMetadata {
            task: index,
            kind: TokenKind::Evidence {
                from: from.clone(),
                to: to.clone(),
            },
            raw: raw.clone(),
        }])
    })?;
    let view = views(&result)
        .into_iter()
        .find(|task| task.id.as_deref() == Some(id))
        .ok_or_else(|| Error::TaskNotFound(id.into()))?;
    emit(
        cli,
        "todo.mutation.v1",
        MutationData { task: view },
        |data| {
            format!(
                "recorded {raw} for {}",
                data.task.id.as_deref().unwrap_or("no-id")
            )
        },
    );
    Ok(0)
}

fn resolve_commit(value: &str) -> Result<String, Error> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--verify", &format!("{value}^{{commit}}")])
        .output()
        .map_err(|source| todo_io(Path::new("git"), source))?;
    if !output.status.success() {
        return Err(Error::InvalidTaskLine(format!(
            "git commit `{value}` does not exist"
        )));
    }
    let sha = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if sha.len() != 40 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::InvalidTaskLine(format!(
            "git returned invalid commit sha for `{value}`"
        )));
    }
    Ok(sha)
}

fn next(cli: &Cli, path: &Path) -> Result<u8, Error> {
    let document = load(path)?;
    let completed: HashSet<_> = document
        .tasks
        .iter()
        .filter(|task| task.completed)
        .filter_map(|task| task.id.clone())
        .collect();
    let mut tasks: Vec<_> = views(&document)
        .into_iter()
        .filter(|task| {
            !task.completed
                && task.column.is_some()
                && task.dependencies.iter().all(|dep| completed.contains(dep))
        })
        .collect();
    tasks.sort_by(|a, b| {
        a.priority
            .unwrap_or(5)
            .cmp(&b.priority.unwrap_or(5))
            .then_with(|| {
                a.due
                    .as_deref()
                    .unwrap_or("9999-99-99")
                    .cmp(b.due.as_deref().unwrap_or("9999-99-99"))
            })
            .then(a.line.cmp(&b.line))
    });
    let task = tasks.into_iter().next();
    emit(cli, "todo.next.v1", NextData { task }, |data| {
        data.task
            .as_ref()
            .map(human_task)
            .unwrap_or_else(|| "no actionable task".into())
    });
    Ok(0)
}

fn archive(cli: &Cli, path: &Path) -> Result<u8, Error> {
    let mut document = load(path)?;
    let mut roots = archivable_roots(&document);
    if roots.is_empty() {
        return emit_archive(cli, 0, &archive_path(path));
    }

    let needs_ids = roots
        .iter()
        .flat_map(|(_, tasks)| tasks.clone())
        .any(|index| document.tasks[index].id.is_none());
    if needs_ids {
        let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
        document = writer.update_labeled("archive", |current| {
            let mut existing: HashSet<String> = current
                .tasks
                .iter()
                .filter_map(|task| task.id.clone())
                .collect();
            let mut changes = Vec::new();
            for (_, tasks) in archivable_roots(current) {
                for index in tasks {
                    if current.tasks[index].id.is_none() {
                        let id = generate_task_id(&existing)?;
                        existing.insert(id.clone());
                        changes.push(Change::SetMetadata {
                            task: index,
                            kind: TokenKind::StableId(id.clone()),
                            raw: format!("<!--t:{id}-->"),
                        });
                    }
                }
            }
            Ok(changes)
        })?;
        roots = archivable_roots(&document);
    }

    let blocks = archive_blocks(&document, &roots)?;
    let archive_path = archive_path(path);
    ensure_archive_file(&archive_path)?;
    let archive_writer =
        LockedWriter::new(&archive_path, Duration::from_millis(cli.lock_timeout_ms));
    archive_writer.transform_labeled("archive", |current| merge_archive(current, &blocks))?;

    // Copy first, then delete only if the source bytes still match the copied blocks.
    // A crash or conflict may leave a duplicate, but can never lose the sole copy.
    let source_writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
    source_writer.update_labeled("archive", |current| {
        if let Some(id) = current.duplicate_ids().into_iter().next() {
            return Err(Error::DuplicateTaskId(id));
        }
        let mut changes = Vec::new();
        for block in &blocks {
            let index = current
                .tasks
                .iter()
                .position(|task| task.id.as_deref() == Some(block.root_id.as_str()))
                .ok_or(Error::ConcurrentModification)?;
            let tasks = task_subtree(current, index);
            if current.tasks[index].indent_level != 0
                || current.tasks[tasks.clone()]
                    .iter()
                    .any(|task| !task.completed)
                || current.source[subtree_bytes(current, tasks)].as_bytes() != block.raw.as_bytes()
            {
                return Err(Error::ConcurrentModification);
            }
            changes.push(Change::DeleteSubtree { task: index });
        }
        Ok(changes)
    })?;

    emit_archive(cli, blocks.len(), &archive_path)
}

fn emit_archive(cli: &Cli, archived: usize, path: &Path) -> Result<u8, Error> {
    let path = path.display().to_string();
    emit(
        cli,
        "todo.archive.v1",
        ArchiveData { archived, path },
        |data| {
            format!(
                "archived {} completed task(s) to {}",
                data.archived, data.path
            )
        },
    );
    Ok(0)
}

fn archive_path(path: &Path) -> PathBuf {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("TODO.archive.md")
}

fn ensure_archive_file(path: &Path) -> Result<(), Error> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(ARCHIVE_TEMPLATE.as_bytes())
                .map_err(|source| todo_io(path, source))?;
            file.sync_all().map_err(|source| todo_io(path, source))?;
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(todo_io(path, source)),
    }
}

fn archivable_roots(document: &todo_core::Document) -> Vec<(usize, std::ops::Range<usize>)> {
    document
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| task.indent_level == 0 && task.completed)
        .filter_map(|(index, _)| {
            let tasks = task_subtree(document, index);
            document.tasks[tasks.clone()]
                .iter()
                .all(|task| task.completed)
                .then_some((index, tasks))
        })
        .collect()
}

fn task_subtree(document: &todo_core::Document, root: usize) -> std::ops::Range<usize> {
    let level = document.tasks[root].indent_level;
    let end = document
        .tasks
        .iter()
        .enumerate()
        .skip(root + 1)
        .find(|(_, task)| task.indent_level <= level)
        .map_or(document.tasks.len(), |(index, _)| index);
    root..end
}

fn subtree_bytes(
    document: &todo_core::Document,
    tasks: std::ops::Range<usize>,
) -> std::ops::Range<usize> {
    let first = &document.tasks[tasks.start];
    let last = &document.tasks[tasks.end - 1];
    let end = last
        .note
        .as_ref()
        .map_or(last.full_line_range.end, |note| note.full_line_range.end);
    first.full_line_range.start..end
}

fn archive_blocks(
    document: &todo_core::Document,
    roots: &[(usize, std::ops::Range<usize>)],
) -> Result<Vec<ArchiveBlock>, Error> {
    if let Some(id) = document.duplicate_ids().into_iter().next() {
        return Err(Error::DuplicateTaskId(id));
    }
    roots
        .iter()
        .map(|(root, tasks)| {
            let root_id = document.tasks[*root]
                .id
                .clone()
                .ok_or(Error::MissingTaskId)?;
            let ids = document.tasks[tasks.clone()]
                .iter()
                .map(|task| task.id.clone().ok_or(Error::MissingTaskId))
                .collect::<Result<Vec<_>, _>>()?;
            let raw = document.source[subtree_bytes(document, tasks.clone())].to_string();
            Ok(ArchiveBlock { root_id, ids, raw })
        })
        .collect()
}

fn merge_archive(document: &todo_core::Document, blocks: &[ArchiveBlock]) -> Result<String, Error> {
    if let Some(id) = document.duplicate_ids().into_iter().next() {
        return Err(Error::DuplicateTaskId(id));
    }
    let insertion = document
        .columns
        .iter()
        .find(|column| column.id == "archived")
        .map(|column| column.content_range.end)
        .ok_or_else(|| Error::ColumnNotFound("archived".into()))?;
    let mut splices: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut appended = String::new();

    for block in blocks {
        let existing_root = document.tasks.iter().position(|task| {
            task.indent_level == 0 && task.id.as_deref() == Some(block.root_id.as_str())
        });
        let existing_tasks = existing_root.map(|root| task_subtree(document, root));
        for id in &block.ids {
            if let Some(index) = document
                .tasks
                .iter()
                .position(|task| task.id.as_deref() == Some(id.as_str()))
            {
                if existing_tasks
                    .as_ref()
                    .is_none_or(|tasks| !tasks.contains(&index))
                {
                    return Err(Error::DuplicateTaskId(id.clone()));
                }
            }
        }

        if let Some(tasks) = existing_tasks {
            let range = subtree_bytes(document, tasks);
            let replacement = rendered_archive_block(&block.raw, document.line_ending.as_str());
            if document.source[range.clone()].as_bytes() != replacement.as_bytes() {
                splices.push((range, replacement));
            }
        } else {
            push_archive_block(&mut appended, &block.raw, document.line_ending.as_str());
        }
    }

    if !appended.is_empty() {
        let prefix = if insertion > 0 && !document.source[..insertion].ends_with('\n') {
            document.line_ending.as_str()
        } else {
            ""
        };
        splices.push((insertion..insertion, format!("{prefix}{appended}")));
    }
    if splices.is_empty() {
        return Ok(document.source.clone());
    }

    splices.sort_by_key(|(range, _)| range.start);
    let mut output = document.source.clone();
    for (range, replacement) in splices.into_iter().rev() {
        output.replace_range(range, &replacement);
    }
    let parsed = todo_core::parse(output.clone())?;
    if let Some(id) = parsed.duplicate_ids().into_iter().next() {
        return Err(Error::DuplicateTaskId(id));
    }
    Ok(output)
}

fn rendered_archive_block(raw: &str, newline: &str) -> String {
    let mut output = String::new();
    push_archive_block(&mut output, raw, newline);
    output
}

fn push_archive_block(output: &mut String, raw: &str, newline: &str) {
    if !output.is_empty() && !output.ends_with('\n') {
        output.push_str(newline);
    }
    output.push_str(raw);
    if !output.ends_with('\n') {
        output.push_str(newline);
    }
}

/// Default agent-instructions file when the contract does not name one.
const DEFAULT_AGENT_FILE: &str = "AGENTS.md";
/// Default skill location when the contract does not name one. Matches the
/// spec's `skills/virgo-project-memory` layout inside the project.
const DEFAULT_SKILL_PATH: &str = ".agents/skills/virgo-project-memory/SKILL.md";

const SKILL_TEMPLATE: &str = "---\n\
name: virgo-project-memory\n\
description: 读取并维护 Sumery Virgo 的 Project Contract：工作前读取 .virgo/project.yaml 与映射文档，交接前更新受影响文档并运行 todo contract check。\n\
---\n\n\
<!-- BEGIN VIRGO MANAGED RULES -->\n\
# Virgo Project Memory\n\n\
Before work:\n\
1. Read `.virgo/project.yaml`.\n\
2. Read the mapped source documents (tasks, progress, decisions, agent instructions).\n\
3. Identify task scope and acceptance criteria.\n\n\
Before handoff:\n\
1. Update affected source documents.\n\
2. Record actual verification results (command + output); never claim success without them.\n\
3. List unresolved issues and next steps.\n\
4. Run `todo contract check` (exit 6 means blocking findings).\n\
5. Report changed files.\n\n\
Review diffs before writing managed files. Keep user-owned instructions intact.\n\
<!-- END VIRGO MANAGED RULES -->\n";

#[derive(Serialize)]
struct ContractInstallAction {
    file: String,
    action: String,
}

#[derive(Serialize)]
struct ContractInstallData {
    applied: bool,
    actions: Vec<ContractInstallAction>,
}

/// `todo contract install` / `uninstall`: idempotently manage the Virgo agent
/// rules block and the project memory skill. Without `--yes` it only previews.
fn contract_install(
    cli: &Cli,
    root: Option<&Path>,
    yes: bool,
    uninstall: bool,
) -> Result<u8, Error> {
    let root = root.unwrap_or_else(|| Path::new("."));
    let contract = todo_core::load_contract(root)?.map(|(_, contract)| contract);
    let agent_rel = contract
        .as_ref()
        .and_then(|c| c.policy.agent_instructions.clone())
        .unwrap_or_else(|| DEFAULT_AGENT_FILE.into());
    let skill_rel = contract
        .as_ref()
        .and_then(|c| c.policy.skill.clone())
        .unwrap_or_else(|| DEFAULT_SKILL_PATH.into());
    if !todo_core::path_is_safe_relative(&agent_rel)
        || !todo_core::path_is_safe_relative(&skill_rel)
    {
        return Err(Error::InvalidConfiguration {
            path: root.join(".virgo").join("project.yaml"),
            message: "policy paths must be relative to the project root".into(),
        });
    }
    let agent_path = root.join(&agent_rel);
    let skill_path = root.join(&skill_rel);

    let mut actions: Vec<ContractInstallAction> = Vec::new();
    if uninstall {
        if agent_path.exists() {
            let current = fs::read_to_string(&agent_path).map_err(|s| todo_io(&agent_path, s))?;
            match todo_core::uninstall_agent_rules(&current) {
                Some(updated) => {
                    actions.push(action_for(
                        &agent_rel,
                        if yes { "removed" } else { "would-remove" },
                    ));
                    if yes {
                        todo_core::atomic_write(&agent_path, updated.as_bytes())?;
                    }
                }
                None => actions.push(action_for(&agent_rel, "no-block")),
            }
        } else {
            actions.push(action_for(&agent_rel, "missing"));
        }
        actions.push(action_for(
            &skill_rel,
            "kept (uninstall only removes the managed block)",
        ));
    } else {
        let current = if agent_path.exists() {
            Some(fs::read_to_string(&agent_path).map_err(|s| todo_io(&agent_path, s))?)
        } else {
            None
        };
        let (updated, outcome) = todo_core::install_agent_rules(current.as_deref());
        actions.push(action_for(
            &agent_rel,
            match (yes, outcome) {
                (_, todo_core::InstallOutcome::Unchanged) => "unchanged",
                (false, todo_core::InstallOutcome::Created) => "would-create",
                (false, todo_core::InstallOutcome::Updated) => "would-update",
                (true, todo_core::InstallOutcome::Created) => "created",
                (true, todo_core::InstallOutcome::Updated) => "updated",
            },
        ));
        if yes && outcome != todo_core::InstallOutcome::Unchanged {
            if let Some(parent) = agent_path.parent() {
                fs::create_dir_all(parent).map_err(|s| todo_io(parent, s))?;
            }
            todo_core::atomic_write(&agent_path, updated.as_bytes())?;
        }
        if skill_path.exists() {
            actions.push(action_for(
                &skill_rel,
                "kept (existing skill file is user-owned)",
            ));
        } else {
            actions.push(action_for(
                &skill_rel,
                if yes { "created" } else { "would-create" },
            ));
            if yes {
                if let Some(parent) = skill_path.parent() {
                    fs::create_dir_all(parent).map_err(|s| todo_io(parent, s))?;
                }
                todo_core::atomic_write(&skill_path, SKILL_TEMPLATE.as_bytes())?;
            }
        }
    }

    emit(
        cli,
        "todo.contract.install.v1",
        ContractInstallData {
            applied: yes,
            actions,
        },
        |data| {
            data.actions
                .iter()
                .map(|action| format!("{}: {}", action.file, action.action))
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
    Ok(0)
}

fn action_for(file: &str, action: &str) -> ContractInstallAction {
    ContractInstallAction {
        file: file.to_string(),
        action: action.to_string(),
    }
}

#[derive(Serialize)]
struct AdoptData {
    applied: bool,
    #[serde(flatten)]
    plan: todo_core::AdoptPlan,
    backup_dir: Option<String>,
}

/// `todo project adopt`: the adoption wizard. Dry run by default; `--yes`
/// writes the proposed contract and integrations, backing up every file it
/// replaces under `.virgo/backup/adopt-<ts>/`. A project that already has a
/// contract only gets the missing integrations (delegated to `contract install`).
fn project_adopt(
    cli: &Cli,
    root: Option<&Path>,
    yes: bool,
    restore_last: bool,
) -> Result<u8, Error> {
    let root = root.unwrap_or_else(|| Path::new("."));
    if restore_last {
        return project_restore_last(cli, root);
    }
    if todo_core::load_contract(root)?.is_some() {
        return contract_install(cli, Some(root), yes, false);
    }
    let project_name = root
        .canonicalize()
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "project".into());
    let plan = todo_core::plan_adoption(root, &project_name)?;
    let mut backup_dir: Option<String> = None;

    if yes {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        let backup_path = root
            .join(".virgo/backup")
            .join(format!("adopt-{timestamp}"));
        fs::create_dir_all(&backup_path).map_err(|source| todo_io(&backup_path, source))?;

        // Back up every existing file the adoption will replace. The contract
        // file is new (no contract was found), so only AGENTS.md qualifies.
        let agent_rel = "AGENTS.md";
        let agent_path = root.join(agent_rel);
        if agent_path.exists() {
            let backup_file = backup_path.join("AGENTS.md");
            fs::copy(&agent_path, &backup_file).map_err(|source| todo_io(&agent_path, source))?;
            write_backup_manifest(&backup_path, agent_rel)?;
        }
        backup_dir = Some(backup_path.display().to_string());

        // Write the proposed contract.
        let contract_dir = root.join(".virgo");
        fs::create_dir_all(&contract_dir).map_err(|source| todo_io(&contract_dir, source))?;
        todo_core::atomic_write(
            contract_dir.join("project.yaml"),
            plan.proposed_contract.as_bytes(),
        )?;

        // Install the managed block, with the concurrency check between the
        // read we planned from and the write.
        let current = if agent_path.exists() {
            let content =
                fs::read_to_string(&agent_path).map_err(|source| todo_io(&agent_path, source))?;
            todo_core::ensure_unmodified(&agent_path, &content)?;
            Some(content)
        } else {
            None
        };
        let (updated, _) = todo_core::install_agent_rules(current.as_deref());
        if current.as_deref() != Some(updated.as_str()) {
            todo_core::atomic_write(&agent_path, updated.as_bytes())?;
        }

        // Create the skill file only if the contract references a missing one.
        let skill_path = root.join(DEFAULT_SKILL_PATH);
        if !skill_path.exists() {
            if let Some(parent) = skill_path.parent() {
                fs::create_dir_all(parent).map_err(|source| todo_io(parent, source))?;
            }
            todo_core::atomic_write(&skill_path, SKILL_TEMPLATE.as_bytes())?;
        }
    }

    emit(
        cli,
        "todo.project-adopt.v1",
        AdoptData {
            applied: yes,
            plan,
            backup_dir,
        },
        |data| {
            let mut lines = Vec::new();
            for candidate in &data.plan.candidates {
                lines.push(format!("{} → {}", candidate.path, candidate.role.as_str()));
            }
            for conflict in &data.plan.conflicts {
                lines.push(format!("conflict: {conflict}"));
            }
            for write in &data.plan.writes {
                lines.push(format!(
                    "{}: {write}",
                    if data.applied { "wrote" } else { "would write" }
                ));
            }
            if let Some(backup) = &data.backup_dir {
                lines.push(format!("backup: {backup}"));
            }
            if data.plan.already_adopted {
                lines.push("already adopted; nothing to write".into());
            }
            lines.join("\n")
        },
    );
    Ok(0)
}

/// Writes `manifest.json` listing the captured files, so restore can undo
/// exactly this adoption's writes and nothing else.
fn write_backup_manifest(backup_path: &Path, original_rel: &str) -> Result<(), Error> {
    let manifest_path = backup_path.join("manifest.json");
    let mut entries: Vec<serde_json::Value> = Vec::new();
    if manifest_path.exists() {
        let existing =
            fs::read_to_string(&manifest_path).map_err(|source| todo_io(&manifest_path, source))?;
        entries = serde_json::from_str(&existing).unwrap_or_default();
    }
    entries.push(serde_json::json!({ "path": original_rel }));
    todo_core::atomic_write(
        &manifest_path,
        serde_json::to_string_pretty(&entries).unwrap().as_bytes(),
    )?;
    Ok(())
}

/// Restores the files captured by the most recent adoption backup. Only files
/// listed in that backup's manifest are touched — nothing Virgo did not write.
fn project_restore_last(cli: &Cli, root: &Path) -> Result<u8, Error> {
    let backup_root = root.join(".virgo/backup");
    let mut backups: Vec<PathBuf> = fs::read_dir(&backup_root)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| path.is_dir() && path.join("manifest.json").exists())
                .collect()
        })
        .unwrap_or_default();
    backups.sort();
    let Some(latest) = backups.pop() else {
        return Err(Error::InvalidConfiguration {
            path: backup_root,
            message: "no adoption backup found to restore".into(),
        });
    };
    let manifest_raw = fs::read_to_string(latest.join("manifest.json"))
        .map_err(|source| todo_io(&latest, source))?;
    let entries: Vec<serde_json::Value> =
        serde_json::from_str(&manifest_raw).map_err(|error| Error::InvalidConfiguration {
            path: latest.join("manifest.json"),
            message: error.to_string(),
        })?;
    let mut restored: Vec<String> = Vec::new();
    for entry in entries {
        let Some(rel) = entry["path"].as_str() else {
            continue;
        };
        let backup_file = latest.join(rel);
        let target = root.join(rel);
        fs::copy(&backup_file, &target).map_err(|source| todo_io(&target, source))?;
        restored.push(rel.to_string());
    }
    emit(
        cli,
        "todo.project-adopt.v1",
        serde_json::json!({ "applied": true, "restored": restored, "backup_dir": latest.display().to_string() }),
        |data| {
            format!(
                "restored {} file(s) from {}",
                data["restored"].as_array().map(Vec::len).unwrap_or(0),
                data["backup_dir"].as_str().unwrap_or_default()
            )
        },
    );
    Ok(0)
}

// ── Project Intelligence audit commands ─────────────────────────────────────

fn run_audit_cmd(
    cli: &Cli,
    root: Option<&Path>,
    scope: todo_core::AuditScope,
    command: Option<&AuditCommand>,
) -> Result<u8, Error> {
    let root = root.unwrap_or_else(|| Path::new("."));
    let store = todo_core::IntelligenceStore::global()?;
    match command {
        None => {
            let context = todo_core::AuditContext::for_root(root)
                .with_scope(scope)
                .with_trigger(todo_core::AuditTrigger::Manual);
            let execution = todo_core::run_audit_context(&store, &context)?;
            let exit = execution.outcome.exit_code as u8;
            emit(cli, "todo.audit.v1", &execution, |execution| {
                let mut text = format!(
                    "audit {} {} exit={} findings={} snapshot={}",
                    execution.outcome.run_id,
                    execution.outcome.state.as_str(),
                    execution.outcome.exit_code,
                    execution.outcome.findings.len(),
                    execution.snapshot.id
                );
                for finding in &execution.outcome.findings {
                    text.push_str(&format!(
                        "\n  {} [{}] {}",
                        finding.rule_id,
                        finding.severity.as_str(),
                        finding.message
                    ));
                }
                for state in &execution.outcome.rule_states {
                    if !state.complete {
                        text.push_str(&format!("\n  rule {} is not complete", state.rule_id));
                    }
                }
                text
            });
            Ok(exit)
        }
        Some(AuditCommand::History { limit }) => {
            store.open()?;
            let project = todo_core::IntelligenceProject::discover(root)?;
            let runs = todo_core::list_audit_runs(&store, &project.project_key, *limit as u32)?;
            emit(cli, "todo.audit-history.v1", &runs, |runs| {
                if runs.is_empty() {
                    return "没有审计历史。".to_string();
                }
                runs.iter()
                    .map(|run| {
                        format!(
                            "{}  {}  {}  findings={}  {}/{}",
                            run.id,
                            run.state,
                            run.scope,
                            run.findings_count,
                            run.trigger,
                            run.started_at
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(0)
        }
        Some(AuditCommand::Show { run_id }) => {
            store.open()?;
            let detail = todo_core::get_audit_run(&store, run_id)?
                .ok_or_else(|| Error::InvalidAlignment(format!("unknown audit run `{run_id}`")))?;
            emit(cli, "todo.audit-show.v1", &detail, |detail| {
                let mut text = format!(
                    "{}  {}  exit={}  findings={}  snapshot={}",
                    detail.run.id,
                    detail.run.state,
                    detail
                        .run
                        .exit_code
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "-".into()),
                    detail.run.findings_count,
                    detail.run.snapshot_id
                );
                for finding in &detail.findings {
                    text.push_str(&format!(
                        "\n  {} [{}] {} ({})",
                        finding.rule_id,
                        finding.severity.as_str(),
                        finding.message,
                        finding.status
                    ));
                }
                for reason in &detail.run.partial_reasons {
                    text.push_str(&format!("\n  partial: {reason}"));
                }
                text
            });
            Ok(0)
        }
        Some(AuditCommand::Rules) => {
            let specs = todo_core::AuditEngine::builtin().specs();
            emit(cli, "todo.audit-rules.v1", &specs, |specs| {
                specs
                    .iter()
                    .map(|spec| {
                        format!(
                            "{}  {}  {}  reads={}",
                            spec.id,
                            spec.severity.as_str(),
                            spec.title,
                            spec.reads.join(", ")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(0)
        }
        Some(AuditCommand::Prompt { run }) => {
            store.open()?;
            let detail = latest_or_run(&store, root, run.as_deref())?;
            let profile = todo_core::load_profile(root)?;
            let prompt = todo_core::build_review_prompt(
                &profile,
                &detail.run.snapshot_id,
                &detail.run.ruleset_digest,
                &detail.findings,
            )?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "schema": "todo.audit.prompt.v1",
                        "ok": true,
                        "data": {"run_id": detail.run.id, "prompt": prompt}
                    })
                );
            } else {
                println!("{prompt}");
            }
            Ok(0)
        }
        Some(AuditCommand::Review { file, run }) => {
            store.open()?;
            let detail = latest_or_run(&store, root, run.as_deref())?;
            let known: HashSet<String> = detail.findings.iter().map(|f| f.id.clone()).collect();
            match todo_core::parse_review_file(root, file, &known) {
                Ok(document) => {
                    let data = serde_json::json!({
                        "run_id": detail.run.id,
                        "reviewer": document.reviewer,
                        "claims": document.claims.len(),
                    });
                    emit(cli, "todo.audit.review.v1", &data, |data| {
                        format!(
                            "review 已校验：{} claims，run {}；未写入 Finding。",
                            data["claims"], data["run_id"]
                        )
                    });
                    Ok(0)
                }
                Err(error) => {
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::json!({
                                "schema": "todo.audit.review.v1",
                                "ok": false,
                                "error": {"code": 7, "message": error.to_string()}
                            })
                        );
                    } else {
                        eprintln!("review 无法完整校验（exit 7）：{error}");
                    }
                    Ok(7)
                }
            }
        }
        Some(AuditCommand::Gc { keep, days }) => {
            store.open()?;
            let project = todo_core::IntelligenceProject::discover(root)?;
            let report = todo_core::gc_all(&store, &project.project_key, *keep, *days)?;
            emit(cli, "todo.audit-gc.v1", &report, |report| {
                format!(
                    "删除 snapshot {} 个、evidence copy {} 个；保留 snapshot（引用 {}、近期 {}）、evidence（pinned {}、未过期 {}）。",
                    report.snapshots.deleted.len(),
                    report.evidence.deleted.len(),
                    report.snapshots.kept_referenced,
                    report.snapshots.kept_recent,
                    report.evidence.kept_pinned,
                    report.evidence.kept_unexpired
                )
            });
            Ok(0)
        }
    }
}

fn latest_or_run(
    store: &todo_core::IntelligenceStore,
    root: &Path,
    run: Option<&str>,
) -> Result<todo_core::AuditRunDetail, Error> {
    let run_id = match run {
        Some(id) => id.to_string(),
        None => {
            let project = todo_core::IntelligenceProject::discover(root)?;
            let runs = todo_core::list_audit_runs(store, &project.project_key, 1)?;
            runs.into_iter().next().map(|run| run.id).ok_or_else(|| {
                Error::InvalidAlignment("还没有审计运行；先运行 todo audit".into())
            })?
        }
    };
    todo_core::get_audit_run(store, &run_id)?
        .ok_or_else(|| Error::InvalidAlignment(format!("unknown audit run `{run_id}`")))
}

// ── Session & docs commands ─────────────────────────────────────────────────

fn parse_validation(raw: &[String]) -> Result<Vec<todo_core::ValidationEntry>, Error> {
    raw.iter()
        .map(|entry| {
            let parts: Vec<&str> = entry.splitn(3, '|').collect();
            if parts.len() != 3 {
                return Err(Error::InvalidAlignment(format!(
                    "validation 项必须是 `command|result|evidence`：{entry}"
                )));
            }
            Ok(todo_core::ValidationEntry {
                command: parts[0].trim().to_string(),
                result: parts[1].trim().to_string(),
                evidence: parts[2].trim().to_string(),
            })
        })
        .collect()
}

fn session_begin_cmd(cli: &Cli, root: Option<&Path>, goal: &str) -> Result<u8, Error> {
    let summary = todo_core::session_begin(root.unwrap_or_else(|| Path::new(".")), goal)?;
    emit(cli, "todo.session.v1", &summary, |summary| {
        format!("会话 {} 已开始：{}", summary.id, summary.goal)
    });
    Ok(0)
}

#[allow(clippy::too_many_arguments)]
fn session_finish_cmd(
    cli: &Cli,
    root: Option<&Path>,
    completed: &[String],
    decisions: &[String],
    validation: &[String],
    unresolved: &[String],
    next: &[String],
    task_ids: &[String],
    context: Option<&str>,
) -> Result<u8, Error> {
    let input = todo_core::SessionFinishInput {
        completed: completed.to_vec(),
        decisions: decisions.to_vec(),
        validation: parse_validation(validation)?,
        unresolved: unresolved.to_vec(),
        next_actions: next.to_vec(),
        task_ids: task_ids.to_vec(),
        context_for_next: context.unwrap_or_default().to_string(),
    };
    let root = root.unwrap_or_else(|| Path::new("."));
    let summary = todo_core::session_finish(root, &input)?;
    emit(cli, "todo.session.v1", &summary, |summary| {
        format!(
            "会话 {} 已完成；下一步：{}",
            summary.id,
            summary.next_actions.join("；")
        )
    });
    // Session Finish creates an audit snapshot; audit failure never rolls back
    // the session record (audit-spec §4.2).
    match todo_core::IntelligenceStore::global() {
        Ok(store) => {
            let context = todo_core::AuditContext::for_root(root)
                .with_trigger(todo_core::AuditTrigger::Session)
                .with_scope(todo_core::AuditScope::Incremental);
            if let Err(error) = todo_core::run_audit_context(&store, &context) {
                eprintln!("warning: session audit snapshot failed: {error}");
            }
        }
        Err(error) => eprintln!("warning: session audit store unavailable: {error}"),
    }
    Ok(0)
}

fn session_interrupt_cmd(cli: &Cli, root: Option<&Path>) -> Result<u8, Error> {
    let summary = todo_core::session_interrupt(root.unwrap_or_else(|| Path::new(".")))?;
    emit(cli, "todo.session.v1", &summary, |summary| {
        format!("会话 {} 已标记为 {}", summary.id, summary.status)
    });
    Ok(0)
}

fn session_list_cmd(cli: &Cli, root: Option<&Path>) -> Result<u8, Error> {
    let summaries = todo_core::session_list(root.unwrap_or_else(|| Path::new(".")))?;
    emit(cli, "todo.session-list.v1", &summaries, |summaries| {
        summaries
            .iter()
            .map(|summary| format!("{}  {}  {}", summary.id, summary.status, summary.goal))
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(0)
}

fn session_resume_cmd(cli: &Cli, root: Option<&Path>) -> Result<u8, Error> {
    let resumed = todo_core::session_resume(root.unwrap_or_else(|| Path::new(".")))?;
    if !cli.json {
        print!("{}", resumed.summary_markdown);
        if !resumed.outstanding.is_empty() {
            println!("\n待续：{}", resumed.outstanding.join("；"));
        }
        if !resumed.linked_tasks.is_empty() {
            println!("\n关联任务：");
            for task in &resumed.linked_tasks {
                if task.found {
                    println!(
                        "- {} {}（{}）",
                        task.id,
                        if task.completed {
                            "✓ 已完成"
                        } else {
                            "○ 未完成"
                        },
                        task.column.as_deref().unwrap_or("-")
                    );
                } else {
                    println!("- {}（未在根 TODO.md 找到）", task.id);
                }
            }
        }
        return Ok(0);
    }
    emit(cli, "todo.session-resume.v1", &resumed, |_| String::new());
    Ok(0)
}

fn docs_validate_cmd(cli: &Cli, root: Option<&Path>) -> Result<u8, Error> {
    let findings = todo_core::docs_validate(root.unwrap_or_else(|| Path::new(".")))?;
    let data: Vec<&todo_core::DocsFinding> = findings.iter().collect();
    emit(cli, "todo.docs.v1", &data, |findings| {
        findings
            .iter()
            .map(|finding| {
                format!(
                    "{:?} {}: {}{}",
                    finding.severity,
                    finding.rule,
                    finding.message,
                    finding
                        .file
                        .as_deref()
                        .map(|file| format!("（{file}）"))
                        .unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(u8::from(todo_core::docs_validate_blocking(&findings)) * 6)
}

fn contract_check(cli: &Cli, root: Option<&Path>) -> Result<u8, Error> {
    let root = root.unwrap_or_else(|| Path::new("."));
    let loaded = match todo_core::load_contract(root) {
        Ok(loaded) => loaded,
        // A present-but-broken contract is still reportable evidence, not a crash.
        Err(error) => {
            emit(
                cli,
                "todo.contract.v1",
                ContractCliData {
                    contract_path: error_path(&error).unwrap_or_default(),
                    enforcement: "guided".into(),
                    findings: vec![ContractFindingData {
                        rule: "VPC001".into(),
                        severity: "error".into(),
                        message: error.to_string(),
                        path: error_path(&error),
                    }],
                },
                |_| format!("error: {error}"),
            );
            return Ok(6);
        }
    };
    let report = todo_core::check_contract(
        loaded.as_ref().map(|(path, _)| path.as_path()),
        loaded.as_ref().map(|(_, contract)| contract),
        root,
    );
    let code = if report.blocking() { 6 } else { 0 };
    emit(
        cli,
        "todo.contract.v1",
        ContractCliData {
            contract_path: report
                .contract_path
                .clone()
                .unwrap_or_else(|| ".virgo/project.yaml".into()),
            enforcement: serde_variant(&report.enforcement),
            findings: report
                .findings
                .iter()
                .map(|finding| ContractFindingData {
                    rule: finding.rule.into(),
                    severity: serde_variant(&finding.severity),
                    message: finding.message.clone(),
                    path: finding.path.clone(),
                })
                .collect(),
        },
        |data| {
            if data.findings.is_empty() {
                format!(
                    "contract ok: {} ({})",
                    data.contract_path,
                    if data.enforcement == "enforced" {
                        "enforced"
                    } else if data.enforcement == "observe" {
                        "observe"
                    } else {
                        "guided"
                    }
                )
            } else {
                data.findings
                    .iter()
                    .map(|finding| {
                        let location = finding
                            .path
                            .as_deref()
                            .map(|path| format!(" ({path})"))
                            .unwrap_or_default();
                        format!(
                            "{} [{}]: {}{}",
                            finding.rule, finding.severity, finding.message, location
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        },
    );
    Ok(code)
}

fn serde_variant(value: &impl serde::Serialize) -> String {
    // Serialize a unit enum variant to its serde string form.
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn error_path(error: &Error) -> Option<String> {
    match error {
        Error::InvalidConfiguration { path, .. } | Error::Io { path, .. } => {
            Some(path.display().to_string())
        }
        _ => None,
    }
}

#[derive(Serialize)]
struct ContractCliData {
    contract_path: String,
    enforcement: String,
    findings: Vec<ContractFindingData>,
}

#[derive(Serialize)]
struct ContractFindingData {
    rule: String,
    severity: String,
    message: String,
    path: Option<String>,
}

fn lint(cli: &Cli, path: &Path) -> Result<u8, Error> {
    if !path.exists() {
        return Err(Error::NotTaskFile);
    }
    let mut issues = Vec::new();
    let raw = fs::read_to_string(path).map_err(|source| todo_io(path, source))?;
    match todo_core::parse(raw) {
        Ok(document) => {
            for id in document.duplicate_ids() {
                let line = document
                    .tasks
                    .iter()
                    .filter(|task| task.id.as_deref() == Some(id.as_str()))
                    .nth(1)
                    .map(|task| {
                        document.source.as_bytes()[..task.line_range.start]
                            .iter()
                            .filter(|byte| **byte == b'\n')
                            .count()
                            + 1
                    });
                issues.push(LintIssue {
                    severity: "error",
                    code: "duplicate-id",
                    line,
                    message: format!("duplicate task ID `{id}` violates global uniqueness"),
                });
            }
            for item in document.unrecognized_task_like_lines {
                issues.push(LintIssue {
                    severity: "warning",
                    code: "nonstandard-checkbox",
                    line: Some(item.line),
                    message: format!(
                        "line {} looks like a task but uses a nonstandard checkbox",
                        item.line
                    ),
                });
            }
        }
        Err(error) => issues.push(LintIssue {
            severity: "error",
            code: "invalid-document",
            line: None,
            message: error.to_string(),
        }),
    }
    let code = if issues.is_empty() { 0 } else { 6 };
    emit(cli, "todo.lint.v1", LintData { issues }, |data| {
        if data.issues.is_empty() {
            "no issues".into()
        } else {
            data.issues
                .iter()
                .map(|issue| format!("{}: {}", issue.code, issue.message))
                .collect::<Vec<_>>()
                .join("\n")
        }
    });
    Ok(code)
}

fn reconcile(
    cli: &Cli,
    path: &Path,
    apply: bool,
    semantic: bool,
    opted_out: bool,
) -> Result<u8, Error> {
    let document = load(path)?;
    let options = ReconcileOptions { semantic };
    let llm = if semantic {
        LlmSemanticReconciler::from_env()?
    } else {
        None
    };
    let reconciler = Reconciler::new(".");
    let mut report = match llm.as_ref() {
        Some(llm) => reconciler
            .with_semantic(llm)
            .reconcile(&document, &options)?,
        None => reconciler.reconcile(&document, &options)?,
    };
    // A configured provider that never runs is the dangerous case: the operator set
    // TODO_LLM_* expecting semantic judgement, so a bare exit 0 would read as "the
    // task text was checked against the code". Staying silent here only makes sense
    // when the caller explicitly said --no-semantic and knows that layer is off.
    if !semantic && !opted_out && LlmSemanticReconciler::is_configured() {
        report.checks_skipped.push(
            "semantic check skipped: a provider is configured but --semantic was not passed".into(),
        );
    }
    let applicable = report
        .confirmed
        .iter()
        .filter(|finding| finding.suggested_change.is_some())
        .count();
    let findings_requiring_manual_action =
        report.confirmed.len() + report.suspected.len() - applicable;
    let mut applied = 0;
    if apply && applicable > 0 {
        let writer = LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms));
        writer.update_labeled("reconcile-apply", |current| {
            // Semantic findings are always suspected and never auto-applied. Re-run
            // only structural checks while holding the file lock.
            let fresh =
                Reconciler::new(".").reconcile(current, &ReconcileOptions::structural_only())?;
            let changes: Vec<_> = fresh
                .confirmed
                .into_iter()
                .filter_map(|finding| finding.suggested_change)
                .collect();
            applied = changes.len();
            Ok(changes)
        })?;
    }
    // Findings outrank an incomplete run: if something concrete was found the caller
    // already has work to do. But "nothing found" while a layer never ran must not
    // report success, or a shallow-clone CI job reads an unfinished inspection as a
    // clean bill of health.
    let code = if report.has_findings() {
        6
    } else if report.incomplete() {
        7
    } else {
        0
    };
    emit(
        cli,
        "todo.reconcile.v2",
        ReconcileData {
            report,
            applied,
            findings_requiring_manual_action,
        },
        reconcile_human,
    );
    Ok(code)
}

fn reconcile_human(data: &ReconcileData) -> String {
    let report = &data.report;
    let mut sections = Vec::new();

    if report.has_findings() {
        sections.push(
            report
                .confirmed
                .iter()
                .map(|finding| format!("confirmed: {}", finding.judgment))
                .chain(
                    report
                        .suspected
                        .iter()
                        .map(|finding| format!("suspected: {}", finding.judgment)),
                )
                .collect::<Vec<_>>()
                .join("\n"),
        );
    } else if report.incomplete() {
        // Never the bare "no findings" line when a layer was skipped: that sentence
        // reads as "checked and clean" and is exactly the claim we cannot make.
        sections.push("no findings from the checks that ran — this run was INCOMPLETE".into());
    } else {
        sections.push("no reconciliation findings (all checks ran)".into());
    }

    for reason in &report.checks_skipped {
        sections.push(format!("NOT CHECKED: {reason}"));
    }

    sections.push(format!(
        "applied {}, {} finding(s) need manual judgment, {} check(s) did not run",
        data.applied,
        data.findings_requiring_manual_action,
        report.checks_skipped.len()
    ));
    sections.join("\n")
}

fn policy(cli: &Cli, path: &Path, requested: Option<CompletionPolicy>) -> Result<u8, Error> {
    let document = match requested {
        Some(policy) => LockedWriter::new(path, Duration::from_millis(cli.lock_timeout_ms))
            .update_labeled("policy", |_| {
                Ok(vec![Change::SetCompletionPolicy { policy }])
            })?,
        None => load(path)?,
    };
    emit(
        cli,
        "todo.policy.v1",
        PolicyData {
            policy: document.completion_policy(),
        },
        |data| data.policy.to_string(),
    );
    Ok(0)
}

fn load(path: &Path) -> Result<todo_core::Document, Error> {
    if !path.exists() {
        Err(Error::NotTaskFile)
    } else {
        parse_file(path)
    }
}
fn projected_views(path: &Path, document: &todo_core::Document) -> Result<Vec<TaskView>, Error> {
    let mut projected: HashMap<_, _> = todo_core::project_document(path, document)?
        .into_iter()
        .map(|task| (task.id.clone(), task))
        .collect();
    Ok(views(document)
        .into_iter()
        .map(|view| {
            let Some(task) = view.id.as_ref().and_then(|id| projected.remove(id)) else {
                return view;
            };
            TaskView {
                id: Some(task.id),
                body: task.body,
                completed: task.completed,
                column: task.column,
                indent_level: task.indent_level,
                parent_id: task.parent_id,
                due: task.due,
                tags: task.tags,
                assignees: task.assignees,
                priority: task.priority,
                order_key: task.order_key,
                dependencies: task.deps,
                progress: task.progress,
                failed_on: task.failed_on,
                note: task.note,
                line: task.line,
            }
        })
        .collect())
}

fn views(document: &todo_core::Document) -> Vec<TaskView> {
    document
        .tasks
        .iter()
        .enumerate()
        .map(|(index, task)| {
            let mut due = None;
            let mut tags = Vec::new();
            let mut assignees = Vec::new();
            let mut priority = None;
            let mut order_key = None;
            let mut dependencies = Vec::new();
            for token in &task.metadata {
                match &token.kind {
                    TokenKind::DueDate(v) => due = Some(v.clone()),
                    TokenKind::Tag(v) => tags.push(v.clone()),
                    TokenKind::Assignee(v) => assignees.push(v.clone()),
                    TokenKind::Priority(v) => priority = Some(*v),
                    TokenKind::Sort(v) => order_key = Some(*v),
                    TokenKind::Dependency(v) => dependencies.push(v.clone()),
                    _ => {}
                }
            }
            TaskView {
                id: task.id.clone(),
                body: task.body.clone(),
                completed: task.completed,
                column: task.column.clone(),
                indent_level: task.indent_level,
                parent_id: task
                    .parent
                    .and_then(|parent| document.tasks[parent].id.clone()),
                due,
                tags,
                assignees,
                priority,
                order_key,
                dependencies,
                progress: task.progress(),
                failed_on: task.failure().map(str::to_string),
                note: task.note.as_ref().map(|note| note.text.clone()),
                line: document.source.as_bytes()[..document.tasks[index].line_range.start]
                    .iter()
                    .filter(|byte| **byte == b'\n')
                    .count()
                    + 1,
            }
        })
        .collect()
}
// ── Knowledge documents (docs/knowledge-editing-spec.md M4) ──────────────────

#[derive(Serialize)]
struct KnowledgeDocumentsData {
    documents: Vec<KnowledgeDocument>,
}

#[derive(Serialize)]
struct KnowledgeHitsData {
    hits: Vec<KnowledgeSearchHit>,
}

#[derive(Serialize)]
struct KnowledgeHistoryData {
    entries: Vec<KnowledgeHistoryEntry>,
}

fn knowledge_store() -> Result<WorkspaceStore, Error> {
    match std::env::var_os("TODO_WORKSPACE_STORE").filter(|value| !value.is_empty()) {
        Some(path) => Ok(WorkspaceStore::new(PathBuf::from(path))),
        None => WorkspaceStore::global(),
    }
}

fn resolve_knowledge_project(store: &WorkspaceStore, selector: &str) -> Result<String, Error> {
    let projects = store.list_projects()?;
    if let Some(project) = projects.iter().find(|project| project.id == selector) {
        return Ok(project.id.clone());
    }
    if let Some(project) = store.find_project_by_path(Path::new(selector))? {
        return Ok(project.id);
    }
    Err(Error::WorkspaceProjectNotFound(selector.to_string()))
}

fn read_save_content(content: &Option<PathBuf>) -> Result<Option<String>, Error> {
    let Some(path) = content else {
        return Ok(None);
    };
    if path.as_path() == Path::new("-") {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|source| Error::Io {
                path: PathBuf::from("<stdin>"),
                source,
            })?;
        return Ok(Some(text));
    }
    fs::read_to_string(path)
        .map(Some)
        .map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })
}

fn parse_frontmatter_edits(values: &[String]) -> Result<Vec<KnowledgeFrontmatterEdit>, Error> {
    values
        .iter()
        .map(|pair| {
            let (key, value) = pair.split_once('=').ok_or_else(|| {
                Error::InvalidAlignment(format!("frontmatter 需要 key=value: {pair}"))
            })?;
            if key.is_empty() {
                return Err(Error::InvalidAlignment(format!(
                    "frontmatter 键不能为空: {pair}"
                )));
            }
            Ok(KnowledgeFrontmatterEdit {
                key: key.to_string(),
                value: value.to_string(),
            })
        })
        .collect()
}

fn knowledge_save_human(result: &KnowledgeSaveResult) -> String {
    match result.history_version {
        Some(version) => format!(
            "已保存 {}（还原点 v{version}）",
            result.document.relative_path
        ),
        None => format!("无改动：{}", result.document.relative_path),
    }
}

fn knowledge_documents_human(data: &KnowledgeDocumentsData) -> String {
    data.documents
        .iter()
        .map(|document| {
            let tombstone = if document.tombstone {
                " [已删除]"
            } else {
                ""
            };
            format!(
                "{}  {}  {}{}",
                document.relative_path, document.title, document.logical_type, tombstone
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn knowledge_hits_human(data: &KnowledgeHitsData) -> String {
    data.hits
        .iter()
        .map(|hit| format!("{}: {}", hit.document.relative_path, hit.snippet))
        .collect::<Vec<_>>()
        .join("\n")
}

fn knowledge_history_human(data: &KnowledgeHistoryData) -> String {
    data.entries
        .iter()
        .map(|entry| {
            format!(
                "v{:06}  {}  {}  {}B  {}",
                entry.version, entry.at, entry.op, entry.bytes, entry.relative_path
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn knowledge_diff_human(diff: &TextDiff) -> String {
    let mut lines = Vec::new();
    for hunk in &diff.hunks {
        let (prefix, line) = match hunk.kind {
            DiffKind::Context => (' ', hunk.left_line.or(hunk.right_line)),
            DiffKind::Added => ('+', hunk.right_line),
            DiffKind::Removed => ('-', hunk.left_line),
        };
        lines.push(format!(
            "{prefix}{:>5} {}",
            line.map_or_else(String::new, |line| line.to_string()),
            hunk.text
        ));
    }
    lines.join("\n")
}

fn run_knowledge(cli: &Cli, command: &KnowledgeCommand) -> Result<u8, Error> {
    let store = knowledge_store()?;
    match command {
        KnowledgeCommand::Scan { project } => {
            let project = resolve_knowledge_project(&store, project)?;
            let report: KnowledgeScanReport = store.knowledge_scan(&project)?;
            emit(cli, "todo.knowledge.scan.v1", report, |report| {
                format!(
                    "文档扫描完成：{} 个文件，索引 {} 个，未变 {}，墓碑 {}",
                    report.scanned, report.indexed, report.unchanged, report.tombstoned
                )
            });
        }
        KnowledgeCommand::List { project } => {
            let project = resolve_knowledge_project(&store, project)?;
            let data = KnowledgeDocumentsData {
                documents: store.knowledge_list(&project)?,
            };
            emit(
                cli,
                "todo.knowledge.list.v1",
                data,
                knowledge_documents_human,
            );
        }
        KnowledgeCommand::Search { project, query } => {
            let project = resolve_knowledge_project(&store, project)?;
            let data = KnowledgeHitsData {
                hits: store.knowledge_search(&project, query)?,
            };
            emit(cli, "todo.knowledge.search.v1", data, knowledge_hits_human);
        }
        KnowledgeCommand::Read { document } => {
            let content: KnowledgeDocumentContent = store.knowledge_read(document)?;
            emit(cli, "todo.knowledge.read.v1", content, |content| {
                content.content.clone()
            });
        }
        KnowledgeCommand::Save {
            document,
            base_hash,
            content,
            frontmatter,
        } => {
            let result = match (read_save_content(content)?, frontmatter.is_empty()) {
                (Some(text), true) => store.knowledge_save(document, base_hash, &text)?,
                (None, false) => {
                    let edits = parse_frontmatter_edits(frontmatter)?;
                    store.knowledge_save_frontmatter(document, base_hash, &edits)?
                }
                _ => {
                    return Err(Error::InvalidAlignment(
                        "save 需要 --content 或 --frontmatter（二选一）".to_string(),
                    ));
                }
            };
            emit(cli, "todo.knowledge.save.v1", result, knowledge_save_human);
        }
        KnowledgeCommand::History { document } => {
            let data = KnowledgeHistoryData {
                entries: store.knowledge_history(document)?,
            };
            emit(
                cli,
                "todo.knowledge.history.v1",
                data,
                knowledge_history_human,
            );
        }
        KnowledgeCommand::Diff { document, version } => {
            let diff = store.knowledge_history_diff(document, *version)?;
            emit(cli, "todo.knowledge.diff.v1", diff, knowledge_diff_human);
        }
        KnowledgeCommand::Restore {
            document,
            version,
            base_hash,
            yes,
        } => {
            if !yes {
                let diff = store.knowledge_history_diff(document, *version)?;
                emit(cli, "todo.knowledge.diff.v1", diff, |diff| {
                    format!(
                        "{}\n\n未写入；确认后加 --yes 恢复。",
                        knowledge_diff_human(diff)
                    )
                });
            } else {
                let result = store.knowledge_restore(document, *version, base_hash)?;
                emit(
                    cli,
                    "todo.knowledge.restore.v1",
                    result,
                    knowledge_save_human,
                );
            }
        }
        KnowledgeCommand::Confirm {
            document,
            logical_type,
        } => {
            let confirmed: KnowledgeDocument = store.knowledge_confirm(document, logical_type)?;
            emit(cli, "todo.knowledge.confirm.v1", confirmed, |confirmed| {
                format!("{}  →  {}", confirmed.relative_path, confirmed.logical_type)
            });
        }
    }
    Ok(0)
}

fn emit<T: Serialize>(cli: &Cli, schema: &'static str, data: T, human: impl FnOnce(&T) -> String) {
    if cli.json {
        println!(
            "{}",
            serde_json::to_string(&Envelope {
                schema,
                ok: true,
                data
            })
            .unwrap()
        );
    } else {
        let value = human(&data);
        if !value.is_empty() {
            println!("{value}");
        }
    }
}
fn emit_error(cli: &Cli, error: &Error) {
    if cli.json {
        println!(
            "{}",
            serde_json::json!({"schema":"todo.error.v1","ok":false,"error":{"code":error_code(error),"message":error.to_string()}})
        );
    } else {
        eprintln!("error: {error}");
    }
}
fn error_code(error: &Error) -> u8 {
    match error {
        Error::NotTaskFile => 3,
        // A host record that breaks the contract is a usage error, not a runtime one.
        Error::InvalidAiFeed(_) => 2,
        Error::LockTimeout { .. } => 4,
        Error::ConcurrentModification => 5,
        _ => 1,
    }
}
fn human_task(task: &TaskView) -> String {
    // Partial state is shown inline: a human reading `[ ] body` alone would read a
    // 60%-done task with a failed attempt as untouched work.
    let mut suffix = String::new();
    if let Some(percent) = task.progress {
        suffix.push_str(&format!(" ◐{percent}%"));
    }
    if let Some(date) = &task.failed_on {
        suffix.push_str(&format!(" ⚠failed {date}"));
    }
    let note = task
        .note
        .as_deref()
        .map(|text| format!("\n      ↳ {text}"))
        .unwrap_or_default();
    format!(
        "{} [{}] {}{suffix}{note}",
        if task.completed { "x" } else { " " },
        task.id.as_deref().unwrap_or("no-id"),
        task.body
    )
}
fn valid_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
}
fn adopt_source(source: &str) -> Result<String, Error> {
    let (frontmatter, body) = split_plain_frontmatter(source);
    let mut out = match frontmatter {
        Some(frontmatter) => {
            let mut adopted = String::from("---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n  - {id: doing, name: Doing}\n  - {id: done, name: Done, type: done}\n");
            adopted.push_str(frontmatter);
            adopted.push_str("---\n\n## Todo\n");
            adopted
        }
        None => String::from(
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n  - {id: doing, name: Doing}\n  - {id: done, name: Done, type: done}\n---\n\n## Todo\n",
        ),
    };
    let mut existing = HashSet::new();
    let mut fence: Option<(u8, usize)> = None;
    for line in body.split_inclusive('\n') {
        let content = line.trim_end_matches(['\r', '\n']);
        let trimmed = content.trim_start_matches([' ', '\t']);
        let fence_byte = trimmed
            .as_bytes()
            .first()
            .copied()
            .filter(|byte| matches!(byte, b'`' | b'~'));
        let fence_len = trimmed
            .bytes()
            .take_while(|byte| Some(*byte) == fence_byte)
            .count();

        if let Some((byte, minimum)) = fence {
            if Some(byte) == fence_byte
                && fence_len >= minimum
                && trimmed[fence_len..].trim().is_empty()
            {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if fence_len >= 3 {
            fence = Some((
                fence_byte.expect("a non-zero fence has a delimiter"),
                fence_len,
            ));
            out.push_str(line);
            continue;
        }

        if trimmed.starts_with("## ") {
            // A single Todo section keeps every adopted task actionable without
            // guessing workflow semantics from arbitrary heading names.
            out.push_str("### ");
            out.push_str(trimmed.trim_start_matches("## "));
            out.push_str(&line[content.len()..]);
            continue;
        }
        if (trimmed.starts_with("- [ ]")
            || trimmed.starts_with("- [x]")
            || trimmed.starts_with("- [X]"))
            && !line.contains("<!--t:")
        {
            let ending = if line.ends_with('\n') { "\n" } else { "" };
            out.push_str(content);
            let id = generate_task_id(&existing)?;
            existing.insert(id.clone());
            out.push_str(&format!(" <!--t:{id}-->{ending}"));
        } else {
            out.push_str(line);
        }
    }
    out.push_str("\n## Doing\n\n## Done\n");
    Ok(out)
}

fn split_plain_frontmatter(source: &str) -> (Option<&str>, &str) {
    let Some(after_opening) = source.strip_prefix("---\n") else {
        return (None, source);
    };
    let Some(closing) = after_opening.find("\n---\n") else {
        return (None, source);
    };
    let frontmatter_end = closing + 1;
    let body_start = closing + "\n---\n".len();
    (
        Some(&after_opening[..frontmatter_end]),
        &after_opening[body_start..],
    )
}
fn todo_io(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_modification_uses_exit_code_five() {
        assert_eq!(error_code(&Error::ConcurrentModification), 5);
    }
}
