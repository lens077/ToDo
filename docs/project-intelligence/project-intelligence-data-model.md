# Project Intelligence v1 — Data Model

- 状态：Phase 1A–1G 已实现（库 schema v3）；本文仍为逻辑契约
- 版本：v1.1-draft
- 关联：[architecture](project-intelligence-architecture.md) · [rule-spec](project-intelligence-rule-spec.md) · [evidence-spec](project-intelligence-evidence-spec.md) · [audit-spec](project-intelligence-audit-spec.md) · [adr](project-intelligence-adr.md)
- 说明：本文是逻辑模型与字段契约，不是可执行 DDL。Phase 1 才允许创建数据库。

## 1. 命名与标识

| 标识 | 定义 | 稳定性 | 权威 |
|---|---|---|---|
| `project_key` | 本机 Registry ID（`workspace.sqlite` 的 `projects.id`，12 位 base36） | 本机稳定；relink 保留；删项目后变 orphan | 注册表 |
| `canonical_path` | 项目根标准路径 | 可变化，需显式 relink | 注册表 |
| `contract_project_id` | `.virgo/project.yaml` 的 `project.id` | 随文件 | 项目文件 |
| `snapshot_id` | Snapshot 主键（随机 12 位；当前实现 `snap_` + 12 hex） | 不可变 | 本机库 |
| `ruleset_snapshot_id` | 规则快照主键 | 不可变 | 本机库 |
| `audit_run_id` | AuditRun 主键 | 不可变 | 本机库 |
| `finding_id` | 稳定内容标识（D8）：`"f_" + hex(SHA-256(project_key \x1f rule_id \x1f sub_rule_id \x1f subject_kind \x1f subject_id \x1f path_rel \x1f quote_sha256))[0..20]`；空字段用空串；无 salt | 同一逻辑问题稳定；引文变化产生新 ID（旧记录保留） | 本机库 |
| `evidence_id` | Evidence 主键 | 不可变 | 本机库 |

规则：不得用 `ProjectSnapshot` 作为新结构体名（仓库已有 `project.rs:82` 的 `ProjectSnapshot`）；新类型使用 `KnowledgeSnapshotRecord`/`SnapshotRecord` 等独立名称。

## 2. 项目身份与归属

### 2.1 `projects`（本机映射）

| 字段 | 类型 | 用途 | 权威/派生 |
|---|---|---|---|
| `project_key` | TEXT PK | Registry ID | 权威来自 workspace 注册表；本表是镜像 |
| `canonical_path` | TEXT | 项目根路径 | 镜像 |
| `contract_project_id` | TEXT NULL | Contract 身份 | 镜像 |
| `created_at` / `last_seen_at` | TEXT (UTC ISO-8601) | 生命周期 | 派生 |
| `orphaned_at` | TEXT NULL | 注册表删除后标记 | 派生 |

约束：删除项目不级联删除 Snapshot/AuditRun/Finding；`orphaned_at` 只表示“注册表已无此项目”。relink 只更新 `canonical_path`，保留 `project_key`。

### 2.2 任务映射（Roadmap 权威）

`roadmap.yaml` 是人工意图与映射的权威；本机库只镜像，不反向覆盖。

| 字段 | 类型 | 说明 |
|---|---|---|
| `source_path` | TEXT | `TODO.md` / `TODO.archive.md` 的项目根相对路径 |
| `task_id` | TEXT | 任务 ID（单文件内唯一；跨文件唯一性由检查保证） |
| `goal_id` | TEXT NULL | 关联 Goal |
| `workstream_id` | TEXT NULL | 规划视图；允许空（无主线） |
| `milestone_id` | TEXT NULL | 关联 Milestone |
| `lifecycle` | `active / archived / orphan` | 任务所在源的状态 |
| `completion` | `done / unknown` | 只表达任务完成事实，不推断 |
| `archived_at` | TEXT NULL | 新归档记录写入；历史不明时 NULL，绝不用 mtime 伪造 |
| `evidence_state` | 独立 | 证据状态不并入 completion |

复合键：`(source_path, task_id)`。不得只用 `task_id`。

## 3. Snapshot 与 Input Manifest

### 3.1 `snapshots`

| 字段 | 说明 |
|---|---|
| `id` | 主键 |
| `project_key` | 归属 |
| `canonical_path` | 捕获时路径 |
| `contract_project_id` | 捕获时 Contract ID |
| `captured_at` | UTC |
| `trigger` | `manual / session / audit` |
| `head` | Git HEAD（无 Git 则 NULL） |
| `worktree_clean` | 0/1；NULL 表示无法判定 |
| `dirty_paths` | JSON 数组；未提交路径 |
| `input_manifest_digest` | 规范化 Manifest 的 SHA-256 |
| `content_digest` | 规范化内容指纹（定义见 §3.3） |
| `scan_state` | `complete / partial / failed` |
| `state_reasons` | JSON 数组（截断、不可读、非 Git 等） |
| `schema_version` | Snapshot schema 版本（v1 起始） |
| `dedup_key` | `SHA-256(project_key | head | worktree_clean | content_digest | scan_state)` |

### 3.2 `snapshot_inputs`（每文件一行）

| 字段 | 说明 |
|---|---|
| `snapshot_id` | FK → snapshots |
| `path_rel` | 项目根相对路径；禁止绝对路径、路径穿越 |
| `exists` | 0/1；区分“不存在”与“未扫描”；SQL 列名为 `exists_flag`（规避关键字） |
| `kind` | `file / dir / symlink / binary / missing` |
| `sha256` | 文件内容 SHA-256；缺失/不可读为 NULL |
| `size_bytes` | 文件大小 |
| `blob_oid` | Git blob OID（适用时） |
| `excluded` | 0/1；被 excludes 或 gitignore 排除 |
| `read_ok` | 0/1；是否成功读取 |
| `denied` | 0/1；敏感文件拒绝读取 |
| `reason` | 排除/拒绝/不可读原因 |

### 3.3 `content_digest` 规范

- 输入：完整 Audit Input Manifest（固定控制文件 + 规则 `reads` 命中 + 显式覆盖项）。
- 规范化：路径统一为项目根相对、`/` 分隔、Unicode NFC、按字节序排序；缺失/排除/拒绝状态参与；不把文件正文拼入（正文由 `snapshot_inputs.sha256` 表示）；JSON 使用排序键、UTF-8、无空白歧义。
- 摘要：`sha256:` 前缀 + SHA-256 hex。
- 任一固定控制文件或规则输入变化 → digest 变化 → 增量基线失效 → 全量审计。
- 不使用 `DefaultHasher`；不使用 mtime 作为失效键。

## 4. Ruleset

### 4.1 `ruleset_snapshots`（单一权威）

| 字段 | 说明 |
|---|---|
| `id` | 主键 |
| `digest` | 规范化 resolved rules + manifest 的 SHA-256；UNIQUE |
| `rules_json` | 完整规范化规则数组（含 provenance、effective 参数） |
| `manifest_version` | 编译期规则清单版本（新常量） |
| `contract_schema_version` | Contract schema |
| `acceptance_schema_version` | acceptance schema |
| `tool_version` | 生成时的 CLI/库版本 |
| `created_at` | UTC |

按 `digest` 去重：同一规则集只写一次。AuditRun 引用 `ruleset_snapshot_id`，并冗余保存 `ruleset_digest` 作校验。被 AuditRun 引用时不可删除；无引用的快照可按保留策略处理（v1 默认永久保留）。

### 4.2 `ruleset_rules`（可选展开表）

为查询/导出可展开 `rule_id, rule_version, source_layer, severity, enforcement, applies_to, reads_json, excludes_json, depends_on_json, scope, git_sensitive`；权威仍是 `rules_json`。该表是派生数据，可重建。

## 5. AuditRun 与规则状态

### 5.1 `audit_runs`

| 字段 | 说明 |
|---|---|
| `id` | 主键 |
| `project_key` | 归属 |
| `snapshot_id` | FK → snapshots `ON DELETE RESTRICT` |
| `ruleset_snapshot_id` | FK → ruleset_snapshots `ON DELETE RESTRICT` |
| `ruleset_digest` | 冗余校验 |
| `head` / `worktree_clean` / `dirty_paths` | 基线快照 |
| `scope` | `full / incremental / path:<rel>`（v1 以 full/incremental 为主） |
| `trigger` | `manual / session / audit / review` |
| `started_at` / `finished_at` | UTC |
| `exit_code` | 0/6/7 |
| `state` | `success / partial / failed` |
| `partial_reasons` | JSON：截断、规则 errored、依赖 skipped、输入超限 |
| `tool_version` | 工具版本 |
| `input_manifest_digest` | 本次输入清单摘要 |
| `report_json` | 结构化报告（含 findings/rule states/verdict） |
| `findings_count` | 冗余计数 |

状态规则：`success` 仅当所有必执行规则 `executed` 且 `complete=true`；任一 `partial/errored/skipped` 必填原因并降级为 `partial`；整次无法启动/崩溃/关键输入不可读为 `failed`。exit 6 不掩盖 partial：JSON 必须保留 `state` 与 `partial_reasons`。

### 5.2 `audit_rule_states`

| 字段 | 说明 |
|---|---|
| `audit_run_id` | FK → audit_runs |
| `rule_id` | 稳定 ID |
| `rule_version` | 语义版本 |
| `execution_state` | `executed / skipped / errored / partial` |
| `complete` | 0/1；executed + 全部 reads 成功 + 无截断 + 无依赖 skipped |
| `skip_reason` / `error` | 文本 |
| `finding_count` | 本规则产出 |
| `reads_ok` / `truncated` / `dependency_skipped` | 诊断位 |
| `started_at` / `finished_at` | UTC |

`executed` 不等于 `complete`：例如 reads 越界/截断/依赖跳过时，规则可能执行但 `complete=false`，对应 `partial`。Resolved 只接受 `executed && complete` 的规则。

## 6. Finding 与 Evidence

### 6.1 `findings`（内容不可变，状态可迁移）

| 字段 | 说明 |
|---|---|
| `id` | 稳定标识（见 §1） |
| `project_key` | 归属 |
| `audit_run_id` | 首次产生该结论的 run |
| `snapshot_id` | 证据基线 |
| `rule_id` / `rule_version` | 规则与版本 |
| `sub_rule_id` | 可选：VPC001 等聚合规则的子条件（D3） |
| `severity` | Error/Warning/Info |
| `message` | 可读结论 |
| `subject_kind` | `task / doc / file / project / rule / model` |
| `subject_id` | 任务 ID、文档路径、模块 ID 等 |
| `path_rel` | 位置（可空） |
| `line_start` / `line_end` | 位置（可空） |
| `status` | `Active / Stale / Superseded / Resolved` |
| `suppressed_at` / `suppressed_actor` / `suppressed_reason` | 正交抑制维度 |
| `supersedes_id` / `superseded_by_id` | 替代链 |
| `resolved_by_run_id` / `resolved_evidence_id` | 仅 Resolved |
| `created_at` / `updated_at` | UTC |

不可变字段：`id, project_key, audit_run_id, snapshot_id, rule_id, rule_version, sub_rule_id, severity, message, subject_*, path_rel, line_*, created_at`。状态字段只通过 `finding_events` 迁移，保留完整历史。

### 6.2 `finding_events`（追加式）

`id, finding_id, event_type(created|activated|staled|superseded|resolved|suppressed|unsuppressed), from_status, to_status, reason, actor, at, evidence_id, audit_run_id`。

规则：不删除历史 Finding；不覆盖旧内容；问题复发创建新 Finding 并以 `supersedes_id` 指向旧记录，不把旧 Resolved 改回 Active。

### 6.3 `evidence`

| 字段 | 说明 |
|---|---|
| `id` | 主键 |
| `finding_id` | FK → findings |
| `project_key` / `snapshot_id` / `audit_run_id` | 归属与基线 |
| `path_rel` | 根相对路径 |
| `line_start` / `line_end` | 定位锚点 |
| `quote` | 逐字引文（受限、脱敏） |
| `quote_sha256` | 引文摘要 |
| `file_sha256` | 文件内容摘要 |
| `blob_oid` / `blob_size` | Git blob（适用时） |
| `source_type` | `file / git_blob / command_output / test_result / snapshot_metadata / model` |
| `level` | `Verified / Supported / Suspected / Inference / Rejected` |
| `validation` | `verified / rejected / unverifiable`（unverifiable 会封顶 level ≤ Suspected） |
| `created_at` | UTC |

约束：`Verified` 必须同时具备 `quote`、`file_sha256`、`snapshot_id`，且引文逐字匹配；`git_sensitive` 规则还必须有 `blob_oid`。缺少内容校验或 blob 绑定时不得标 Verified。

### 6.4 `evidence_copies`

| 字段 | 说明 |
|---|---|
| `id` | 主键 |
| `evidence_id` | FK → evidence |
| `path_rel` / `sha256` / `size_bytes` | 身份 |
| `content` | 受限正文（UTF-8；脱敏） |
| `truncated` / `denied` / `reason` | 降级原因 |
| `created_at` / `expires_at` | UTC |
| `pinned` / `pin_reason` | 显式延长 |

容量（`Confirmed` 设计基线，D1）：单文件 512 KiB；单次 8 MiB；单次最多 256 文件；Review 1 MiB；敏感文件不存正文。正文 90 天后清理，保留 hash/摘要/定位。

### 6.5 `retention_log`

`id, entity_type(snapshot|evidence_copy|audit_run), entity_id, project_key, at, reason, referenced, outcome, detail`。追加式；GC 必须先查引用再删。

## 7. 项目模型（Phase 1D，结构先行）

Project Model 不等于 Finding 集合。模型至少包含：

### 7.1 `model_nodes`

| 字段 | 说明 |
|---|---|
| `id` | 主键 |
| `project_key` | 归属 |
| `kind` | `goal / decision / module / component / dependency / constraint / milestone / workstream_view / risk` |
| `title` / `summary` | 文本 |
| `status` | `proposed / approved / active / realized / deprecated / unknown` |
| `authority` | `user / project_file / derived` |
| `confidence` | `verified / supported / suspected / inference` |
| `source_refs` | JSON（文件/行/commit/session） |
| `created_at` / `updated_at` | UTC |

### 7.2 `model_edges`

`from_id, to_id, kind(depends_on|implements|motivates|blocks|contains|maps_to|supersedes), authority, confidence, source_refs`。

约束：Goal/Decision 不得由代码或 commit 自动推断为 approved；必须来自用户确认或项目文件。Workstream 是规划视图，不强制成为底层实体；`workstream_view` 仅用于展示。

### 7.3 `milestones`（项目文件优先）

`id, title, acceptance_criteria, depends_on, scope, status(proposed|approved|done|unknown), source`。完成必须由可验证结果/证据支撑，不能只是日期标签。

### 7.4 `roadmap_proposals`（派生）

`id, project_key, goal_id, workstream_id, milestone_id, source_path, task_id, rationale, evidence_refs, impact_modules, risks, priority, status(proposed|approved|rejected)`。提案不等于批准；写入 `roadmap.yaml` 必须走 LockedRawWriter。`source_path/task_id` 是 1E 为 TODO 映射提案增加的扩展字段。

### 7.5 `roadmap.yaml`（人工意图；1E 只读契约）

```yaml
schema_version: 1
workstreams:                    # 允许 0..N；无主线时不创建空壳
  - id: ws-core
    title: Core
    status: active              # proposed|active|paused|done|unknown
    goal_id: goal1              # 可选，指向 Model Goal
    milestones:
      - id: ms1
        title: M1
        status: approved        # proposed|approved|done|unknown
        acceptance_criteria: []
        depends_on: []          # 必须是已知 milestone；DAG，无环
        scope: []
        source: null
        evidence_refs: []       # status=done 时必须非空
todo_mappings:                  # (source_path, task_id) 唯一
  - source_path: TODO.md
    task_id: t1001
    workstream_id: ws-core
    milestone_id: ms1
module_evolution:
  - module_id: module1
    workstream_id: ws-core
    state: active               # planned|active|done|deprecated|unknown
    notes: ""
```

约束：

- `deny_unknown_fields`；`schema_version` 必须为 1。
- Workstream/Milestone ID 各自唯一；Milestone 全局唯一；`depends_on` 必须存在且无环。
- `todo_mappings` 的 Workstream 必须存在；Milestone 必须属于该 Workstream；同一 `(source_path, task_id)` 不得重复。
- `module_evolution` 的 Workstream 必须存在；同一 module 只允许一条演进记录。
- 读取缺失文件返回 `None`，**不创建** `.virgo/roadmap.yaml`。
- `roadmap_proposals` 是派生表；`approved` 也只是提案终态，不等于已写入 roadmap.yaml。

### 7.6 Standards / Alignment（派生，1F）

`StandardsBundle` 不落库，不新增表：

- `StandardProposal`：`target_path`（`AGENTS.md` 或 `.agents/skills/<id>/SKILL.md`）、`content`、`digest`、`rationale`。
- `AcceptanceRuleProposal`：`id/title/severity/rationale`。
- 生成输入仅为显式 `TypeProfile`；missing profile → `other`+scan 的保守提案。
- 任何写入都必须经过 Diff + 用户确认 + LockedRawWriter；1F 只生成。

Review 契约（不落库、不改 Finding）：

- `ReviewDocument`：`schema_version/snapshot_id/ruleset_digest/reviewer/claims`。
- `ReviewClaim`：`finding_id/stance(supports|refutes|inconclusive)/rationale/citations`。
- `ReviewCitation`：`path_rel/line_start/line_end/quote`，逐字校验。
- 无 `status`/`level` 字段；`deny_unknown_fields`；1 MiB 上限；Finding ID 白名单。

### 7.7 历史与 GC（1G，读模型）

- `AuditRunSummary`：`id/project_key/snapshot_id/ruleset_digest/scope/trigger/started_at/finished_at/exit_code/state/findings_count/partial_reasons`。
- `AuditRunDetail`：summary + `report_json` + 规则状态 + Finding（含最新 Evidence quote/level）。
- `GcReport`：`deleted/kept_referenced/kept_recent`。
- `EvidenceGcReport`：`deleted/kept_pinned/kept_unexpired`。
- `AuditGcReport`：`snapshots + evidence`。
- Snapshot GC 只删除**未被 AuditRun 引用**、超出 `keep` 且早于 `days` 的 Snapshot；Evidence Copy GC 只删除 `expires_at <= now` 且 `pinned=0` 的正文；两类删除都写 `retention_log`。
- AuditRun/Finding 永久保留；`auto` 触发不产生 Snapshot。

## 8. 生命周期与状态机

| 实体 | 状态 | 迁移规则 |
|---|---|---|
| Snapshot | `complete / partial / failed` | complete 仅当所有声明输入读取成功且无截断；失败不覆盖旧快照 |
| AuditRun | `success / partial / failed` | success 需全部必执行规则 complete；partial 必带原因；failed 不可作为通过 |
| Rule | `executed / skipped / errored / partial` | complete 定义见 §5.2 |
| Finding | `Active / Stale / Superseded / Resolved` + `Suppressed` | Resolved 必须由后续完整 AuditRun 证据产生；Suppressed 不伪装 Resolved |
| Evidence | 五级 + validation | 证据副本缺失/过期 → unverifiable，封顶 Suspected |
| Task | `active / archived / orphan` + `done / unknown` + evidence | completion 不自动由归档推断；evidence 独立 |

任务完成状态不得由引擎自动从 done 回退为未完成（沿用 `docs/format-spec-v1.md:213-217` 的单调原则）。

## 9. 权威性与可删除性

| 实体 | 权威来源 | 可重建 | 可删除 |
|---|---|---|---|
| projects 映射 | workspace 注册表 | 是 | 否（标 orphan） |
| snapshots | 捕获时状态 | 否（时点态） | 仅未被引用，按保留 |
| snapshot_inputs | 捕获 | 否 | 随 snapshot |
| ruleset_snapshots | 规则解析 | 规则文件未变时可 | 仅未被引用 |
| audit_runs | 审计执行 | 否 | 否（历史保留，显式清理除外） |
| audit_rule_states | 审计执行 | 随 run | 随 run（若显式清理） |
| findings | 审计结论 | 否 | 否（不可硬删） |
| finding_events | 状态迁移 | 否 | 否 |
| evidence | 审计证据 | 否 | 随 finding（finding 不删则保留） |
| evidence_copies | 捕获正文 | 可从当前文件重验（若 hash 一致） | 到期/显式 GC |
| retention_log | GC 记录 | 否 | 否 |
| model_nodes/edges | 事实+批准意图 | 部分是 | 否（保留历史） |
| roadmap_proposals | 派生 | 是 | 可重建 |
| roadmap.yaml | 人工意图 | 否 | 用户显式修改 |

## 10. 版本与迁移字段

- 所有新表带 `schema_version`（库级 meta 表记录 `PRAGMA user_version` 或 `meta` 键）。
- 更高版本：拒绝打开并提示升级（沿用 workspace.rs:560-565 的 fail-loud 先例）。
- 低版本：加性前移；不重写旧行。
- `schema_version` 与 `acceptance_schema_version`、`contract_schema_version`、`ruleset_digest` 分开记录，不得混用。

## 11. 代码事实与待核实

已核实：

- 现有注册表 `projects.id` 为本地 ID，`relink_project` 保留 id（`crates/todo-core/src/workspace.rs:282-311`），`delete_project` 只删注册表（`:333-341`）。
- 现有 `ProjectSnapshot` 已存在（`crates/todo-core/src/project.rs:82`），新类型必须避开该名称。
- 现有 `workspace.sqlite` 为 v4（`crates/todo-core/src/workspace.rs:22`）。
- 现有 Finding 结构均不具备本文所需字段（contract.rs:247、session.rs:859、main.rs:595、reconcile.rs:33、prompt.rs:118）。

待核实（Phase 0 不编造）：

- SQLite 事务封装：仓库只有 projection 使用事务（`crates/todo-core/src/projection.rs:89-94`）；新库需自带事务层，具体 API 待 Phase 1 设计评审。
- 稳定的 ULID/ID 生成器：现有 `new_id()` 为私有 12 位 base36（workspace.rs:453）；新库是否复用需单独决定。
- `finding_id` 编码已定（D8）；实现层仍需碰撞/长度测试与版本兼容检查。
