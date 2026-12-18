# Project Intelligence v1 — Migration & Compatibility Plan

- 状态：Phase 1A–1G 已实现 core/CLI/Desktop/Serve + 初版 UI；1H/2 未授权
- 版本：v1.1-draft
- 关联：[architecture](project-intelligence-architecture.md) · [data-model](project-intelligence-data-model.md) · [rule-spec](project-intelligence-rule-spec.md) · [evidence-spec](project-intelligence-evidence-spec.md) · [audit-spec](project-intelligence-audit-spec.md) · [test-plan](project-intelligence-test-plan.md) · [adr](project-intelligence-adr.md)
- 决策标记：`Confirmed` / `Proposed Default` / `Open` / `Deferred`

## 1. 迁移原则

1. **增量而非替换**：新增 `intelligence/` 领域模块与独立数据库；不改现有业务语义。
2. **权威文件不自动创建/覆盖**：`.virgo/acceptance.yaml`、`.virgo/roadmap.yaml` 只能由用户或经确认的 LockedRawWriter 写入；工具默认只生成提案。
3. **旧二进制可继续工作**：新文件被旧二进制忽略时不得造成破坏；CI 负责版本断言；旧二进制无法被自身警告的残余风险写入 ADR。
4. **fail-loud 版本策略**：新库更高版本拒绝打开并提示升级；低版本加性前移；不静默迁移。
5. **可回滚**：删除独立库、禁用新命令即可回退；项目权威文件保留备份与恢复路径。
6. **不顺手重构**：`reconcile --apply`、Session Finish、TODO 字节级写回、FNV+mtime 乐观锁、workspace v4、AI Feed、Contract Schema 均不在本迁移中重构。

## 2. 现状与兼容边界

### 2.1 已核实的现状

| 项 | 现状 | 迁移含义 |
|---|---|---|
| Intelligence 代码 | 无 `audit/acceptance/roadmap/intelligence` 实现 | 全部为新增 |
| `workspace.sqlite` | schema v4（`crates/todo-core/src/workspace.rs:22`）；更高版本拒绝打开（`:560-565`） | 不升级；新库独立 |
| Contract | `deny_unknown_fields`（`contract.rs:168-169`） | 不扩字段；acceptance 独立文件 |
| TODO 格式 | `todo-spec: 1`（`parse.rs:57-61`） | 不改格式；v1 审计对高版本拒绝（exit 7），通用 parser 保持硬失败；完整只读 Deferred（D2） |
| AI Feed | 封闭状态枚举（`docs/ai-feed-spec.md:20`） | 不复用为 Finding 存储 |
| `LockedWriter` | 只处理 TODO（`lock.rs:15,46`） | 新增 `LockedRawWriter`，不改旧类语义 |
| History restore | 把目标当 TODO 解析（YAML 失败，`lock.rs:80-91`） | 不用于 YAML；新 writer 自带 backup |
| Knowledge Scan | 无事务、2,000 文件/512 KiB 截断（`knowledge.rs:99-181,23-24`） | 审计输入不复用该限制；扫描事务化先行 |
| 快照/审计 | 无 | 新增 |
| Archive | 只归档顶层+整子树已完成（`main.rs:2065-2080`）；`next` 单文件（`:1912-1923`） | 扩展 archive/unarchive/依赖检查 |
| 跨文件 ID | 文档承诺全局唯一，测试允许局部（`format-spec-v1.md:84` vs `project_root.rs:68`） | v1 范围限定 TODO.md + archive；完整修复另行 |
| CLI evidence | 不校验空区间/非 HEAD（`main.rs:1852-1889`） | 收紧为 Q23 语义，需迁移说明 |
| Hooks | 只接受 0/6，丢弃 7（`hooks.rs:442`） | 必须保留 7 输出 |

### 2.2 兼容矩阵

| 变更 | 旧行为 | 新行为 | 风险 | 处置 |
|---|---|---|---|---|
| 新增 `.virgo/acceptance.yaml` | 旧二进制忽略 | 新二进制读取/执行 | 旧二进制静默当无规则 → 假绿 | `requires.tool` + CI 版本断言 + 文档提示；残余风险 ADR |
| 新增 `.virgo/roadmap.yaml` | 旧二进制忽略 | 新命令读写 | 旧二进制不更新映射 | 映射缺失显式 orphan；不自动推断 |
| 新增独立 SQLite | 无 | 新库 | 旧二进制不受影响 | 删除即回滚 |
| 新增 `todo audit*` | 命令不存在 | 新命令 | 脚本无影响 | additive |
| CLI `evidence` 收紧 | 接受 `H..H`/非 HEAD | 拒绝并提示 | 现有脚本失败 | 迁移说明 + 明确错误 |
| Hooks 接受 7 | 7 被丢弃 | 保留诊断 | 旧脚本可能只处理 6 | 文档说明；7 不表示通过 |
| Enforced 完成门 | 无 | 命中白名单拒绝写入 | 用户工作流被阻断 | 默认 Guided/Observe；显式启用 |
| Serve 新错误 422 | 409/200 | 422 结构化 | 客户端需适配 | API 版本化 + 结构化字段 |
| Desktop 新面板 | 无 | 审计/证据视图 | UI 包体/加载 | 复用现有路由；懒加载 |
| Ruleset 快照 | 无 | 新增表 | 旧 run 无快照 | 标 `legacy`，不做严格 diff |

## 3. 分阶段迁移

Phase 顺序按 Q47 修订（`Confirmed`）：

| 阶段 | 内容 | 依赖 | 门禁 |
|---|---|---|---|
| Phase 0 | 本 8 份文档、ADR、数据字典、兼容策略 | —— | 用户确认后落盘 |
| Phase 1A | 独立库、事务层、schema/version、项目身份映射、canonical digest、Input Manifest、LockedRawWriter、备份/恢复 | Phase 0 | 已实现 core-only（2026-11-27）；未接 CLI/UI |
| Phase 1B | Discovery、Audit Input Manifest、Type Profile、证据采集、敏感过滤、Snapshot | 1A | 已实现 core-only（2026-11-27）；规则 reads 聚合待 1C |
| Phase 1C | Audit Engine、规则执行、Finding 生命周期、AuditRun、规则版本、退出码、partial | 1A–1B | 已实现 core-only（2026-11-27）；内置 4 规则；无 CLI/UI |
| Phase 1D | Project Model（Goal/Decision/Module/Dependency/Status/Provenance DAG） | 1C | 已实现 core-only（2026-11-27）；无 UI/自动推断 |
| Phase 1E | Roadmap（多/零 Workstream、Milestone、模块演进、TODO 映射提案） | 1D | 已实现 core-only（2026-11-27）；只读 roadmap + proposal 表 |
| Phase 1F | Standards & Alignment（Profile、AGENTS.md/Skills 提案、Prompt/Review） | 1D–1E | 已实现 core-only（2026-11-27）；提案只读、Review 不改 Finding |
| Phase 1G | UI 与持续验证（全景、差异、模型、路线、规范、历史/触发） | 1C–1F | 已实现 core/CLI/Desktop/Serve + 初版 UI + Evidence GC + UI e2e（2026-11-27）；自动 watcher/完整门禁未接 |

阶段规则：每一子阶段先提交设计变更说明与影响范围，等待用户批准；完成后报告文件级变更、测试证据、限制与下一步；不得自动跨阶段。

Phase 1A 现状：`crates/todo-core/src/intelligence/` 已落地 store/digest/manifest/writer；未修改 CLI/Desktop/Serve，未创建用户目录数据库；测试临时库。

Phase 1B 现状：已落地 snapshot/profile/evidence；Snapshot 表与输入清单可持久化；证据只到 candidate，未写 Finding。

Phase 1C 现状：已落地内置规则集、Ruleset Snapshot、AuditRun、规则状态、Finding/Evidence 与 0/6/7；CLI/UI 与 completion gate 未接。

Phase 1D 现状：已落地 model_nodes/model_edges、DAG 校验、当前模型 save/load；库 schema 升到 v2。

Phase 1E 现状：已落地 roadmap.yaml 只读校验、零/多 Workstream、Milestone、模块演进、TODO 映射、roadmap_proposals；库 schema 升到 v3；不自动写权威文件。

Phase 1F 现状：已落地 Standards 确定性提案、Review JSON/Prompt 校验；提案不写文件、Review 不写 Finding。

Phase 1G 现状：已落地共享 AuditContext、CLI `audit` 命令族、Session Finish Snapshot、Desktop/Serve 路由、初版 Intelligence UI、AuditRun 历史与 Snapshot GC；`incremental` 仍 full-equivalent，Auto 未接 watcher。

## 4. Phase 1A 迁移细节

### 4.1 新库

- 路径：`~/.todo/intelligence/intelligence.sqlite`。
- 初始化：`PRAGMA journal_mode=WAL`、`PRAGMA foreign_keys=ON`、busy timeout（对齐 existing workspace 习惯；
  `crates/todo-core/src/workspace.rs:83-85` 使用外键，Phase 1 需复核）。
- 事务层：仓库当前只有 projection 使用事务（`projection.rs:89-94`）；新库自带 `with_transaction`，禁止半状态。
- schema：库级 `schema_version=3`（1E 加性迁移）；未来更高版本拒绝打开。

### 4.2 身份映射

- 首次打开/审计时从 workspace 注册表读取 `projects(id, path, contract_project_id)`，写入本地 `projects` 镜像。
- 不复制项目文件；不修改注册表。
- relink 只更新镜像路径；删除注册表项目只标 orphan，不级联删历史。

### 4.3 LockedRawWriter（前置）

流程（`Confirmed`，Q41）：

```text
Read → Parse → Preview Diff → Fingerprint → Lock → Revalidate → Backup
     → Atomic Write → Verify → Commit
```

- Preview 与 Write 通过跨进程 `fingerprint token` 绑定；文件变化拒绝写入并提示重新预览。
- 备份目录 `.virgo/backup/` 已加入 `.gitignore`（D10）；备份 manifest 由 `LockedRawWriter` 生成。
- 失败回滚到备份字节；不生成伪造 History。
- CLI、DesktopBackend、Serve 共用同一实现；Desktop 不得绕过。

### 4.4 验收

- 不修改 workspace v4、Contract、TODO 格式。
- Snapshot 原子写；失败无半状态。
- 被引用 Snapshot 不可删。
- 项目删除后历史可访问（orphan）。

### 4.5 Phase 1A–1G 实现与验收记录（2026-11-27）

实现位置：

- `crates/todo-core/src/intelligence/store.rs`：独立库、schema v3、事务、项目映射、引用保护。
- `crates/todo-core/src/intelligence/digest.rs`：canonical JSON / SHA-256。
- `crates/todo-core/src/intelligence/manifest.rs`：Input Manifest、容量、敏感路径/内容。
- `crates/todo-core/src/intelligence/writer.rs`：Preview/Commit/Restore、锁、指纹复核、备份。
- `crates/todo-core/src/intelligence/snapshot.rs`：固定输入聚合、Git 状态、Snapshot 持久化、dedup。
- `crates/todo-core/src/intelligence/profile.rs`：`.virgo/acceptance.yaml` Type Profile；缺失时 `other/scan`。
- `crates/todo-core/src/intelligence/evidence.rs`：引文/行区间/文件 hash/blob 校验；敏感文件拒绝。
- `crates/todo-core/src/intelligence/audit.rs`：内置规则、Ruleset Snapshot、AuditRun、规则状态、Finding/Evidence、0/6/7、生命周期。
- `crates/todo-core/src/intelligence/model.rs`：ModelNode/Edge、DAG/批准校验、save/load、schema v2。
- `crates/todo-core/src/intelligence/roadmap.rs`：roadmap.yaml 只读校验、Workstream/Milestone/Module、proposal 持久化、schema v3。
- `crates/todo-core/src/intelligence/standards.rs`：类型化 Standards 提案（AGENTS.md/Skills/验收规则），不写文件。
- `crates/todo-core/src/intelligence/review.rs`：Review 1 MiB/JSON/引文校验、Review Prompt；不改 Finding。
- `crates/todo-core/src/intelligence/context.rs`：共享 AuditContext、run_audit_context、Auto 拒绝建 Snapshot。
- `crates/todo-core/src/intelligence/history.rs`：AuditRun 历史/详情、Finding 读模型、Snapshot GC。
- `crates/todo-cli/src/main.rs`：`todo audit [history|show|rules|prompt|review|gc]`；Session Finish 旁路审计。
- `crates/todo-cli/src/serve.rs`：`/api/v1/intelligence/*` 只读路由 + 手动审计。
- `apps/desktop/src-tauri/src/lib.rs`：intelligence_* Tauri commands。
- `apps/desktop/src/components/IntelligenceView.tsx`：审计历史/规则/Finding/Standards/Roadmap 只读 UI。

实际验证：

| 命令 | 结果 |
|---|---|
| `cargo test -p todo-core` | 通过（47 个 intelligence 单元测试 + 24 个 e2e） |
| `cargo test -p todo-cli` | 通过（含 audit CLI 与 Serve intelligence 路由测试） |
| `cargo clippy -p todo-core --all-targets` | 无警告 |
| `cargo fmt --all --check` | 通过 |
| `make check-quick` | 绿（rust + web） |
| `todo contract check` | `contract ok: ./.virgo/project.yaml (guided)` |
| `git check-ignore .virgo/backup/test` | 命中 `.gitignore` |

未执行/未创建：用户目录 `~/.todo/intelligence` 数据库、真实项目数据；未做自动文件 watcher、completion gate 接线、增量优化。

已知限制：

- Manifest 已聚合固定控制文件 + `.virgo/sessions/**` + 调用方 extra paths；规则 `reads` 聚合待 1C。
- Snapshot 已可持久化；Git HEAD/status 读取已实现，但 Git 解析路径目前只做了非 Git 测试。
- `LockedRawWriter` 的 token 不是服务端会话，防篡改依赖文件指纹复核；外部编辑器仍可能绕过锁。
- 符号链接父路径已拒绝；最终文件的 TOCTOU 仍需在 1C 统一处理。
- 1B 证据只产出 candidate，不写 `findings`/`evidence` 表；Finding 生命周期属于 1C。
- Git 路径解析未做真实仓库测试（当前只测非 Git 降级）。
- 1B 未实现 gitignore 过滤；当前只纳入固定控制文件和显式 extra paths，规则 glob 的 gitignore 过滤属于 1C。
- 1C Ruleset 仅内置 4 条规则；Contract/acceptance/frontmatter 优先级与 acceptance rules 覆盖未实现。
- 1C 未实现 completion gate；`applies_to` 仅是元数据。
- 1C Finding 自动生命周期会跳过 Suppressed；absence evidence 为 `supported`，不是引文 Verified。
- 1C 内置规则只覆盖 TODO 存在/重复 ID、acceptance profile、Contract 有效；VPC001 仅通过自定义规则测试，未接 Contract Check。
- 1D 只存当前模型，不存历史版本；无 UI；Goal/Decision 需调用方显式提供，未做自动扫描。
- 1E 只读 roadmap.yaml；提案不自动写入权威文件；无 CLI/UI 提案审阅；无模块/任务自动匹配。
- 1F Standards 提案不写入 AGENTS.md/Skills；Review 解析不修改 Finding。
- 1G `incremental` 按 full-equivalent 执行；Auto 只拒绝建 Snapshot，未接 watcher；UI 只读，不批准提案/不写 roadmap。
- UI e2e 只覆盖 mock bridge；Tauri WebView 与真实 Serve Intelligence 路由未做端到端。
- Evidence Copy GC 仅按过期/pinned；无总容量水位淘汰。
- e2e 覆盖 core、CLI audit、Serve standards 与 Playwright Intelligence UI（mock bridge）；Tauri WebView/真实 Serve Intelligence 路由未做端到端。
- `.virgo/backup` 保留时长未定（建议 30 次/90 天；Open）。

## 5. Phase 1B–1G 迁移要点

### 5.1 1B Discovery / Evidence

- Manifest 按 [audit-spec](project-intelligence-audit-spec.md) §3；固定控制文件 + rules reads。
- 事务化 Knowledge Scan：现有无事务（`knowledge.rs:130-181`），先改造再建 Snapshot；失败不得留半索引。
- 敏感文件过滤先于任何正文捕获。
- Snapshot `complete/partial/failed`；截断必须标记。

### 5.2 1C Audit

- 先实现 `audit_rule_states` 与 `partial`，再实现 Finding。
- Evidence 校验（引文/指纹/blob）先于 `Verified` 输出。
- 退出码与 VPC001 优先级先实现测试。
- `completion_gate` 统一入口先于 CLI/Desktop/Serve 接入。

### 5.3 1D Project Model

- 先建只读模型 DAG（Goal/Decision/Module/Dependency），不自动把 Finding 写成模型节点。
- 批准意图只来自用户/项目文件。
- Workstream 视图允许空。

### 5.4 1E Roadmap

- `roadmap.yaml` 只存人工意图与 `(source_path, task_id)` 映射；不存在时不得隐式创建。
- Archive 更新映射仅在文件已存在且用户确认时执行。
- `unarchive`、`archive --dry-run`、依赖检查、跨文件 ID 检查。
- 修复 `init --adopt` 忽略正文 ID 的缺陷（现有 `main.rs:3190,3216-3242`）。
- `next` 读取 archive 补充依赖完成集；archive 不得自动推断完成。

### 5.5 1F Standards & Alignment

- Profile 生成 AGENTS.md/Skills/验收规则提案；Diff + 用户确认后写。
- `todo audit prompt/review` 复用同一规则与证据格式；不新增 Runtime/MCP。
- Review 不得直接写 Verified/Resolved。

### 5.6 1G UI / Continuous Verification

- CLI、Desktop、Serve 统一 AuditContext 与错误语义。
- 自动重扫只更新派生索引，不建 Snapshot。
- 审计历史、Finding Explorer、Evidence Viewer、Project Overview、Roadmap、Acceptance Rules 分步上线。

## 6. 数据迁移与回滚

### 6.1 数据迁移

- v1 无历史 Intelligence 数据；无需数据搬迁。
- 旧 AuditRun（未来 legacy）保留，不做严格比较。
- Evidence Copy 90 天到期只清正文；不删 Finding。
- 导出 JSON/Markdown 用于备份与跨机携带；导入不在 v1 承诺（`Deferred`）。

### 6.2 回滚

| 层 | 回滚 |
|---|---|
| 独立库 | 删除 `~/.todo/intelligence/`；不影响项目文件 |
| 新命令 | 移除 CLI/路由/UI 入口；旧命令不受影响 |
| acceptance/roadmap | 用户文件保留；LockedRawWriter 备份可恢复 |
| 规则快照 | 删除前确认无 AuditRun 引用；否则禁止 |
| 项目权威文件 | 只用备份恢复；不得用扫描结果覆盖 |

回滚不删除历史导出；不修改 workspace v4。

## 7. 禁止事项

本迁移与 Phase 0/1 禁止：

1. 修改业务代码（Phase 1 获授权后按子阶段进行）。
2. 修改 `.virgo/project.yaml`、`TODO.md`、`TODO.archive.md`、`.virgo/acceptance.yaml`、`.virgo/roadmap.yaml`（未经确认）。
3. 创建/迁移数据库（Phase 1 获授权后）。
4. 修改 Contract Schema、workspace v4、AI Feed、TODO 格式。
5. 引入 MCP、新 Agent Runtime、后台定时器。
6. 自动 commit/push/deploy。
7. 改写无关模块或顺手重构。
8. 用扫描/审计结果覆盖用户批准意图。

## 8. 代码事实与待核实

已核实（当前仓库）：

- 无 Intelligence 实现。
- workspace v4 与 fail-loud 版本（`workspace.rs:22,560-565`）。
- Contract `deny_unknown_fields`（`contract.rs:168-169`）。
- `LockedWriter` TODO-only（`lock.rs:15,46`）。
- History restore 将 YAML 当 TODO（`lock.rs:80-91`）。
- Knowledge Scan 无事务/截断（`knowledge.rs:23-24,99-181`）。
- archive 只整子树完成（`main.rs:2065-2080`）；`next` 单文件（`:1912-1923`）；`init --adopt` 缺陷（`:3190,3216-3242`）。
- CLI evidence 未校验（`main.rs:1852-1889`）；hooks 丢弃 7（`hooks.rs:442`）。

待核实 / Open：

- 备份保留时长（建议最近 30 次或 90 天；Open）。
- 新库是否复用 `new_id()`（`workspace.rs:453`）或新增 ID 生成器。
- 完整 TODO 只读+提示（Deferred 至 todo-spec v2；v1 审计拒绝，D2）。
- 版本号提升到 0.2.0 的时点与 `requires.tool` 默认值。
- Desktop 的 acceptance/roadmap 编辑是否进入 v1（Q41 仅说“后续”）。
