# Virgo Project Intelligence：历史设计恢复、现状审计与重新实施任务书

> 用途：交给负责 Virgo / ToDo 仓库的 AI Agent。  
> 工作方式：先检查真实进度，再恢复设计与决策，随后按可确认范围继续实施。  
> 重要：历史文档是设计依据，不是当前代码事实；历史方案中的“建议”不自动成为用户批准。

---

## 0. 本次任务目标

我已经遗忘了大部分历史讨论。请你从项目仓库、现有文档、Git 历史、测试、历史审计报告和本任务附带的设计资料中，恢复 Virgo Project Contract / Project Intelligence 的原始设计与实施状态，并在此基础上重新推进实现。

你需要完成四件事：

1. **恢复设计**：弄清楚 Virgo 最初要解决什么问题、Project Contract 与 Project Intelligence 的关系、原定架构、数据模型、功能边界和实施路线。
2. **现查进度**：逐项检查当前仓库已经实现、部分实现、未实现、存在冲突或无法确认的内容。不得把设计文档、TODO、Commit 或旧报告当成当前实现证据。
3. **重建执行计划**：将历史设计、现有实现、历史决策、未决事项和当前技术约束合并成一条可执行路线。
4. **继续实施**：对已经明确、无重大未决决策、可逆且处于本任务范围内的工作继续实施；遇到会改变数据权威、破坏兼容、产生不可逆影响或需要用户产品决策的事项，先隔离该工作流并提交具体决策请求，不要因此停止所有独立工作。

这不是要求你重新发明一套产品。**优先恢复并延续已经形成的 Virgo 设计；只有发现原设计存在事实冲突、关键缺口或与当前代码不兼容时，才提出修订。**

## 1. 历史资料清单与读取顺序

请先读取随本任务提供的文件，再在仓库和可访问的历史资料中查找以下文件。文件名可能因导出方式略有变化，允许通过标题和内容识别，但必须记录实际找到的路径。

### A. 必须阅读的核心设计

| 优先级 | 历史资料 | 重点用途 |
|---|---|---|
| P0 | `project-intelligence-v1-v1.1-decision-review.html`（本次附带） | v1 → v1.1 决策对照；事实来源；Audit / Completion Gate；Acceptance；Snapshot；Finding / Evidence；LockedRawWriter；外部 Agent Review；未决事项和阶段授权 |
| P0 | `project-intelligence-v1-final-agent-execution-plan.html` | Project Intelligence v1 产品定位、六段能力闭环、Project Graph/DAG、事实来源、系统分层、数据模型、8 份 Phase 0 文档及 Phase 1A–1G 路线 |
| P0 | `index(1).html`（标题为 `Virgo Project Contract 项目规范与 Agent 工作流`） | Project Contract v1.0；Workspace / Project / Source；文档角色映射；项目接管；Virgo Project Memory Skill；Hooks / CI；环境快照；项目总览；原始阶段 0–5 实施计划 |

### B. 必须查找的历史核对与决策材料

| 资料 | 已知内容 / 用途 |
|---|---|
| `粘贴的 Markdown (1)(2).md` | Q21–Q25 与当前代码兼容性；Q26–Q30 的技术调查、推荐方案和待决策问题；包括重要 P0/P1 风险 |
| `粘贴的文本 (1)(3).txt` | Q21–Q25 技术核对与 Q26–Q30 后续调查的另一份记录；核查是否为重复版本或增量版本 |
| `粘贴的文本 (1)(2).txt` | Q21–Q25 决策摘要、能力 EXISTING / EXTEND / NEW / CONFLICT / UNKNOWN 分类及待决策事项 |
| Q31–Q35 相关记录 | v1 后续架构决策。必须搜索，不得假设不存在 |
| Q36–Q47 相关记录 | 后续只读技术核查。必须搜索，并确认是否已形成正式结论或 ADR |
| 原始 ADR / decision log / user approvals | 恢复用户明确批准、拒绝、暂缓和未决定的事项 |

### C. 资料优先级与冲突规则

遇到资料冲突时，按以下规则处理：

1. **用户明确的最新决策或批准记录**优先于旧方案中的待决策项。
2. 正式 ADR / 决策记录优先于未确认的执行提案。
3. `Project Intelligence v1.1 Decision Review` 用于理解 v1 的技术补充和未决问题，但其中标记为 Pending / Proposed 的内容仍不是批准。
4. Project Intelligence v1 Final Plan 定义产品目标、模型和分阶段路线。
5. Project Contract v1.0 提供基础规范、接管、Agent 工作流和 UI 方案。
6. 当前代码、测试和 Git 是判断“现在实际实现了什么”的依据，不用于反推用户最初想要什么。
7. 如果无法找到 Q31–Q47、原始裁决或某份正式交付文档，应标记 `NOT_FOUND / UNKNOWN`，不得自行补写成已确认决策。

请为每份资料记录：文件路径、版本或 Commit（若可得）、修改时间（若可得）、文档角色、是否为权威来源、是否有更新版本。

---

## 2. 产品目标与不可擅自改变的边界

### 2.1 Project Intelligence 的核心定位

Project Intelligence 是 Virgo 中持续理解项目并辅助项目正确演进的智能系统。它需要通过项目代码、文档、计划、Git 历史、测试、决策和项目规范，回答：

- 项目是什么？
- 用户希望项目实现什么？
- 项目目前真实做到哪一步？
- 为什么项目发展成当前状态？
- 项目有哪些模块、依赖、约束和并行工作流？
- 接下来应该往哪里走？

历史定义的能力闭环为：

`Discovery → Audit → Modeling → Roadmap → Standards / Agent Alignment → Continuous Verification`

六个能力的职责：

- **Discovery**：识别项目类型、技术栈、目录结构、模块边界、入口、依赖、文档、测试、Git 状态和现有规范。
- **Audit**：核对代码、文档、计划、决策和 Git 的一致性，识别实现与预期的偏差。
- **Modeling**：整合目标、批准决策、模块、组件、依赖、约束、状态、风险、历史和来源。
- **Roadmap**：结合批准目标、项目模型、模块依赖和现实约束，规划多条或零条 Workstream、Milestone 和模块演进。
- **Standards & Alignment**：按项目类型形成 Agent 指令、Skills、MCP 使用约定和可验证的工程验收规则提案。
- **Continuous Verification**：项目资料或代码变化后，使受影响的结论失效或重新验证，展示模型差异和路线建议。

### 2.2 明确非目标

以下是历史方案反复强调的产品边界，除非找到用户明确的新决策，不得擅自改变：

- 不把 Virgo 变成内置 Agent Runtime；外部 Agent 继续负责实际分析和执行循环。
- 不把 MCP 变成 Project Intelligence 的必要依赖。
- 不替代 ToDo / TODO.md：TODO.md 继续是当前任务状态的事实源。
- Project Model / Roadmap 解释任务服务哪个目标、关联哪些模块和依赖，不另造平行任务系统。
- 不把 Audit / Finding 列表等同于 Project Intelligence；Project Model 必须表达正向事实、意图、结构、依赖和演进。
- 不从代码或 Git Commit 推断用户意图、决策批准或任务完成。
- 不强制每个项目只能有一条主线；允许多主线、无主线、支线、模块独立演进和跨模块依赖。
- 不为了新功能重构无关模块。
- Agent 对项目权威文件默认只读；修改前必须生成提案 / Diff，并按既定授权确认。

### 2.3 事实来源职责

| 信息 | 权威来源 | 不能作出的推断 |
|---|---|---|
| 当前实现 | 当前代码、配置、可验证运行 / 测试证据 | 不能只凭 README / TODO 宣称已实现 |
| 产品意图 | 用户确认、批准需求、决策记录 | 不能从代码或 Commit 推断 |
| 任务状态 | 映射的 TODO.md / TODO.archive.md 等任务文件 | 数据库列表不能覆盖任务文件事实 |
| 项目身份与项目级规范 | 项目内 `.virgo/project.yaml` 等 Contract 文件 | 不能只依赖某台机器上的本地路径 |
| 本机项目注册 | 用户级 `workspace.sqlite` | 它不是跨机器的项目权威来源 |
| 审计历史 / Snapshot | 独立 Intelligence 本地存储（按设计） | 不应把大量机器派生数据塞进项目仓库 |
| 验证事实 | 测试、CI、可复现检查结果 | 测试文件存在不等于测试通过 |
| 演进历史 | Git log / diff、文档变更、Session 记录 | Commit 不等于任务完成或决策批准 |

---

## 3. 现查仓库：先建立真实基线

第一轮必须只读。先确认仓库身份和当前工作区，不要立即修改代码或配置。

### 3.1 仓库与工作区

- 确认仓库根目录、`git remote -v`、当前 Branch、HEAD、最近相关 Commit。
- 检查 `git status --short`、未提交修改、未跟踪文件、Stash 和 Worktree。
- 确认目标仓库是否确实为历史方案标注的 `lens077/ToDo`；不要因文档写了该仓库就假设当前工作目录必然正确。
- 不覆盖、清理、Reset、Checkout 或 Stash 用户已有修改。
- 记录当前项目的实际版本与历史审计使用的 Commit 是否一致。

### 3.2 现有架构与实现盘点

优先核查以下现有模块和能力（名称仅作为历史线索，必须以当前仓库为准）：

- CLI 命令注册、错误码和 JSON / emit 协议。
- Markdown 任务解析、TODO frontmatter、任务 ID、依赖和 archive。
- Project / Workspace / Registry / Source 数据模型与 SQLite schema。
- Project Profile / 项目类型字段及 UI 写入路径。
- Contract parser / checker / adoption / document-role mapping。
- 文件写入、Diff、锁、指纹、备份、恢复和并发修改检测。
- `todo align`、`todo scan`、`todo lint`、`todo reconcile`、`todo evidence` 等现有命令的真实职责。
- Session Begin / Finish、Git HEAD 记录及 Session 持久化。
- Hooks 安装、更新、卸载和 CI 工作流。
- Desktop / Serve / CLI 的行为一致性。
- Knowledge / FTS 索引是否发现 `.virgo`、隐藏目录和 YAML 文件。
- 现有测试、CI、文档及实际用户流程。

### 3.3 必须生成能力差距矩阵

逐项使用以下状态，不得只写“基本完成”：

- `EXISTING`：当前代码已实现，且有可定位证据。
- `EXTEND`：已有实现可复用，但需修改或补齐。
- `NEW`：当前没有实现，需要新建。
- `CONFLICT`：当前实现或规范与历史设计冲突。
- `UNKNOWN`：资料不足，无法确认。
- `NOT_APPLICABLE`：当前产品范围不需要。

表格至少包含：

| Capability / Decision | Historical Design | Current Implementation | Evidence (path:symbol/test) | Status | Gap / Risk | Recommended Action |
|---|---|---|---|---|---|---|

任何 `EXISTING` 必须附代码位置或测试名称；任何 `VERIFIED` 必须有可复核执行证据。历史审计中的行号可能已变化，必须重新定位。

### 3.4 必须输出的现状报告

生成 `VIRGO-REIMPLEMENTATION-BASELINE.md`，包含：

1. 仓库与工作区基线。
2. 已找到的历史设计文档清单。
3. 已找到的 Q21–Q47 决策与核对资料清单。
4. 产品目标与不可改变的边界。
5. 当前实现矩阵（EXISTING / EXTEND / NEW / CONFLICT / UNKNOWN）。
6. 历史结论与当前代码不一致的地方。
7. P0 / P1 风险。
8. 尚未找到的资料和无法确认的决策。
9. 推荐的重实施顺序。
10. 当前工作区保护声明。

---

## 4. 历史设计中的具体交付物

### 4.1 Project Contract v1.0 方案

历史方案的原始实施计划是：

| 阶段 | 目标 | 预期产出 |
|---|---|---|
| Stage 0 | 仓库审计 | 架构图、可复用模块、测试覆盖、差距分析 |
| Stage 1 | Project Contract | Schema v1、解析与校验、文档角色、路径安全检查 |
| Stage 2 | 项目接管 | 候选文档扫描、角色映射预览、Diff、备份、并发修改检测、写入与恢复 |
| Stage 3 | Skill 与 Agent 适配 | Virgo Project Memory Skill、通用 Agent 指令、幂等安装 / 卸载、宿主适配 |
| Stage 4 | CLI / Hooks / CI | Contract 检查、JSON 输出、Hook 集成、CI 示例和远程强制检查 |
| Stage 5 | Desktop 总览 | Workspace、Project 详情、文档映射、规范健康、环境快照、活动时间线 |

历史 Contract 文件结构是设计示例，不是强制新建同名文件；先检查现有文件和权威来源：

```text
project-root/
├── .virgo/
│   └── project.yaml
├── AGENTS.md
├── TODO.md
├── CONTEXT.md
├── DECISIONS.md
└── docs/
    ├── architecture.md
    └── runbook.md
```

`project.yaml` 负责项目身份、来源、文档映射和 Agent 策略；项目文档继续使用现有文件名和路径。Contract 是机器可读项目声明，不承载项目全部知识。

文档角色至少核查：`tasks`、`plan`、`architecture`、`progress`、`runbook`、`decisions`、`environment`、`handoff`、`agent_instructions`。

项目接管流程：扫描 → 角色映射 → 诊断 → 生成提案 → 预览 Diff → 备份并确认 → 安装与验证 → 报告。

Skill 建议目录：

```text
skills/virgo-project-memory/
├── SKILL.md
├── references/
│   ├── project-contract.md
│   ├── document-roles.md
│   ├── update-policy.md
│   └── handoff-format.md
└── scripts/
    ├── check-project.sh
    └── check-handoff.sh
```

Skill 的关键工作流：开始前读取 `.virgo/project.yaml`、Agent 指令、当前任务与验收条件、相关架构 / 进度 / 环境 / 运行文档；结束前更新受影响文档、记录验证结果和未解决问题、运行 Contract 检查、生成交接摘要。

### 4.2 Project Intelligence v1：八份正式设计文档

历史 v1 执行方案要求将设计收敛为以下 8 份文档。先在仓库中定位现有版本；若缺失或明显不完整，再按历史方案和 v1.1 决策审查恢复，不要重复创建不同命名的副本。

| 文件名 | 必须覆盖 |
|---|---|
| `project-intelligence-architecture.md` | 产品定位、能力闭环、架构分层、数据流、产品边界、v1 范围 |
| `project-intelligence-data-model.md` | Project Graph / DAG、Goal、Decision、Module、Dependency、Constraint、Workstream、Milestone、Task Mapping、Finding、Evidence、Snapshot、AuditRun、Ruleset、Provenance 和生命周期 |
| `project-intelligence-rule-spec.md` | Project Type Profile、规则 Schema、适用范围、reads、dependencies、enforcement、优先级、版本和错误语义 |
| `project-intelligence-evidence-spec.md` | Evidence 等级、逐字引用、行区间、SHA-256、Git blob OID、敏感文件、Evidence Copy、Finding 生命周期 |
| `project-intelligence-audit-spec.md` | AuditContext、Input Manifest、Snapshot / AuditRun、触发策略、规则状态、增量 / 全量回退、CLI / Serve / Desktop 错误语义、容量 |
| `project-intelligence-migration-plan.md` | 渐进迁移、兼容性、独立 SQLite、CLI / API / UI 接入顺序、迁移和回滚 |
| `project-intelligence-test-plan.md` | 单元、集成、契约、回归、兼容、安全、故障注入、退出码、并发、回滚、部分失败、增量与全量等价性 |
| `project-intelligence-adr.md` | 已确认决策、建议默认、未决问题、被否决方案、技术冲突、原因、影响和用户待批准项 |

八份文档必须互相引用，术语、状态、退出码、优先级、路径、容量、生命周期保持一致。每个数据字段都要说明用途、来源、权威性、派生性、生命周期和删除规则。每条规则都要说明输入、输出、适用范围、失败语义、阻断行为和测试方式。

**注意**：Project Intelligence v1 的 Phase 0 原计划是“冻结八份设计文档”，不是代码实现；Phase 1 才是工程实施路线。当前用户已重新启动重实现任务，因此请重新评估该阶段是否已有交付，不能机械地把旧的“尚未授权”状态当作当前状态，也不能把历史待决策事项自动当成已批准。

### 4.3 Project Intelligence v1 Phase 1A–1G 实施路线

在确认当前代码基线后，按依赖关系推进：

1. **1A 数据与契约**：独立 Intelligence 存储、schema/version、项目身份关联、canonical digest、事务、备份。
2. **1B Discovery 与 Evidence**：输入清单、首批 Project Type Profile、证据采集、敏感信息过滤、Snapshot。
3. **1C Audit Engine**：规则执行、Finding 生命周期、AuditRun、规则版本、退出码、部分失败。
4. **1D Project Model**：Goal / Decision / Module / Dependency / Status / Provenance DAG；正向事实与 Finding 分离。
5. **1E Roadmap**：多个或零个 Workstream、Milestone、模块演进、TODO 显式映射提案。
6. **1F Standards & Alignment**：项目类型规范、Agent.md / Skills / 验收规则提案、Prompt / Review。
7. **1G UI 与持续验证**：项目全景、审计差异、模型关系、路线规划、规范对齐、历史、显式触发和结论重验。

不要默认必须一次实现全部。每个阶段应有输入、可验证产出、测试和回滚方式。允许独立工作流并行，但必须处理跨阶段依赖。

---

## 5. v1.1 中必须保留的关键技术设计

### 5.1 三种 Enforcement 模式与 Completion Gate 分离

- `Observe`：只报告普通 Finding，不阻断普通任务完成。
- `Guided`：报告并建议修复；普通 Finding 不阻断完成。
- `Enforced`：仅对明确声明 `applies_to: completion` 的规则阻止完成。
- `VPC001` 在任何模式下始终是阻断问题。
- `exit 6` 表示明确阻断问题；`exit 7` 表示检查不完整或无法可靠判断。`exit 7` 不能当作通过。
- Audit Verdict 回答本次审计发现什么、执行是否完整；Completion Gate 回答某个任务能否完成。二者独立。
- 只有明确配置到 Completion Gate 的规则有资格阻断任务完成。普通文档漂移、普通链接、Git 历史问题默认属于审计发现，不自动阻断。
- 必须统一 CLI、Desktop、Serve 和 Hooks 的判定，不能出现本地通过但 UI 拒绝、Hook 忽略 exit 7 等分歧。

### 5.2 Acceptance 规则文件

历史 v1.1 设计建议新增 `.virgo/acceptance.yaml`，而不是直接向旧 `project.yaml` 添加可能导致旧二进制整体拒绝的新字段。

- 顶层包含 `schema_version`、`requires.tool`、`policy` 和 `rules[]`。
- 规则使用稳定 ID、封闭的 `kind`、severity、适用范围等字段。
- 优先级建议：`Preset < Contract < acceptance.yaml < TODO frontmatter`，逐规则解析并记录 provenance。
- 未知字段不能静默丢弃；要警告并保留原文。
- 工具版本或 Schema 不兼容时必须清楚报告，不能假装完整理解。
- 具体版本降级语义仍需核对最新 ADR / 用户决策。

### 5.3 Project Model 与 Roadmap

- Project Model 是目标、批准决策、模块、组件、依赖、约束、状态、风险、来源和演进关系的结构化表达。
- 底层允许形成 DAG；Workstream 是规划视图，不是强制底层实体。
- Milestone 必须有可验证结果、依赖、范围和完成条件。
- Roadmap 必须综合批准目标、Project Model、Finding、Git 历史、模块依赖和现实约束，不能只由 Finding 列表生成。
- TODO.md 仍是任务事实源；Roadmap 只通过显式映射关联 TODO，不复制任务完成状态、证据或生命周期形成第二事实源。
- 历史建议 Roadmap 存 Goals / Tracks / Milestones 和任务映射；lifecycle / completion / evidence 尽量派生，避免双重事实源。

### 5.4 Snapshot / Manifest / AuditRun

- Snapshot 和 Audit 默认保存在本机独立 Intelligence 存储，可导出，不自动提交到项目仓库。
- 每次审计建立 Input Manifest，列出文件被纳入、排除、缺失、读取失败或超限的状态。
- 历史建议重点输入包含 `.virgo/project.yaml`、`.virgo/acceptance.yaml`、`.virgo/roadmap.yaml`、`.virgo/sessions/**`、`TODO.md`、`TODO.archive.md` 和规则声明的 reads。
- Snapshot / AuditRun 必须记录 HEAD、worktree 状态、dirty paths、Ruleset digest、schema/tool 版本、输入范围、触发来源、时间、退出码、规则状态和证据校验结果。
- 触发类型：`manual`、`session`、`auto`。自动刷新派生索引不应误生成 Snapshot。
- Session Begin 记录起始 HEAD；Session Finish 记录结束 HEAD 和 worktree。先保存 Session，再按规则生成 Snapshot。Session 失败不能伪造成功 Snapshot。
- 建议独立 `~/.todo/intelligence/intelligence.sqlite`，避免升级现有 `workspace.sqlite` v4；当前实现必须重新确认后才能决定是否沿用。
- 事务失败、输入超限、规则错误或读取不完整，应标 `partial/failed`，不得留下看似完整的半成品。

### 5.5 Finding / Evidence

- 证据等级：`Verified / Supported / Suspected / Inference / Rejected`。
- Evidence 尽可能包含逐字引文、行区间、文件 SHA-256、Git blob OID 和 Snapshot 关联。
- 行号仅是定位锚点，不能单独证明证据有效；需校验引用内容和来源版本。
- Finding 生命周期：`Active / Stale / Superseded / Resolved`；`Suppressed` 表达用户接受风险或隐藏提醒，不等于修复。
- `Resolved` 必须由完整有效的后续审计证据产生；AI Agent 不能自行把自己的 Finding 标记为 Verified / Resolved。
- Evidence 正文副本过期，不代表 Finding 自动 Resolved；保留摘要、哈希和定位，并按规则重新验证。

### 5.6 外部 Agent Prompt / Review

- Virgo 不内置模型运行时；外部 Agent 执行分析，Virgo 本地程序核验结果。
- 历史命令建议：`todo audit prompt`、`todo audit review <review-file>`，协议建议 `todo.audit.prompt.v1` / `todo.audit.review.v1`。
- Review 必须绑定 AuditRun 的 Snapshot 与 Ruleset；上下文变化时结论降级为 Stale / Suspected。
- Agent 输出的文件路径、行号、逐字引用必须由本地程序重新核对。
- 所有项目权威文件写回先展示 Diff，再由用户确认。

### 5.7 安全写回

历史方案提出通用 `LockedRawWriter`：

`Read → Parse → Preview Diff → Fingerprint → Lock → Revalidate → Backup → Atomic Write → Verify → Rollback`

写入前必须确认预览时的文件指纹仍一致；并发修改时停止写入。失败时恢复原始字节，不能留下伪造成功记录。先确认当前已有的 `LockedWriter` 是否仍只绑定 TODO 解析，再决定如何复用。

---

## 6. 必须重新核查的历史 P0 / P1 风险

以下是历史只读审计报告发现的风险，不代表当前版本仍然存在。必须重新检查：

- **P0：**直接向 `project.yaml` 增加新字段可能使旧二进制无法打开项目或执行 Contract 操作。
- **P0：**把 Snapshot / Audit 表加入 `workspace.sqlite` 可能导致 schema 版本升级，使旧二进制拒绝打开整个数据库；历史方案因此建议独立 Intelligence 数据库。
- **P1：**Knowledge scan 非事务，失败可能留下半状态。
- **P1：**持久化 `DefaultHasher` 不适合作为跨版本稳定内容指纹或去重键；应核查是否改为规范化 SHA-256。
- **P1：**Desktop 缺少 `.virgo` 权威文件写入路径，可能造成 SQLite 和项目文件双源漂移。
- **P1：**Archive 可能导致依赖死锁；需核查跨文件依赖、unarchive、dry-run 和归档前依赖检查。
- **P1：**Hooks 可能丢弃 exit 7，使审计不完整被误读为干净通过。
- **P1：**CLI / Desktop / Serve 的 Evidence 判据可能不一致。
- **P1：**历史文档对任务 ID 全局唯一与跨 Source 局部唯一存在冲突。
- **P1：**Contract 文档声称具备的指纹预览、锁和备份，在实际 adopt / install 路径中可能没有实现。

发现已解决时，提供当前证据；发现仍存在时，保留 Finding ID 或建立可追溯的新 ID；无法确认时标 UNKNOWN。

---

## 7. 历史未决事项：不得擅自替用户拍板

至少建立以下 Decision Register，并搜索是否已经存在后续裁决。这里列出的是历史资料中的问题，不代表现在仍未决；必须先查后判：

| 决策主题 | 历史问题 | 处理要求 |
|---|---|---|
| Q21 项目类型权威位置 | 直接写 `project.yaml`，还是先放入 `acceptance.yaml` 以减少旧二进制破坏？ | 搜索用户最终裁决；核实现状后决定 |
| Q22 Intelligence 存储与触发 | 独立 `intelligence.sqlite` 还是升级 workspace DB；Snapshot 触发策略 | 先验证兼容性与已有实现 |
| Q23 规则优先级与统一完成门 | Preset / Contract / Acceptance / TODO frontmatter 的优先级；统一 Completion Gate | 不改变现有行为，直到有明确决策 |
| Q24 三模式语义 | Observe / Guided / Enforced、exit 6 / 7、Hook 和 Desktop 入口 | 核查现有错误契约与脚本兼容性 |
| Q25 Roadmap / Archive | Roadmap 是否保存生命周期；archive 是否写映射；状态派生还是落盘 | 不新增第二任务事实源 |
| Q26 Acceptance 版本兼容 | `requires` 违例与更高 Schema 的处理方式 | 检查是否已有 ADR；否则保留待裁决 |
| Q27 Roadmap 写入权威 | 显式 archive 是否自动写映射；生命周期状态是否派生 | 未确认前避免隐式写入 |
| Q28 项目身份键 | Registry ID / Path / Contract ID 还是引入 UUID | 不升级 DB 或改变身份键，直到验证迁移方案 |
| Q29 Enforcement 错误契约 | CLI 6、Serve 422、Desktop 文本前缀、Guided 写成功但返回 6 | 必须考虑脚本行为和三端一致性 |
| Q30 任务 ID 唯一性 | 仅 TODO.md + archive，还是全 Project Source | 先恢复冲突规范和用户选择 |
| 证据与 Snapshot 容量 | Manifest 文件数、总量、单文件大小、Evidence Copy 保留期、Snapshot 保留 | v1.1 中的数值是 Proposed Default，不是已批准值 |
| TODO 高版本兼容 | 只读提示、Warning、硬错误或版本门禁 | 不要破坏现有 TODO 文件 |
| Desktop 编辑范围 | v1 只读展示 Acceptance / Roadmap，还是允许编辑 | 以最新明确决策为准 |
| 历史清理入口 | 是否提供 `todo audit gc`，是否禁止 Finding 硬删除 | 以数据保留和可追溯性为依据 |

对每项决策记录：原始问题、选项、历史推荐、用户最终答复、当前状态、证据、影响模块、实施约束。

状态仅使用：`CONFIRMED / PROPOSED / PENDING / DEFERRED / REJECTED / SUPERSEDED / UNKNOWN`。

---

## 8. 实施方式与授权边界

### 8.1 本任务允许的工作

- 读取仓库、文件、Git 历史、测试和 CI 结果。
- 生成现状审计报告、差距矩阵、决策登记表和实施计划。
- 补齐或更新 Project Intelligence 的设计文档（先检查现有文件并展示 Diff；不覆盖用户工作）。
- 在历史设计明确、当前代码核实、无关键待决策依赖的前提下，继续实现局部、可逆、可测试的工程工作。
- 编写和运行与当前实施单元直接相关的本地测试。
- 为下一阶段生成明确任务和交接记录。

### 8.2 未经单独确认不得执行

- 破坏性数据库迁移、删除或重建用户数据。
- 改变权威数据源、项目身份主键、跨项目身份关联策略。
- 大范围修改 TODO 格式或任务 ID 语义。
- 将历史 Proposed Default 作为已批准的行为策略。
- 生产环境变更、部署、发布、外部服务付费开通。
- Git Commit、Push、Merge、Release 或 Deploy。
- 删除、重置或覆盖用户已有工作区变更。

用户当前要求重新实现，意味着可以重新启动现状审计和实施工作；但这不等于自动批准历史遗留的所有产品决策或危险迁移。

### 8.3 执行原则

- 先做最小必要调查，不重复已完成且仍然有效的工作。
- 对独立工作流并行推进，但先识别文件冲突和依赖关系。
- 某个未决事项只阻塞依赖它的工作，不要冻结全部项目。
- 优先修复真实 P0 / P1 阻塞，再实施基础设施，再推进模型与 UI。
- 不为理论上的罕见情况增加大量不必要复杂度；但数据损坏、兼容性破坏和权限越界属于重大风险。
- 每个实现单元完成后立即记录改动和证据，不要等整个阶段结束才补报告。

---

## 9. 推荐的重新实施顺序

实际顺序必须以现状审计结果调整。以下是历史设计依赖关系的默认建议，不是要求推倒重来。

### Step 0：恢复基线

交付 `VIRGO-REIMPLEMENTATION-BASELINE.md`、能力差距矩阵、历史决策登记表和阶段建议。确认 8 份正式设计文档是否存在、是否完整、是否互相冲突。

### Step 1：Project Contract 基础

如果现状确实缺失，再补齐：

- Contract Schema 与严格校验。
- 项目身份、Source 和文档角色映射。
- `.virgo` 路径和安全检查。
- 文档接管预览、Diff、备份、并发修改检测和恢复。
- Virgo Project Memory Skill / Agent Instructions。
- CLI Contract Check 和结构化输出。

### Step 2：项目接管与工作流集成

如果现状确实缺失，再补齐：

- 文档发现和角色映射向导。
- 不覆盖已有用户文档的幂等 Agent 指令安装。
- Session Begin / Finish 和交接摘要。
- Hooks / CI 规则一致性。
- 环境快照和活动时间线。

### Step 3：Project Intelligence 工程基础

按历史 Phase 1A–1C 推进：

- 独立 Intelligence 存储及版本化。
- 输入 Manifest、Snapshot 和稳定 digest。
- Evidence / Finding / Ruleset / AuditRun。
- Audit 事务、partial / failed 状态和退出码。
- 安全保留和显式 GC。

### Step 4：项目理解与建模

按历史 Phase 1D–1F 推进：

- Goal / Decision / Module / Dependency / Constraint / Status / Provenance。
- Project Graph / DAG。
- Workstream、Milestone 和 Roadmap。
- TODO 显式映射，不复制任务状态。
- Project Type Profile、Agent Standards、Prompt / Review。

### Step 5：UI、全景与持续验证

按历史 Phase 1G 推进：

- Workspace / Project Overview。
- 项目真实阶段、当前里程碑、阻塞和下一步。
- 目标、模块、依赖、Workstream、Milestone 全景。
- Audit 历史、Finding 变化、Evidence 和 Model Delta。
- Session / Agent 近期活动与交接状态（不把“有记录”误判为 Agent 正在运行）。
- 变化后重新验证受影响结论。

### Step 6：验收与交接

- 对照每个阶段的验收条件。
- 运行必要单元、集成、契约、回归和 E2E 测试。
- 记录未覆盖范围、风险和剩余用户决策。
- 生成下一轮可继续执行的交接文档。

---

## 10. 交付要求

### 第一份交付：现状与恢复报告

文件：`VIRGO-REIMPLEMENTATION-BASELINE.md`

至少包含：

- 仓库身份、Commit、Branch、工作区状态。
- 已找到的全部历史设计与审计资料。
- v1.0 / v1 / v1.1 的关系与冲突。
- Q21–Q47 决策恢复结果，标清缺失记录。
- 八份正式设计文档的存在性、完整性和当前权威版本。
- 当前实现的 EXISTING / EXTEND / NEW / CONFLICT / UNKNOWN 矩阵。
- P0 / P1 风险和建议执行顺序。
- 仍需用户决策的事项。

### 第二份交付：实施路线与任务分解

文件：`VIRGO-REIMPLEMENTATION-PLAN.md`

每个阶段 / 任务必须写明：

- Objective / Scope / Non-goals。
- Inputs / Dependencies。
- 当前已有实现及复用位置。
- 需要新增或修改的文件 / 模块。
- 预期数据和用户行为变化。
- 风险与回滚方法。
- 自动化验收条件。
- 是否依赖未决策项。
- 可并行的 Agent 工作流。

### 第三份交付：实施记录

文件：`VIRGO-IMPLEMENTATION-LOG.md` 或仓库既有等价记录。

每个工作单元记录：

- 任务 ID / Phase / Agent / 时间。
- 修改文件和核心差异。
- 执行命令及退出码。
- 测试与验证证据。
- 决策引用。
- 未解决问题。
- 下一步精确位置。

### 最终交接

每轮结束输出：

- 已完成且验证的内容。
- 已完成但未验证的内容。
- 未完成和阻塞事项。
- 待用户决策事项。
- 最不确定的判断。
- 当前 Phase / Milestone。
- 各 Agent 工作状态及最后有效更新时间。
- 下一步唯一优先动作，以及可并行工作。

---

## 11. Agent 启动指令

现在开始执行：

1. 检查当前工作区与仓库身份。
2. 读取本任务附带的 v1.1 决策审查文件。
3. 定位并阅读 Project Contract v1.0、Project Intelligence v1 Final Plan、Q21–Q30 技术审计及 Q31–Q47 历史材料。
4. 在只读模式下检查当前代码和文档，生成 `VIRGO-REIMPLEMENTATION-BASELINE.md`。
5. 不要将旧文档的“计划实施”视为当前已经实现；也不要将旧文档中“当时尚未授权”直接当作当前永久禁止。
6. 恢复用户明确决策；未找到的决策保持 UNKNOWN / PENDING。
7. 生成并校准 `VIRGO-REIMPLEMENTATION-PLAN.md`。
8. 对没有关键未决依赖、风险可控、可逆且符合本任务范围的实施单元继续执行；对需要用户决定或危险迁移的部分单独阻塞并提交具体选项。
9. 每完成一个实施单元，更新实施记录、证据和下一步状态。
10. 未获单独授权，不执行生产变更、破坏性迁移、Commit、Push、Merge、Release 或 Deploy。

**最终目标不是重新写一堆计划文档，而是恢复原有设计、准确查明真实进度，并在尊重用户决策和数据安全的前提下，把 Virgo 按照已确认方案重新实现。**
