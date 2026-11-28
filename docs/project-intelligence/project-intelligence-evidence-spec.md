# Project Intelligence v1 — Evidence & Finding Specification

- 状态：Phase 1B/1C core 已实现 candidate/evidence/生命周期；1C 硬化未完成
- 版本：v1.1-draft
- 关联：[architecture](project-intelligence-architecture.md) · [data-model](project-intelligence-data-model.md) · [rule-spec](project-intelligence-rule-spec.md) · [audit-spec](project-intelligence-audit-spec.md) · [adr](project-intelligence-adr.md)
- 决策标记：`Confirmed` / `Proposed Default` / `Open` / `Deferred`

## 1. 目标

Evidence 用于回答“这个结论凭什么成立”，Finding 用于回答“项目当前存在什么偏差或风险”。二者服务于 Project Model，但不等于 Project Model：

- 证据真实 ≠ 语义解释必然正确。
- Finding 存在 ≠ 项目全部事实；模型必须表达目标、模块、依赖、决策与正向状态。
- Audit 结论不得直接写成项目模型节点。

## 2. 证据等级

统一五级（`Confirmed`）：

| 等级 | 含义 | 最低要求 |
|---|---|---|
| `Verified` | 引文、内容指纹、来源均可验证 | 逐字引文 + 文件 SHA-256 + Snapshot；`git_sensitive` 规则还需 blob OID |
| `Supported` | 有有效来源，但不足以完全验证 | 至少一个可靠来源；可无逐字引文（如“文件存在”） |
| `Suspected` | 证据不完整、已漂移或无法充分验证 | 有线索；不得作为阻断依据 |
| `Inference` | 主要依赖推断 | 明确标注推断链；不得作为 Verified 展示 |
| `Rejected` | 引用无效、与内容冲突或不可信 | 记录拒绝原因 |

补充：

- `Unverifiable` 不是第六级，而是 `validation` 状态（`verified / rejected / unverifiable`）。当 Evidence Copy 过期、Snapshot 缺失或文件不可读时，`validation = unverifiable`，等级封顶为 `Suspected`。
- 缺少内容校验与 blob 绑定的结论不得标 `Verified`（`Confirmed`）。
- 行号只是定位锚点，不能单独证明证据有效。
- 证据真实不代表解释正确；`Verified` 只描述证据，不自动等于语义结论正确。

## 3. 证据记录字段

| 字段 | 必填 | 说明 |
|---|---|---|
| `path_rel` | 是（文件类） | 项目根相对路径；禁绝对路径、路径穿越 |
| `line_start` / `line_end` | 否 | 1-based 行区间；单行时相等 |
| `quote` | Verified 必填 | 逐字引文，来自捕获内容；受长度/敏感限制 |
| `quote_sha256` | Verified 必填 | 引文规范化摘要 |
| `file_sha256` | 是（文件类） | 文件内容 SHA-256 |
| `blob_oid` / `blob_size` | git_sensitive 必填 | Git blob 对象 |
| `snapshot_id` | Verified 必填 | 证据所属 Snapshot |
| `source_type` | 是 | `file / git_blob / command_output / test_result / snapshot_metadata / model` |
| `level` | 是 | 五级之一 |
| `validation` | 是 | `verified / rejected / unverifiable` |
| `finding_id` / `audit_run_id` | 是 | 归属 |

约束：

- `quote` 必须逐字等于捕获内容在行区间内的切片；允许统一换行符（`\r\n` → `\n`）但必须记录规范化方式。
- `quote` 长度默认上限 4 KiB（`Proposed Default`）；超出截断时必须标记 `truncated` 并降级为 `Supported`。
- 二进制、非 UTF-8、超大文件不得产生 `Verified` 引文。

## 4. 内容指纹与行定位

### 4.1 指纹

- 持久化内容摘要统一 `sha256:` 前缀 + SHA-256 hex（canonical serialization）。
- 文件基线使用 `(sha256, size)`；mtime 仅作诊断，不作失效依据。
- 不使用 `DefaultHasher`（knowledge.rs 已持久化的旧值不可作新失效键）。
- 现有 FNV-1a 可继续服务旧写冲突检测（`crates/todo-core/src/parse.rs:713-721`、`write.rs:91-104`），但不作为审计内容指纹。

### 4.2 行号与引文

- 行号来自捕获内容的字节/行换算；文件一旦编辑，行号会漂移。
- 失效判定以引文 + 文件 SHA-256 为准：
  - 引文仍能在新内容中唯一匹配 → 重定位，保持 Active（记录偏移）。
  - 引文无法匹配 → Stale。
  - 无法唯一匹配（多处命中）→ Suspected，需人工确认。
- 不允许只凭 `path:line` 标 Verified。

### 4.3 Git blob

- 记录 OID：`git cat-file --batch-check` 喂 `<rev>:<path>`，不读正文；适用时再 `cat-file blob <oid>` 读取。
- 非 Git 项目或未跟踪文件：只用 SHA-256，不因无 blob 自动降级（`Confirmed`）。
- HEAD 变化但引用文件 blob 未变：普通内容规则不重审；`git_sensitive` 规则重审。
- HEAD 未变但工作区内容变：仍用 SHA-256 检测。

### 4.4 路径安全

所有证据路径必须：

1. 相对项目根；禁止绝对路径。
2. 禁止 `..` 穿越。
3. 拒绝符号链接逃逸；读取前检查真实路径归属。
4. 不使用进程 CWD 解析项目内引用。
5. 只读取项目根内文件。

优先复用 `safe_relative_path` / `path_is_safe_relative`（`crates/todo-core/src/contract.rs:497-513`）与 `project.rs` 的归属/符号链接检查。现有 `→path#id` 死链检查按 CWD 解析（`crates/todo-core/src/reconcile.rs:357-361`），新审计不得沿用该缺陷。

## 5. 失效判定矩阵

| 变化 | 能否判定 | 键 | 动作 |
|---|---|---|---|
| 文件内容变化 | 是 | `path_rel + sha256` | 引文重定位；失败 → Stale |
| 仅 mtime 变化 | 否 | —— | 不判失效 |
| 行号漂移、引文在 | 是 | 引文 | 重定位，保持 Active |
| HEAD 变、blob 未变 | 是 | `blob_oid` | 内容规则不重审；`git_sensitive` 重审 |
| HEAD 变、blob 变 | 是 | blob OID | Stale |
| Snapshot 缺失 | 是 | `snapshot_id` | unverifiable，等级 ≤ Suspected |
| 规则版本/语义变化 | 是 | `rule_id + rule_version` | Superseded（新 Finding），不标 Stale |
| 文件删除 | 是 | 存在性 | Stale / orphan |
| 证据副本过期 | 是 | `expires_at` | unverifiable；若当前文件 hash 一致可重验 |

## 6. 敏感文件与 Evidence Copy

### 6.1 默认拒绝保存正文

路径/名称命中（`Confirmed`，D5；Q39/Q40；大小写不敏感、项目根相对）：

- `.env`、`.env.*`；例外：`.env.example`、`.env.template`、`.env.sample`（仍受内容启发式）
- `.npmrc`、`.pypirc`、`.netrc`、`.git-credentials`
- `credentials.*`、`secrets.*`
- `id_rsa`、`id_ed25519`、`id_ecdsa`、`*.pem`、`*.key`、`*.p12`、`*.pfx`、`*.jks`、`*.keystore`、`*.crt`、`*.kdbx`
- 目录：`.ssh/**`、`.gnupg/**`、`.aws/**`、`.azure/**`、`.config/gcloud/**`、`.kube/**`

内容启发式（高置信度，命中即拒绝正文）：

- `-----BEGIN (RSA |EC |OPENSSH |PGP )?PRIVATE KEY-----`
- AWS access key（`AKIA`/`ASIA` + 16 位大写字母数字）
- GitHub token（`ghp_`/`github_pat_`）、Slack token（`xox[baprs]-`）、OpenAI key（`sk-` 长串）
- 连接串含 `password=`/`pwd=` 且值长度 ≥ 8
- 通用高熵 token（长度 ≥ 32、字符集混合）仅在文件本身属于配置类时触发

处理：命中路径或内容 → `denied=true`，仅保存 `path_rel`、`size`、`sha256`；不保存正文；证据等级封顶 `Suspected`；除非规则必须读取该文件才能执行，否则不因此让审计 exit 7。

### 6.2 限制

`Confirmed`（D1）：

| 项 | 上限 |
|---|---|
| Evidence Copy 单文件 | 512 KiB |
| Evidence Copy 单次 | 8 MiB |
| Evidence Copy 单次文件数 | 256 |
| Review 文件 | 1 MiB |
| 文本类型 | UTF-8；二进制/加密不支持 |

- 敏感文件只存 `sha256`、大小、路径、`denied=true`；不存正文。
- 超限/拒绝/编码不支持：记 `truncated / denied / unsupported_encoding`，等级封顶 `Suspected`，不得报告 Verified。
- 256 文件上限为硬上限：超过时按 `partial` 处理并记原因，不静默丢弃。

### 6.3 保留与重验

- 正文默认 90 天（`Confirmed`）；`pinned` 可显式延长。
- 到期只清正文，保留 hash、摘要、行区间、引文摘要、定位。
- 到期不等于 Finding 失效；不得自动把历史 Finding 改为 Resolved。
- 若当前文件 SHA-256 与记录一致，允许重新验证并恢复 `Verified`（不依赖旧副本）。
- 清理必须显式 `todo audit gc`，不建后台定时器；GC 先查引用与 pin。

## 7. Finding 生命周期

### 7.1 状态

| 状态 | 含义 |
|---|---|
| `Active` | 当前证据仍支持问题 |
| `Stale` | 证据变化/无法验证，需重验 |
| `Superseded` | 被新规则、新 Finding 或新结论替代 |
| `Resolved` | 经完整后续审计确认问题已解决 |
| `Suppressed` | 正交维度：人工接受风险，不是生命周期状态 |

### 7.2 迁移

| 从 | 触发 | 到 | 要求 |
|---|---|---|---|
| （新建） | 审计产生，证据通过必要校验 | Active | rule_id/version、snapshot、证据 |
| Active | 文件变化、引文丢失、Snapshot 缺失、校验失败 | Stale | 记录原因 |
| Stale | 重新捕获证据并验证通过 | Active | 不覆盖旧内容，追加事件 |
| Active/Stale | 规则删除/语义变化/新 Finding 替代 | Superseded | 记录 `superseded_by` + 原因 |
| Active | 完整 AuditRun 中规则 `executed && complete`，原问题不再触发，且保留新验证证据 | Resolved | `resolved_by_run_id` + `resolved_evidence_id` |
| Active/Stale | 人工接受风险 | Suppressed | actor/reason/at；不伪装 Resolved |
| Suppressed | 用户撤销抑制 | 回到原状态 | 追加事件 |

禁止：

- Finding 在本次结果中消失就直接 Resolved。
- 规则未执行、审计 partial、证据缺失时 Resolved。
- 重跑覆盖旧 Finding 内容。
- 把旧 Resolved 改回 Active 以表示复发。

### 7.3 不可变与替代链

- 内容字段不可变；状态只能通过 `finding_events` 追加迁移。
- `supersedes_id` / `superseded_by_id` 形成有向链，禁止环。
- 问题复发创建新 Finding，`supersedes_id` 指向旧 Resolved；旧记录保持 Resolved。
- 规则降级不改写历史 severity；新 run 产生新 severity。
- 规则快照缺失的旧 run 标 `legacy`，禁止与新 run 严格 diff。

### 7.4 Resolved 的必要条件（`Confirmed`）

1. 存在新的 AuditRun。
2. 使用有效 Snapshot。
3. 对应规则确实执行。
4. 规则 `complete=true`（全部 reads 成功、无截断、无依赖 skipped）。
5. 原问题不再触发。
6. 保留新的验证证据。
7. 记录 `resolved_by_run_id` 与 `resolved_evidence`。

### 7.5 抑制

`suppressed` 不是第五态，与生命周期正交：

- 字段：`suppressed_at / actor / reason`。
- 用户可撤销；撤销不改变历史事件。
- 规则升级不自动撤销抑制（`Open`：是否提示复核）。
- Suppressed 的 Finding 仍然可被审计引用，但不计入阻断。

## 8. 外部 Agent Review

- `todo audit prompt` 导出：Snapshot、Ruleset、规则限制、证据格式、只读任务范围。
- `todo audit review <file>` 接收：结构化结论与引用。
- 本机校验：rule_id、路径、行区间、逐字引文、SHA-256、blob、Snapshot。
- Agent 不得直接赋 `Verified` 或 `Resolved`；最终等级由本地 Audit Engine 决定。
- Review 绑定 AuditRun Snapshot 与 Ruleset；上下文变化（文件/规则/HEAD 语义）降级 `Suspected`/`Stale`。
- 协议：`todo.audit.prompt.v1` / `todo.audit.review.v1`（`Confirmed`，Q42）；review 文件默认 1 MiB。

## 9. 代码事实与待核实

已核实：

- 现有五类 finding 均缺行区间/引文/blob/snapshot/规则版本：`contract.rs:247`、`session.rs:859`、`main.rs:595`、`reconcile.rs:33`、`prompt.rs:118`。
- Alignment 引用仅校验 `path:line` 格式（`prompt.rs:311-317`；测试接受不存在的文件/行号）。
- 证据区间校验只在 Desktop/Serve（`desktop.rs:1004-1028`）；CLI 未校验（`main.rs:1852-1889`）。
- 路径安全原语存在（`contract.rs:497-513`），但死链检查按 CWD（`reconcile.rs:357-361`）。
- 全仓无 Git blob 正文读取；现有 `cat-file --batch-check` 只查 commit（`desktop.rs:921-956`）。
- `DefaultHasher` 已持久化（`knowledge.rs:123-128,493-497`）。

待核实 / Open：

- `quote` 规范化细节与 4 KiB 截断阈值（`Proposed Default`）。
- `finding_id` 公式已定（D8）；仍需实现层碰撞/长度测试。
- 旧 Finding 的 Suppressed 撤销是否需要二次确认。
