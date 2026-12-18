# Project Intelligence v1 — Test Plan

- 状态：Phase 1A–1G 单元/e2e/CLI/Serve 已执行；完整 `make check` 已跑（2026-11-27）
- 版本：v1.1-draft
- 关联：[architecture](project-intelligence-architecture.md) · [data-model](project-intelligence-data-model.md) · [rule-spec](project-intelligence-rule-spec.md) · [evidence-spec](project-intelligence-evidence-spec.md) · [audit-spec](project-intelligence-audit-spec.md) · [migration-plan](project-intelligence-migration-plan.md) · [adr](project-intelligence-adr.md)
- 决策标记：`Confirmed` / `Proposed Default` / `Open` / `Deferred`

## 1. 目标与范围

验证 Project Intelligence 的七项核心承诺：

1. 证据可逐字验证，且引用不可伪造。
2. Finding 生命周期正确，Resolved 只由完整审计产生。
3. 增量审计结果等于全量审计结果。
4. Snapshot/AuditRun/Ruleset/Finding 历史可复现、不可误删。
5. Completion Gate 只由白名单规则阻断，三入口一致。
6. 权威文件写入安全（Diff、指纹、备份、回滚）。
7. 兼容现有 CLI/Desktop/Serve、workspace v4、Contract、TODO 格式与 AI Feed。

不在本计划：性能基准的绝对阈值、跨机器同步、代码语义索引、Agent Runtime。

## 2. 测试层次

| 层次 | 位置（规划） | 内容 |
|---|---|---|
| 单元 | `crates/todo-core/src/intelligence/*` 内 `#[cfg(test)]` | digest、路径、引文、blob、规则解析、版本比较、状态机、保留 |
| 契约 | `crates/todo-core/tests/intelligence_contract.rs` | 报告/prompt/review JSON schema、字段稳定、退出码 |
| 集成 | `crates/todo-cli/tests/intelligence_*.rs` | CLI 端到端、DB 事务、Snapshot/AuditRun、增量/全量 |
| 回归 | 现有 `tests/` + 新增回归用例 | `done`、拖拽、勾选、reconcile apply、session、archive、next、adopt、contract check、hooks |
| 安全 | `tests/intelligence_security.rs` | 敏感文件、路径穿越、符号链接、Review 注入、容量 |
| 故障注入 | `tests/intelligence_faults.rs` | DB 锁/满、崩溃、扫描失败、Git 不可用、截断、部分失败 |

Phase 0 不运行任何测试；Phase 1 每子阶段先写失败测试再实现（TDD）。

## 3. 单元测试

### 3.1 指纹与规范化

- `sha256` canonical JSON：键排序、UTF-8、路径排序、缺失/排除状态参与。
- 同输入不同遍历顺序 → 相同 digest。
- 文件内容变化 → digest 变化；仅 mtime 变化 → digest 不变。
- 禁止 `DefaultHasher` 进入持久化路径（grep/静态检查或类型封装）。

### 3.2 路径安全

- 绝对路径、`..`、`~` 扩展、反斜杠、Unicode 归一化。
- 符号链接逃逸拒绝；项目根外文件拒绝。
- CWD 不影响解析（同一路径在不同 CWD 得到相同相对路径）。
- 敏感路径拒绝（见 §7）。

### 3.3 引文与行区间

- 逐字匹配成功/失败；多行引文；CRLF 规范化；末尾换行。
- 行号漂移后重定位；多处命中 → Suspected；引文缺失 → Stale。
- 超长引文截断 → 降级。

### 3.4 Git blob

- `<rev>:<path>` 获取 OID；blob 不存在；二进制 blob；非 Git 回退 sha256。
- HEAD 变/blob 不变 → 内容规则不重审；`git_sensitive` 重审。

### 3.5 规则

- 优先级逐规则合并；冲突报告；provenance 字段。
- `reads/excludes/depends_on/scope/git_sensitive` 解析。
- 版本比较（`>=`/`>`/`=`/`<=`/`<`）；`0.10.0 > 0.9.0`；非法表达式拒绝（D6）。
- 未知规则 → errored；未知字段 → Warning。
- 依赖环检测；依赖 skipped 传播。
- `sub_rule_id` 映射：VPC001 子条件稳定、可选字段缺省不破坏旧 JSON（D3）。

### 3.6 状态机

- Snapshot complete/partial/failed 的完整条件。
- Rule executed/skipped/errored/partial + `complete`。
- Finding Active/Stale/Superseded/Resolved + Suppressed 的合法/非法迁移。
- Resolved 缺任一条件被拒。
- Supersede 链防环。
- Finding ID（D8）：同输入稳定；引文变化产生新 ID；长度/字符集符合约定；无碰撞样例。

### 3.7 保留

- Snapshot 50/90 边界；被引用不删；orphan 不级联。
- Evidence Copy 90 天到期、pin、重验。
- GC 日志。

### 3.8 Project Model / Roadmap（1D–1E）

- Model：DAG 无环、端点存在、自环拒绝、重复节点拒绝、approved Goal/Decision 不得 derived。
- Roadmap：零/多 Workstream、Milestone `depends_on` 无环、`done` 必须有 `evidence_refs`、TODO 映射引用存在且归属正确、模块演进引用存在。
- Proposal：只能从 `proposed` 进入 `approved/rejected`，终态不可重开；approved 不修改 roadmap.yaml。

### 3.9 Standards / Review（1F）

- Standards：显式 Profile 生成确定性 AGENTS.md/Skills/验收规则提案；unknown profile 保守；不写文件。
- Review：合法 JSON 通过；unknown Finding、伪造引文、`status`/`level` 字段、超过 1 MiB 拒绝；Review 不改变 Finding 状态。
- Prompt：≤1 MiB，明确禁止 Agent 输出 status/level。

### 3.10 入口与历史（1G）

- 共享 AuditContext：scope/trigger 持久化；Auto 拒绝建 Snapshot；Session Finish 写 Session Snapshot。
- 历史读模型：AuditRunSummary/Detail 的 Finding、规则状态、partial reasons。
- GC：只删未引用且超期 Snapshot，保留被引用与近期；Evidence Copy 只删过期且非 pinned，保留未过期/pinned。

## 4. 集成测试

### 4.1 Snapshot / AuditRun

1. 手动审计创建 Snapshot 与 AuditRun，字段完整。
2. Session Finish 顺序：Session 先写，Snapshot 后建，关联正确；Session 写失败不建成功 Snapshot。
3. 自动重扫不建 Snapshot（trigger=auto）。
4. Snapshot partial（截断）→ AuditRun partial、exit 7。
5. 被引用 Snapshot 删除请求被拒绝。
6. 项目删除 → orphan，历史仍可读。

### 4.2 Finding / Evidence

1. 内容修改 → Finding Stale。
2. 仅 mtime 变化 → 不误判。
3. 行号漂移、引文仍在 → 重定位 Active。
4. 引文消失 → Stale。
5. 不清除规则、完整重跑后问题消失 → Resolved；缺证据/规则 skipped → 不 Resolved。
6. 规则删除 → Superseded；历史保留。
7. 规则降级 → 旧 run severity 不变。
8. Suppressed 不显示为 Resolved；撤销后恢复。
9. 证据副本过期 → unverifiable（≤Suspected）；hash 一致可重验。
10. 敏感文件只存 hash，不存正文。

### 4.3 增量

1. 无变更 → 增量 0 变更，结果等于全量。
2. 单文件变更 → 只重审声明 `reads` 的规则。
3. 未跟踪/删除/rename → 全量或正确纳入。
4. 规则 `reads` 缺失 / scope repo / ruleset digest 变化 → 全量。
5. 非 Git 项目 → 全量，内容规则可用。
6. 截断/超限 → exit 7，不静默通过。
7. **增量报告 == 全量报告**（Finding ID、rule、severity、evidence、verdict、gate、rule states）。
8. watcher 丢事件不影响正确性（不依赖 watcher）。

### 4.4 退出码与门禁

1. Observe：非 VPC001 exit 0；VPC001 exit 6。
2. Guided：Audit exit 6；Completion 写入成功 exit 0。
3. Enforced：白名单命中 → exit 6，零写入、零 History；未命中 → 0。
4. 同时有 Finding 与未执行规则 → 6 优先，JSON `partial=true`。
5. 仅不完整 → 7。
6. CLI/Desktop/Serve 结果一致；Serve 422；Desktop 含 rule/path/line。
7. Hooks 保留 7 输出。
8. CLI evidence 空区间/非 HEAD 拒绝（Q23）。

### 4.5 权威写入

1. Preview 展示 Diff；未确认不写。
2. Preview 后文件变化 → token 拒绝，要求重新预览。
3. 锁竞争 → 明确错误，不覆盖。
4. 备份存在；写失败回滚字节。
5. 验证失败回滚；不生成 History。
6. 未知 YAML 字段保留（acceptance）。
7. 并发外部编辑被指纹检测。

### 4.6 Review 协议

1. prompt 输出 schema、容量、规则、snapshot。
2. review 合法输入被接受；非法 rule_id/path/line/quote/hash 被拒。
3. Agent 不能设置 Verified/Resolved。
4. Review 后文件变化 → Suspected/Stale。
5. Review 文件 >1 MiB 拒绝。
6. 退出码 0/6/7 正确。

### 4.7 Core e2e 验收（1A–1E）

`crates/todo-core/tests/intelligence_e2e.rs`：真实临时项目 + 真实 SQLite + 真实文件/Snapshot/Audit/Writer/Model/Roadmap，不 mock DB/文件系统。覆盖事务/FK、注册表 orphan、Writer 备份/竞态、Manifest、Snapshot、Profile/Evidence、审计 0/6/7、生命周期、Model DAG、Roadmap 只读与 proposal 终态；共 18 个测试。

### 4.8 1F e2e

`intelligence_e2e.rs` 新增：Standards 提案不写 AGENTS.md/Skills；Review 用真实 Finding/引文校验，解析后 Finding 仍为 active；带 `status` 字段、未知 Finding、超 1 MiB 均拒绝；Review Prompt 有界且禁止状态写入。

### 4.9 1G e2e / CLI / Serve

- core e2e：共享 context scope/trigger、Auto 无 Snapshot、GC 引用保护。
- CLI：`audit --json` 0/6/7、`audit history`、`audit show`、`audit rules` 可脚本化。
- Serve：`/api/v1/intelligence/standards` 可达且不写 AGENTS.md。
- Desktop：Tauri commands 编译；IntelligenceView 由 Playwright mock bridge 覆盖（3 个用例）。
- CLI/Serve 测试通过 `TODO_INTELLIGENCE_ROOT` 指向临时目录，禁止写真实 `~/.todo/intelligence`。
- Playwright `intelligence.spec.ts` 强制 mock bridge：断言历史/详情/Finding/Standards/Roadmap 与“无批准/写入按钮”。

## 5. 契约测试

固定 JSON schema 与字段：

| 产物 | schema | 断言 |
|---|---|---|
| `todo audit --json` | `todo.audit.report.v1` | 顶层字段、exit 映射、partial 原因、rule states |
| `todo audit prompt` | `todo.audit.prompt.v1` | 只读、无写入指令、容量、规则 |
| `todo audit review` | `todo.audit.review.v1` | 输入字段、拒绝路径、证据等级 |
| `todo audit export` | `todo.audit.export.v1` | run/snapshot/ruleset/evidence 完整、可机读 |

契约测试必须防止“字段改名但文档未更新”；字段增删需版本化。

## 6. 回归测试

必须覆盖现有行为不被破坏：

| 行为 | 现有证据 |
|---|---|
| `todo done` / 说明必填 | `main.rs:1514-1565,1679-1699` |
| Desktop 拖入 Done / 勾选 | `desktop.rs:398-449,501-558` |
| `todo reconcile --apply` | `tests/reconcile_apply.rs:6-27` |
| Session begin/finish/interrupt | `session.rs` 测试 |
| `todo archive` / `todo next` | `main.rs:1948-2018,1912-1923` |
| `todo init --adopt` | `main.rs:3190,3216-3242`（含已知缺陷修复用例） |
| Contract check / VPC | `contract.rs` 测试 |
| Hooks 0/6/7 | `hooks.rs` 测试 |
| AI Feed | `ai.rs` 测试 |
| workspace v4 | `workspace.rs` 测试 |

回归命令：`make check-quick` / `make check`（Phase 1 获授权后；Phase 0 不运行）。

## 7. 安全测试

- 敏感路径/内容：`.env`、`.env.*`、`.npmrc`、`credentials.*`、`.ssh/**`、私钥、`*.pem/*.key/*.p12/*.pfx/*.jks/*.keystore/*.crt`。
- `.env.example`/`.env.template` 允许，但内容启发式命中密钥时降级。
- 路径穿越/符号链接/绝对路径/UNC。
- Review 输入：超长、非 UTF-8、伪造 quote、伪造 hash、引用项目外文件、注入 JSON。
- 容量：2,000 文件、64 MiB、单文件 2 MiB、Evidence Copy 512 KiB/8 MiB/256 文件、Review 1 MiB。
- 日志/导出不含凭据。

## 8. 故障注入

| 故障 | 期望 |
|---|---|
| DB busy/locked | 明确错误、有限重试、不半写 |
| 审计中途崩溃 | 下次启动收口 failed；历史不丢 |
| Snapshot 写失败 | Session 保留；Snapshot failed/partial |
| Knowledge 扫描失败 | 不建完整快照；partial |
| Git 不可用/非仓库 | 内容规则可用；git_sensitive skipped/partial |
| 文件读取中途删除 | Stale/partial，不静默 |
| 磁盘满 | 写失败回滚，原文件完整 |
| Review 文件损坏 | 拒绝，exit 7 |

## 9. 兼容测试

- 旧二进制读取含新文件的仓库：不崩溃、不覆盖；CI 版本断言。
- acceptance 高版本：只读、exit 7、拒绝写入。
- `requires.tool` 不满足：规则不执行、exit 7、门禁不通过。
- workspace v4：不升版本、不被新库影响。
- Contract 未知字段：不扩展、旧行为不变。
- TODO `todo-spec` 高版本：审计 exit 7、无写入；通用 parser 保持 exit 1；完整只读 Deferred（D2）。

## 10. 验收标准

Phase 1 各子阶段必须：

1. 新增测试先失败后通过。
2. 不修改禁止文件。
3. 报告实际测试命令与结果（不得编造）。
4. 增量等价、退出码、门禁、证据、保留五组测试全绿。
5. 回归 `make check-quick` 通过。
6. 残留风险与未覆盖项显式列出。

## 11. 待核实 / Open

- 测试数据库 fixture 的隔离方式（临时目录 vs 内存库）。
- Git 测试是否依赖真实仓库 fixture；能否在 CI 稳定构造 rename/untracked。
- Serve 422 的路由测试方式（现有 serve 测试基础）。
- 性能阈值（2,000 文件/64 MiB）的机器基准。
- TODO 高版本 v1 行为（D2）已定义；完整只读待 todo-spec v2 规范。
