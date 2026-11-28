# Project Intelligence v1 — Architecture

- 状态：Phase 1A–1G 已实现 core/CLI/Desktop/Serve + 初版 UI；持续自动触发/完整门禁未接
- 版本：v1.1-draft（合并 Q21–Q47）
- 适用仓库：`/Users/lens/lens077/ToDo`（Virgo / ToDo）
- 关联文档：[data-model](project-intelligence-data-model.md) · [rule-spec](project-intelligence-rule-spec.md) · [evidence-spec](project-intelligence-evidence-spec.md) · [audit-spec](project-intelligence-audit-spec.md) · [migration-plan](project-intelligence-migration-plan.md) · [test-plan](project-intelligence-test-plan.md) · [adr](project-intelligence-adr.md)
- 决策标记：`Confirmed` 用户已确认，或用户授权 Agent 决策并记录；`Proposed Default` 建议默认值；`Open` 未决；`Deferred` 推迟到后续阶段。D1–D8 见 [adr](project-intelligence-adr.md) §5。

## 1. 产品定义

Project Intelligence 是 Virgo 中持续理解项目、辅助项目演进的系统。它回答四个问题：

1. 项目是什么：类型、技术栈、结构、模块、入口、依赖、文档、测试、Git 状态与规范。
2. 现在真实做到哪一步：实现、部分实现、未实现、未知、废弃，以及代码/文档/计划/决策/测试/Git 之间的一致性差异。
3. 为什么这样发展：已批准目标与决策、演进历史、约束与风险。
4. 接下来应该往哪里走：目标差距、多个或无 Workstream、Milestone、模块演进与下一阶段工作。

能力闭环（`Confirmed`）：

```text
Discovery → Audit → Modeling → Roadmap → Standards / Agent Alignment → Continuous Verification
      ↑                                                                        |
      └──────────────────────────── 变化触发重验 ─────────────────────────────┘
```

该闭环不是一条只向前执行的流水线：Continuous Verification 会把代码、文档、计划、决策和 Git 的变化反馈给 Discovery 与 Audit，并让受影响的 Finding 失效或重验。

### 1.1 产品边界

- 不是普通静态扫描器，也不是只输出 Finding 列表的审计工具。
- 不是 Roadmap/ToDo 的替代品。Task 执行仍由 `TODO.md` 与 CLI/Desktop 管理；Project Intelligence 解释任务服务于哪个目标、关联哪些模块与依赖、项目如何演进。
- 不是 Agent Runtime。不接管外部 Agent 执行循环，不新建 Runtime、MCP 服务或后台调度器；优先复用 CLI 与外部 Agent 协议。
- Git commit 是变更证据，不等于用户意图、决策批准或任务完成。
- 不强制单一主线。允许多 Workstream、零 Workstream、模块独立演进；Workstream 是项目图上的规划视图，不是模块分类。
- Agent 默认只读，先生成提案与 Diff；修改项目权威文件必须由用户确认。

### 1.2 项目全景图最低内容

1. 项目目标与批准决策，含来源、状态与可信度。
2. 系统结构：模块、组件、技术栈、入口、边界、依赖与约束。
3. 真实状态：已实现、部分实现、未实现、未知、已废弃，均可追溯证据。
4. 代码/文档/计划/决策/测试/Git 之间的一致性差异。
5. 演进历史、未来目标、Workstream、Milestone、风险、阻塞与建议工作。
6. 项目类型对应的开发标准、Agent 指引与验收规则。

## 2. 核心原则

| 原则 | 具体要求 |
|---|---|
| Local-first | 索引、Snapshot、AuditRun、Evidence 元数据默认保存在本机 `~/.todo/intelligence/intelligence.sqlite`。 |
| Evidence-first | 每条 Finding 必须有可验证、可追溯的证据；证据真实不等于语义解释正确。 |
| Source of Truth | `TODO.md` 是当前任务事实源；`roadmap.yaml` 只保存人工意图与任务映射。 |
| Append-only | AuditRun、Finding 历史、Ruleset Snapshot 不可被新结果覆盖；状态迁移追加事件。 |
| Deterministic | 相同 Snapshot、Ruleset、项目状态产生可复现结果；持久化摘要用 SHA-256 canonical，不用 `DefaultHasher`。 |
| Incremental | 支持增量审计，但正确性优先；无法确认影响范围时全量回退。 |
| Explicit Approval | 修改 `.virgo` 权威文件必须 Preview → 确认 → 指纹复核 → 锁 → 备份 → 原子写 → 验证。 |
| Compatibility | 不升 Contract v2、不升 workspace v4、不改 TODO 格式、不改 AI Feed。 |
| Separation | Audit Verdict、Completion Gate、Evidence Validation、Finding Lifecycle 相互独立。 |

## 3. 系统分层

| 层 | 职责 | 产物 | 权威性 |
|---|---|---|---|
| 项目权威层 | 项目身份、规范、路线、任务 | `.virgo/project.yaml`、`.virgo/acceptance.yaml`、`.virgo/roadmap.yaml`、`TODO.md`、`TODO.archive.md`、`.virgo/sessions/` | 项目级权威 |
| Discovery | 发现输入、类型、结构、来源和能力边界 | Inventory、Audit Input Manifest、Type Profile | 派生（可重建） |
| Evidence & Audit | 采集证据、执行规则、检测偏差、保留审计上下文 | Evidence、Finding、AuditRun、Snapshot、Ruleset Snapshot | 历史（追加） |
| Project Modeling | 整合事实、意图、结构、依赖与历史 | Project Graph、Overview、Provenance | 派生 + 人工批准意图 |
| Planning | 规划目标差距、路径、里程碑与模块演进 | Goals、Workstreams、Milestones、Proposals | 人工批准 + 派生建议 |
| Standards & Alignment | 按项目类型生成可执行规范并对齐外部 Agent | AGENTS.md 提案、Skills 提案、Ruleset、Prompt/Review | 提案；写入需确认 |
| Continuous Verification | 检测变化、重验受影响结论 | Model Delta、Stale Findings、Roadmap Proposal | 派生 |

### 3.1 持久化边界

- 项目内文件承载可共享、可审查的项目级事实：项目身份、Acceptance Rules、Roadmap、任务、Session 记录。
- 本机库承载索引、Snapshot、AuditRun、Ruleset Snapshot、Finding、Evidence 元数据、Evidence Copy、Retention Log。
- 派生索引（知识索引、Input Manifest 缓存、反向索引）可重建，不得成为权威。
- 批准决策、项目规范、项目级模型不得被扫描覆盖。
- 被引用的 Snapshot、Ruleset Snapshot、AuditRun、Finding 不得被 GC 删除。

## 4. 数据流

```text
Project Root ──► Discovery ──► Inventory / Type Profile / Audit Input Manifest
                                         │
                                         ▼
                              Snapshot (complete|partial|failed)
                                         │
              Ruleset (preset/contract/acceptance/frontmatter)
                                         │
                                         ▼
                     Audit Engine ──► AuditRun + Rule States
                          │                    │
                          │                    ├──► Finding（Active/Stale/Superseded/Resolved）
                          │                    └──► Evidence（含 Evidence Copy）
                          ▼
                    Project Model（正向事实：Goal/Decision/Module/Dependency/…）
                          │
                          ├──► Roadmap（Workstream/Milestone/Proposal）
                          ├──► Standards（Profile → AGENTS.md/Skills/验收规则提案）
                          └──► Continuous Verification（变化 → 受影响结论失效/重验）
```

关键约束：

- AuditRun 绑定开始时的 Snapshot；Snapshot 记录完整或部分状态。
- Finding 是项目模型的“偏差视图”，不是项目模型本身。
- Roadmap 不得只从 Finding 列表生成；必须结合批准目标、模型、历史和现实约束。
- 外部 Agent 通过 `todo audit prompt` 获取只读任务，通过 `todo audit review` 提交结构化结果；本机 Audit Engine 决定最终证据等级。

## 5. 事实来源与可信度

| 信息 | 优先来源 | 不可作出的推断 |
|---|---|---|
| 当前实现 | 当前代码、配置、可验证运行/测试证据 | 不能只凭 README/TODO 宣称已实现 |
| 产品意图 | 用户确认、批准需求、决策记录 | 不能从代码或 commit 推断意图 |
| 计划 | Roadmap、TODO、明确计划文件 | 计划任务不等于已实现 |
| 验证状态 | 测试结果、CI 记录、可重复验证 | 测试文件存在不等于测试通过 |
| 演进历史 | Git log/diff、文档变更、会话记录 | commit 不等于任务完成或决策批准 |

证据等级统一为 `Verified / Supported / Suspected / Inference / Rejected`（`Confirmed`）。证据真实性与语义解释可信度分开；无直接证据不能标 `Verified`。详见 [evidence-spec](project-intelligence-evidence-spec.md)。

## 6. 与现有系统的边界

| 现有系统 | 边界 |
|---|---|
| `TODO.md` / `TODO.archive.md` | 继续是任务事实源；不新增平行任务系统；Project Intelligence 只通过映射关联。 |
| `.virgo/project.yaml` | 项目 Contract；不升 v2、不扩字段；Acceptance 规则放独立 `acceptance.yaml`。 |
| `.virgo/sessions/` | 项目级会话历史；Snapshot 固定纳入输入清单，但执行敏感过滤。 |
| AI Feed | 保持现有 `todo.ai-feed.v1` 与封闭状态枚举；不得改造为审计数据库。 |
| workspace.sqlite v4 | 不升级；所有 Intelligence 数据独立库。 |
| reconcile `--apply` | 现有写入流程不顺手重构；审计可复用其证据与判定语义，但不改变其行为。 |
| Desktop/Serve | 复用 `DesktopBackend`/`LockedWriter` 调用链；新增能力统一进入 AuditContext 与 Completion Gate。 |
| 外部 Agent | 复用 CLI 与文件协议；不新增 Runtime/MCP。 |

代码事实（当前仓库，尚未实现 Intelligence）：

- `ProjectContract` 使用 `deny_unknown_fields`（`crates/todo-core/src/contract.rs:168-169`），因此不得直接扩展 Contract 字段。
- workspace schema 为 v4（`crates/todo-core/src/workspace.rs:22`），更高版本拒绝打开（`:560-565`）。
- 现有 `LockedWriter` 面向 TODO 文档（`crates/todo-core/src/lock.rs:15,46`），不能写 YAML。
- AI Feed 状态是封闭枚举（`docs/ai-feed-spec.md:20`），不得复用。
- 仓库当前没有 `audit`、`acceptance`、`roadmap` 或 `intelligence` 模块（全仓检索无对应实现）。

## 7. 为什么基础设施服务于“理解与演进”

- Snapshot 让“项目在某一刻是什么样”可回溯，是演进比较的基线，而不是代码备份。
- AuditRun 让“当时用什么规则、基于什么输入、得出了什么结论”可复现，是验证历史。
- Evidence 让结论可信，但只支撑结论，不替代对项目的正向建模。
- Ruleset Snapshot 让项目标准可版本化，使“规范”成为可执行、可验收的对象。
- Finding 只表达偏差与风险；Project Model 还必须表达目标、模块、依赖、决策与正向状态。
- Roadmap 与 Standards 消费模型、证据和历史，不消费单一 Finding 列表。

## 8. v1 范围与非目标

### 8.1 v1 必须交付

1. 项目发现：类型、技术栈、结构/模块、关键文件、Git 与规范清单。
2. 项目审计：代码/文档/计划/决策一致性检查，可追溯证据。
3. 项目模型：目标、模块、依赖、状态、决策、风险、来源的结构化全景图。
4. 路线规划：目标、多个/零个 Workstream、Milestone、模块演进建议。
5. 规范机制：Project Type Profile 扩展，生成 Agent 规范与验收规则提案。
6. 持续验证基础：手动审计、Session 结束审计、变化后结论失效/重验。
7. 人类控制：Diff、指纹复核、备份、确认与回滚。

### 8.2 v1 不承诺

- 理解任意大型代码库全部语义并保证无误。
- 自动决定产品方向、批准 Roadmap 或修改项目权威文件。
- 替代 GitHub/GitLab、CI/CD、Issue Tracker 或专业架构工具。
- 代码符号级语义索引或 RAG；现有 Markdown FTS5 不是代码索引。
- 后台定时审计、Watcher 自动快照、Git commit hook 自动审计。

## 9. 文档地图与一致性不变量

| 文档 | 负责内容 |
|---|---|
| architecture | 产品定义、分层、数据流、边界、v1 范围 |
| data-model | 实体、关系、权威性、生命周期、DDL 逻辑模型 |
| rule-spec | 规则格式、优先级、版本、执行状态、enforcement |
| evidence-spec | 证据等级、指纹、引文、blob、敏感文件、Finding 生命周期 |
| audit-spec | AuditContext、Input Manifest、触发、增量、退出码、协议 |
| migration-plan | 渐进迁移、兼容、回滚、接入顺序 |
| test-plan | 单元/集成/契约/回归/安全/故障注入 |
| adr | 决策台账、被否决方案、冲突与待批准项 |

跨文档不变量（必须逐字一致）：

- 退出码：`0` 成功/无阻断；`6` 发现阻断性问题或 VPC001；`7` 审计不完整/规则无法执行/输入超限。
- 规则优先级：`Preset < Contract < acceptance.yaml < TODO frontmatter`。
- Finding 状态：`Active / Stale / Superseded / Resolved`，`Suppressed` 为正交维度。
- 规则执行状态：`executed / skipped / errored / partial`。
- 容量（`Confirmed` 设计基线，D1）：Manifest 2,000 文件 / 64 MiB；单文件读取 2 MiB；Review 1 MiB；Evidence Copy 单文件 512 KiB / 单次 8 MiB / 单次最多 256 文件。
- 保留：Snapshot 50 条或 90 天（被引用不清理）；Evidence Copy 正文 90 天；AuditRun/Finding 历史永久保留。
- 数据库：`~/.todo/intelligence/intelligence.sqlite`；不升 workspace v4。

## 10. 关键决策摘要

| 决策 | 状态 | 详见 |
|---|---|---|
| 产品闭环与“模型 ≠ Finding 集合” | Confirmed | 本文 §1、§7；ADR-001 |
| 独立 intelligence.sqlite，不升 workspace v4 | Confirmed | ADR-002 |
| 项目身份 = Registry ID，本地键 | Confirmed | data-model §2；ADR-003 |
| acceptance.yaml 独立、版本化 | Confirmed | rule-spec §2；ADR-004 |
| 规则优先级与 provenance | Confirmed | rule-spec §3；ADR-005 |
| Audit 与 Completion Gate 分离 | Confirmed | rule-spec §5；ADR-006 |
| 完成门白名单 | Confirmed | rule-spec §5.4；ADR-007 |
| 三触发 Snapshot，自动重扫不建快照 | Confirmed | audit-spec §4；ADR-008 |
| Audit Input Manifest 与 digest | Confirmed | audit-spec §3；ADR-009 |
| Evidence 五级 + 内容指纹 + blob | Confirmed | evidence-spec §2–§4；ADR-010 |
| Finding 不可变 + Superseded 链 | Confirmed | evidence-spec §7；ADR-011 |
| Finding ID 公式 | Confirmed | data-model §1；ADR-031；D8 |
| 增量审计与全量等价 | Confirmed | audit-spec §6；ADR-012 |
| Ruleset Snapshot 单一权威 | Confirmed | data-model §4；ADR-013 |
| Snapshot/Evidence Copy 保留 | Confirmed | audit-spec §9；ADR-014 |
| LockedRawWriter 先行 | Confirmed（Phase 1） | migration-plan §4；ADR-015 |
| Prompt/Review 无 Runtime | Confirmed | audit-spec §8；ADR-016 |
| Project Root 唯一审计根 | Confirmed | audit-spec §2；ADR-017 |
| 逐规则执行状态 | Confirmed | rule-spec §6；ADR-018 |
| 不接 watcher/定时器/commit hook | Confirmed | audit-spec §4；ADR-019 |
| 容量数值 | Confirmed（设计基线，D1） | 本文 §9；ADR-022 |
| TODO 高版本兼容策略 | Confirmed（v1 审计拒绝，完整只读 Deferred） | ADR-023；D2 |
| VPC001 子规则拆分 | Confirmed（保留 VPC001 + sub_rule_id） | rule-spec §7；ADR-024；D3 |
| 文档冲突登记 | Open（待修订旧文档） | ADR-025 |

完整决策台账见 [adr](project-intelligence-adr.md)。
