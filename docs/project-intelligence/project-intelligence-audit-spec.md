# Project Intelligence v1 — Audit Specification

- 状态：Phase 1G CLI/Desktop/Serve 已接 AuditContext；自动 watcher 与 completion gate 未接
- 版本：v1.1-draft
- 关联：[architecture](project-intelligence-architecture.md) · [data-model](project-intelligence-data-model.md) · [rule-spec](project-intelligence-rule-spec.md) · [evidence-spec](project-intelligence-evidence-spec.md) · [migration-plan](project-intelligence-migration-plan.md) · [adr](project-intelligence-adr.md)
- 决策标记：`Confirmed` / `Proposed Default` / `Open` / `Deferred`

## 1. 范围

本规范定义审计执行上下文、输入清单、Snapshot/AuditRun、规则执行、增量与全量回退、触发、退出码、CLI/Serve/Desktop 错误语义、外部 Agent 协议与保留/GC。

不定义：具体规则算法（见 rule-spec）、证据字段细节（见 evidence-spec）、数据库 DDL（见 data-model）。

## 2. AuditContext

目标类型（`Confirmed`，Q43；实现待 Phase 1）：

```rust
pub struct AuditContext {
    pub project_root: PathBuf,          // 唯一审计根
    pub task_sources: Vec<PathBuf>,     // 明确登记的任务源
    pub audit_scope: AuditScope,        // full | incremental | path
    pub trigger: AuditTrigger,          // manual | session | audit_run
}
```

规则：

- `project_root` 是唯一审计根；Task Source 不得被当作独立 Project。
- `task_sources` 默认 `TODO.md` + `TODO.archive.md`；可选扩展来自 `acceptance.yaml` 的 `task_sources`。
- CLI 仅 `todo audit` 使用 AuditContext；`list/next` 等命令保持现有单文件行为（`crates/todo-cli/src/main.rs:614`）。
- Desktop 不得自行决定多源语义；Serve 不得仅凭 `.` 推断全部范围。
- 最终都进入同一个 Audit Engine。

## 3. Audit Input Manifest

### 3.1 组成

固定控制输入（始终纳入）：

- `.virgo/project.yaml`
- `.virgo/acceptance.yaml`
- `.virgo/roadmap.yaml`
- `.virgo/sessions/**`
- `TODO.md`
- `TODO.archive.md`
- 审计规则自身声明的配置文件

规则声明输入：每条规则 `reads`（项目根相对 glob）与 `excludes`。

### 3.2 规则

- Gitignored 默认排除；规则显式 `reads` 可覆盖普通 gitignore，但**不能覆盖敏感文件拒绝策略**（`Confirmed`，Q39）。
- `.env`、私钥、凭据目录：只记录 `sha256`/大小/存在状态，不保存正文。
- 大文件/二进制：记录 `excluded`/`unsupported` 状态，不静默丢弃。
- 文件不存在必须显式记录 `exists=false`，区分“文件没有”与“没有扫描”。
- Manifest 是 Snapshot 的一部分；`content_digest` 基于完整规范化 Manifest，不基于 Knowledge FTS 内容。

### 3.3 容量与完整性（`Confirmed`，D1）

| 项 | 上限 |
|---|---|
| Manifest 文件数 | 2,000 |
| Manifest 总输入 | 64 MiB |
| 单文件读取 | 2 MiB |
| Review 文件 | 1 MiB |
| Evidence Copy 单文件 / 单次 / 单次文件数 | 512 KiB / 8 MiB / 256 |

超限：标 `partial`，写原因，`exit 7`；不得静默截断后报告通过。Knowledge Scan 现有的 2,000 文件/512 KiB 限制（`crates/todo-core/src/knowledge.rs:23-24`）不是 Audit Input 的限制。

## 4. 触发与 Snapshot

### 4.1 触发（`Confirmed`，Q22/Q46/Q47）

| 触发 | 行为 |
|---|---|
| `manual` | 用户明确发起完整审计/扫描；创建 Snapshot |
| `session` | Session Finish 后创建 Snapshot |
| `audit_run` | Audit Run 开始时创建 Snapshot |
| `auto` | UI 自动刷新/知识索引更新：只更新派生索引，**不创建 Snapshot** |

不接入 Watcher 自动快照、Git commit hook、定时任务。

### 4.2 Session Finish 顺序（`Confirmed`，Q46）

1. Session Begin 记录起始 HEAD（当前 `begin` 未记录，`crates/todo-core/src/session.rs:85-118`）。
2. Finish 读取结束 HEAD 与工作区状态。
3. 写 Session 记录（先写）。
4. 捕获包含该 Finish 记录的 Snapshot。
5. 关联 Snapshot 与 Session。

失败语义：Session 写失败不生成“成功”Snapshot；Snapshot 失败不回滚已写 Session，标 `partial`。

### 4.3 Snapshot

字段与状态见 [data-model](project-intelligence-data-model.md) §3：`complete / partial / failed`；记录 `head`、`worktree_clean`、`dirty_paths`、`input_manifest_digest`、`content_digest`、`state_reasons`。

- Snapshot 不是 Knowledge FTS 全文备份，也不是项目源码副本。
- 非 Git 项目：`head=null`，`worktree_clean=null`；内容规则用 SHA-256。
- 默认为最近 50 条或 90 天；被 AuditRun 引用者不清理。

## 5. AuditRun 与规则状态

### 5.1 AuditRun

绑定：`snapshot_id`、`ruleset_snapshot_id` + `ruleset_digest`、`head`、`worktree_clean`、`dirty_paths`、`scope`、`trigger`、`tool_version`、`input_manifest_digest`、`started_at/finished_at`、`exit_code`、`state(success|partial|failed)`、`report_json`。

- 审计历史永久保留；不支持自动删除。
- 旧 run 缺 ruleset 快照：标 `legacy`，禁止与新 run 严格 diff。
- 被引用的 Snapshot/Ruleset 不可 GC。

### 5.2 规则状态

每条规则写 `audit_rule_states`：

| 状态 | 含义 |
|---|---|
| `executed` | 已执行 |
| `skipped` | 明确跳过 |
| `errored` | 失败 |
| `partial` | 不完整 |

`complete = executed && 全部 reads 成功 && 无截断 && 无依赖 skipped && 无输入超限`。

- `executed` 不等于 `complete`。
- 规则级 partial 与 AuditRun 级 partial 分开。
- 未执行/不完整规则不得视为通过。

### 5.3 完整性

AuditRun `success` 仅当所有必执行规则 `complete`；任一 `partial/errored/skipped` → `partial` 并写 `partial_reasons`；关键输入不可读/崩溃 → `failed`。

## 6. 增量审计

### 6.1 基线

采用三者并用（`Confirmed`，Q33/Q39）：

1. 上次成功 AuditRun 的逐文件 SHA-256 + `audit_head`。
2. `git diff --name-only <audit_head>..HEAD`（提交区间候选）。
3. `git status --porcelain`（工作区/未跟踪候选）。

主判据是逐文件内容指纹；diff 只用于发现候选。删除文件、rename（需 `--name-status` 扩展）、未跟踪文件必须纳入候选。非 Git 项目退化为全量。

### 6.2 规则声明

- `reads` 必须声明输入；缺失则强制全量。
- `scope: repo` 强制全量。
- `depends_on` 必须无环；被依赖规则 skipped → 依赖者 `skipped`/`partial`，不得 `complete`。
- 反向索引 `HashMap<PathBuf, Vec<RuleId>>` 由 `resolve_rules` 构建；索引可重建，不单独持久化为权威。
- Ruleset Digest 变化 → 全量重审（或至少重审受影响规则；v1 保守全量）。

### 6.3 全量回退

以下必须全量：

- 无有效基线/首次审计。
- 规则缺 `reads`、`scope=repo`。
- 非 Git、shallow、partial 状态无法可靠识别。
- untracked/dirty 超出声明范围。
- Ruleset Digest 变化。
- glob 零命中且无法证明无需执行。
- watcher 丢失事件（watcher 只优化性能，不作为正确性来源）。
- 文件删除/rename 无法归类。
- Manifest 超限或输入不可读。

### 6.4 等价性

相同 Snapshot、Ruleset、项目状态下：**增量结果必须等于全量结果**。比较：

- Finding ID / 稳定匹配键
- rule_id、severity、evidence、verdict
- Completion Gate 结果
- 规则状态与 partial 原因

验收见 [test-plan](project-intelligence-test-plan.md)。

## 7. 退出码与错误语义

### 7.1 矩阵（`Confirmed`，Q36）

| 命令 | 模式/状态 | exit |
|---|---|---|
| Audit / Contract Check | Observe，非 VPC001 | 0 |
| Audit / Contract Check | Observe，VPC001 | 6 |
| Audit / Contract Check | Guided / Enforced | 6 |
| Audit / Scan | partial / failed | 7 |
| Completion Mutation | Observe / Guided | 0 |
| Completion Mutation | Enforced，未违反门禁 | 0 |
| Completion Mutation | Enforced，违反门禁 | 6 |

优先级：阻断 Finding `6` > 不完整 `7` > 成功 `0`；JSON 必须保留 `partial` 状态与原因。VPC001 在任何模式都 6。

### 7.2 Serve

- 审计/完成门禁的结构化错误：HTTP `422`（不是 `409`；`409` 会触发前端冲突自动刷新，见 `apps/desktop/src/lib/desktop.ts:613`）。
- 并发冲突仍为 `409`（现有语义）。
- 错误体包含：`code`、`message`、`rule_id`、`path`、`line`、`state`、`partial_reasons`。

### 7.3 Desktop

- 返回可展示的结构化错误，而不是纯文本前缀；至少含 rule_id/path/line。
- 拖入 Done、勾选完成、SetCompleted/MoveTask 走同一 `completion_gate`（现有 `crates/todo-core/src/desktop.rs:398-449,501-558`）。
- 拒绝写入：零任务文件写入、零 History。

### 7.4 Hooks

- 必须保留 exit 7 的诊断输出（当前 `crates/todo-cli/src/hooks.rs:442` 只接受 0/6，丢弃 7）。
- 7 表示“未完成审计”，不得显示为干净结果。

## 8. CLI 与 Agent 协议

规划命令（`Confirmed` 方向，Phase 5 实现）：

```text
todo audit                  # 默认增量（Proposed Default）；无基线则全量
todo audit --full
todo audit --incremental
todo audit history
todo audit show <run-id>
todo audit finding <finding-id>
todo audit export <run-id>
todo audit rules
todo audit prompt
todo audit review <review-file>
todo audit gc
```

### 8.1 Prompt

- 导出：run/snapshot id、规则定义与限制、审计范围、证据格式、容量、禁止事项。
- 只读任务；不包含可执行写入指令。
- 协议：`todo.audit.prompt.v1`。

### 8.2 Review

- 输入：外部 Agent 的结构化结果（`todo.audit.review.v1`）。
- 本地校验：rule_id、路径、行区间、逐字引文、SHA-256、blob、Snapshot。
- Agent 不得直接赋 `Verified`/`Resolved`；最终等级由本地引擎决定。
- Review 文件默认 1 MiB；上下文变化降级 Suspected/Stale。
- 退出码：接受 `0`；有阻断结论 `6`；无法完整校验 `7`。

## 9. 保留与 GC

| 数据 | 策略 |
|---|---|
| Snapshot | 50 条或 90 天；被引用不清理 |
| AuditRun | 永久保留 |
| Ruleset Snapshot | 被引用永久；无引用默认保留 |
| Finding / Evidence 元数据 | 永久 |
| Evidence Copy 正文 | 90 天；pin 可延长 |
| Retention Log | 追加式保留 |

- 仅 `todo audit gc` 显式清理；不建定时器。
- 先查 `audit_runs.snapshot_id` / `ruleset_snapshot_id` / `evidence.pinned`，再删。
- 清理写入 `retention_log`；被引用者拒绝删除并报告。
- 项目删除后 Snapshot 标 `orphaned_at`，不级联删除。

## 10. 失败模式

| 情况 | 结果 |
|---|---|
| Knowledge Scan 截断/半状态 | Snapshot `partial`；不建“完整”快照 |
| Session 写失败 | 不建成功 Snapshot；Session 错误上报 |
| Snapshot 失败 | Session 保留；Snapshot `failed`；Audit 不启动或 `failed` |
| Audit 崩溃 | 下次启动将未完成 run 收口为 `failed`；不删除历史 |
| Review 上下文变化 | 证据降级，不直接 Resolved |
| 敏感文件被引用 | 只存 hash；等级 ≤ Suspected |
| TODO 格式高于支持版本 | 审计拒绝，exit 7，不执行、不写入；通用 parser 保持硬失败（D2） |
| 无 Git | 内容规则用 SHA-256；`git_sensitive` 规则 `skipped`/`partial` |

## 11. 代码事实与待核实

已核实：

- 当前无 `audit` 代码/命令/表。
- `knowledge_scan` 无事务，2,000 文件/512 KiB 静默截断（`crates/todo-core/src/knowledge.rs:99-181,23-24,341-343`）。
- `begin` 不记 HEAD（`session.rs:85-118`）；`finish` 记录 changed_files 与 validation（`:121-188`）。
- 前端自动重扫调用同一 `knowledge.scan(projectId)`（`apps/desktop/src/components/ProjectDetailPanel.tsx:186-204`）。
- Git 侧有 `rev-parse`、`log -p/-S`、`status --porcelain`、`cat-file --batch-check`、私有 `diff --name-only`（`crates/todo-core/src/reconcile.rs:531-545`）。
- Desktop/Serve 共用 `DesktopBackend::mutate → apply_intent → LockedWriter`（`desktop.rs:241-267`、`serve.rs:249-256`）；CLI `done` 直接 `LockedWriter`（`main.rs:1514-1565`）。
- CLI exit 7 语义已有先例（`main.rs:37`、reconcile incomplete）。

待核实 / Open：

- `AuditContext` 的 `AuditScope` 是否允许 `path:<rel>` 子范围审计（v1 先 full/incremental）。
- `git diff` rename 检测与 `--name-status` 的具体实现。
- 未完成 AuditRun 的崩溃收口机制（启动扫描 vs 事务）。
- Serve 422 的具体路由与错误 schema 名。
