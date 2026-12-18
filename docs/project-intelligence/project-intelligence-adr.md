# Project Intelligence v1 — Architecture Decision Record

- 状态：Phase 0 决策台账；Phase 1 未授权
- 版本：v1.1-draft
- 关联：[architecture](project-intelligence-architecture.md) · [data-model](project-intelligence-data-model.md) · [rule-spec](project-intelligence-rule-spec.md) · [evidence-spec](project-intelligence-evidence-spec.md) · [audit-spec](project-intelligence-audit-spec.md) · [migration-plan](project-intelligence-migration-plan.md) · [test-plan](project-intelligence-test-plan.md)
- 标记：`Confirmed` 用户已确认，或用户授权 Agent 决策并记录；`Proposed Default` 建议默认值；`Open` 未决；`Deferred` 推迟。

## 1. 决策台账

| ID | 决策 | 状态 | 依据 | 影响 |
|---|---|---|---|---|
| ADR-001 | 产品目标是“理解项目并持续演进”；能力闭环 Discovery → Audit → Modeling → Roadmap → Standards/Alignment → Continuous Verification；Project Model ≠ Finding 集合 | Confirmed | 任务书 §1–§3 | 所有文档；防止退化为纯 Audit |
| ADR-002 | Intelligence 数据使用独立 `~/.todo/intelligence/intelligence.sqlite`；不升级 workspace v4 | Confirmed | Q22 | 数据层、迁移、回滚 |
| ADR-003 | 本地项目身份使用 Registry ID；冗余 canonical_path/contract_project_id；不引入 UUID；relink 显式；删除留 orphan | Confirmed | Q28 | 项目映射、保留、跨机 |
| ADR-004 | `.virgo/acceptance.yaml` 独立承载规则；不扩展 Contract、不升 v2 | Confirmed | Q21 | 规则文件、兼容 |
| ADR-005 | 规则优先级 `Preset < Contract < acceptance.yaml < TODO frontmatter`；逐规则解析并记录 provenance；冲突必须报告 | Confirmed | Q23 | 规则解析、审计 |
| ADR-006 | Audit Verdict 与 Completion Gate 分离；退出码按命令类型分离；VPC001 任何模式 exit 6；6 优先于 7，JSON 保留 partial | Confirmed | Q24/Q36 | CLI/Desktop/Serve、错误语义 |
| ADR-007 | Completion Gate 使用独立 `applies_to: completion` 白名单；纳入 strict note、证据止于 HEAD、测试证据、依赖；VPC001 不自动门禁 | Confirmed | Q37 | 门禁、三入口 |
| ADR-008 | Snapshot 仅 manual / session / audit_run 触发；auto 重扫不建快照；Session 先写后 Snapshot；Session Begin 记 HEAD | Confirmed | Q22/Q46/Q47 | 触发、Session、UI |
| ADR-009 | Audit Input Manifest = 固定控制文件 + 规则 reads；gitignored 可被显式 reads 覆盖（敏感策略除外）；digest 基于完整 Manifest；超限 partial/exit 7 | Confirmed | Q39 | 输入、Snapshot、增量 |
| ADR-010 | Evidence 五级（Verified/Supported/Suspected/Inference/Rejected）+ 引文/行区间/SHA-256/blob/Snapshot；Unverifiable 是 validation 状态，封顶 Suspected | Confirmed | Q31/Q28 | 证据、Finding、Review |
| ADR-011 | Finding 四态 + 正交 Suppressed；内容不可变；supersedes 链；Resolved 只由完整重跑证据产生 | Confirmed | Q32 | 生命周期、历史 |
| ADR-012 | 增量审计以逐文件 SHA-256 为主判据，git diff/porcelain 为候选；无法确认影响范围时全量；增量必须等于全量 | Confirmed | Q33 | 审计引擎、测试 |
| ADR-013 | Ruleset Snapshot 单一权威表，按 digest 去重；AuditRun 引用 + 冗余 digest；规则 ID 稳定、语义变化升版本 | Confirmed | Q34/Q45 | 规则版本、历史复现 |
| ADR-014 | Snapshot 50 条/90 天（被引用不删）；AuditRun/Finding 永久；Evidence Copy 正文 90 天；显式 gc，不建定时器 | Confirmed | Q40 | 保留、GC |
| ADR-015 | 新增 `LockedRawWriter`，Phase 1 前置；Preview/Write 用跨进程 fingerprint token；备份/校验/回滚 | Confirmed | Q41 | 权威文件写入 |
| ADR-016 | 新增 `todo audit prompt` / `review`，协议 v1；不新增 Agent Runtime/MCP；Agent 不得直赋 Verified/Resolved | Confirmed | Q42 | 外部 Agent、CLI |
| ADR-017 | Project Root 为唯一审计根；Task Source 独立登记；CLI 仅 audit 使用 AuditContext；Serve/Desktop 统一 | Confirmed | Q43 | 多源、CLI |
| ADR-018 | 逐规则执行状态 executed/skipped/errored/partial；complete 定义；规则级与 run 级 partial 分开 | Confirmed | Q44 | 审计、Resolved |
| ADR-019 | 不接 Watcher 自动快照、Git commit hook、定时任务；watcher 只优化性能，不作正确性来源 | Confirmed | Q22 | 触发、架构 |
| ADR-020 | TODO.md 继续是任务事实源；Roadmap 只存人工意图与 `(source_path, task_id)` 映射；不建平行任务系统 | Confirmed | Q25 | 数据权威、Roadmap |
| ADR-021 | 兼容边界：不升 Contract v2、不升 workspace v4、不改 TODO 格式、不改 AI Feed、不重构无关模块 | Confirmed | Q21/Q28 | 迁移、回归 |
| ADR-022 | 容量：Manifest 2,000 文件/64 MiB；单文件读取 2 MiB；Review 1 MiB；Evidence Copy 512 KiB/8 MiB，单次最多 256 文件 | Confirmed（设计基线） | 任务书 §8；D1 | 实现阈值；Phase 1 基准可再校准 |
| ADR-023 | TODO 高版本：v1 审计拒绝（exit 7，不执行）；通用 parser 保持硬失败；完整只读+提示 Deferred 至 todo-spec v2 | Confirmed（v1 范围） | Q38；D2 | parser 行为、审计兼容 |
| ADR-024 | VPC001 保留聚合 ID，新增 optional `sub_rule_id`；不新增顶层 ID；VPC006 仅修文档 | Confirmed | Q34；D3 | 规则粒度、历史复现 |
| ADR-025 | 文档冲突：lint 校验描述、VPC006、`.virgo/snapshots/` 与本地库、全局 ID 唯一性 | Open（需修订文档） | 审计核对 | 文档一致性 |
| ADR-026 | 旧二进制忽略 acceptance 的残余风险：接受；用 `requires.tool` + CI 版本断言 + 文档提示缓解 | Confirmed（风险接受） | Q26/Q38；D4 | 兼容 |
| ADR-027 | Evidence Copy 到期只清正文；保留 hash/摘要/定位；hash 一致可重验；不自动改 Resolved | Confirmed | Q40 | 证据保留 |
| ADR-028 | 敏感文件 deny-list 与内容启发式（见 D5） | Confirmed | Q39/Q40；D5 | 安全策略 |
| ADR-029 | 不引入 `semver` 依赖；使用受限比较器（`>=`/`>`/`=`/`<=`/`<` + 三段数字） | Confirmed | Q38；D6 | 版本比较 |
| ADR-030 | Phase 1 代码实施 | Deferred（未启动，需单独授权） | 任务书 §9；D7 | 阶段门禁 |
| ADR-031 | Finding ID：`f_` + SHA-256(project_key \x1f rule_id \x1f sub_rule_id \x1f subject_kind \x1f subject_id \x1f path_rel \x1f quote_sha256) 前 20 hex；无 salt；引文变化产生新 ID | Confirmed | D8 | Finding 稳定性、Superseded |
| ADR-032 | Phase 1A 核心实现：独立 store、canonical digest、input manifest、LockedRawWriter；不接 CLI/UI | Confirmed（用户授权 1A） | D9 | 后续 1B 前置 |
| ADR-033 | `.virgo/backup/` 加入 `.gitignore`；备份只作本机恢复，不提交 | Confirmed | D10 | 备份策略、仓库卫生 |
| ADR-034 | Phase 1B 核心实现：Snapshot 持久化、固定输入聚合、Type Profile、Evidence Candidate；不跑规则/Finding | Confirmed（用户授权执行） | D11/D12 | 1C 前置 |
| ADR-035 | Phase 1C 核心实现：内置规则集、Ruleset Snapshot、AuditRun、规则状态、Finding/Evidence、0/6/7 与生命周期；不接 CLI/UI | Confirmed（用户授权执行） | D13/D14 | 1D 前置 |
| ADR-036 | 15 个 core 级 e2e 验收测试：真实临时项目、SQLite、Snapshot、Audit、Writer、Model；CLI/UI e2e 待命令存在后再加 | Confirmed（用户授权自验收） | D15 | 验收基线 |
| ADR-037 | Phase 1D 核心实现：Project Model 节点/边、DAG 校验、model 持久化、schema v2；不接 UI/自动目标推断 | Confirmed（用户授权推进） | D16/D17 | 1E 前置 |
| ADR-038 | Phase 1E 核心实现：roadmap.yaml 只读校验、零/多 Workstream、Milestone、模块演进、TODO 映射、proposal 表；不自动写权威文件 | Confirmed（用户授权推进） | D18/D19 | 1F 前置 |
| ADR-039 | Phase 1F 核心实现：确定性 Standards 提案、Review JSON 校验、Review Prompt；不写权威文件、不改 Finding 状态 | Confirmed（用户授权推进） | D20/D21 | 1G 前置 |
| ADR-040 | Phase 1G 共享 AuditContext + CLI audit 命令族；Session Finish 触发 Session Snapshot；history/GC 读模型 | Confirmed（用户授权推进） | D22 | 1G 入口 |
| ADR-041 | Phase 1G Desktop/Serve 接入 + 初版 Intelligence UI；UI 只读展示，不审阅/批准提案 | Confirmed（用户授权推进） | D23 | 1G 交付 |
| ADR-042 | Phase 1G 硬化：Evidence Copy 按 expires_at GC，pinned 不删；`todo audit gc` 同时清理 Snapshot 与 Evidence Copy | Confirmed（用户授权推进） | D24 | 1G 收尾 |
| ADR-043 | Phase 1G UI e2e：mock bridge 提供固定审计/Standards/Roadmap fixtures，Playwright 覆盖历史/详情/Finding/跑审计/只读无写入 | Confirmed（用户授权推进） | D25 | 1G 验收 |

## 2. 被否决方案

| 方案 | 否决理由 |
|---|---|
| 扩展 `.virgo/project.yaml` / Contract v2 | `deny_unknown_fields` 导致旧二进制整份失败；不同入口解析失败表现不一致 |
| 升级 workspace.sqlite v5 | 违反兼容边界；旧二进制拒绝打开；审计数据无需与任务库同库 |
| 立即引入 UUID 项目身份 | 本机无跨机需求；Registry ID + relink 足够；UUID 增加迁移成本 |
| 复用 AI Feed 的 AiState 作为 Finding 状态 | 封闭枚举、语义是投递状态；会混淆历史与用户处理 |
| 单一 Finding 状态把 Suppressed 并入 | 抑制是正交决策，不是生命周期；并入会丢失“已修复/已接受风险”的区别 |
| 仅 `path:line` 证据 | 行号漂移即失效；无法逐字验证；可伪造 |
| 把完整项目源码存入 Snapshot | 体积、隐私、secrets 风险；Snapshot 只存 Manifest 元数据与摘要 |
| 以 watcher 事件作为增量正确性来源 | 当前只吐 `Reload` 布尔、过滤窄、会丢事件；只能作性能优化 |
| 从 Finding 列表自动生成 Roadmap | 违背“模型 ≠ Finding”；缺少目标、决策、依赖与约束 |
| 新建 Agent Runtime 或 MCP | 超出产品边界；复用 CLI 与外部 Agent 协议 |
| 对 AuditRun 也套 50/90 天删除 | 审计历史是证据链，不应被保留策略破坏 |
| 只存规则版本号、不存规则快照 | 无法复现历史结论；规则文件变化后解释不可考 |

## 3. 技术冲突与文档不一致

| 冲突 | 事实 | 处置 |
|---|---|---|
| `todo-spec` 高版本 | `format-spec-v1.md:234` 承诺只读+提示；`parse.rs:57-61` 硬失败 | ADR-023：v1 审计拒绝 exit 7，完整只读 Deferred；不得假装已实现 |
| lint 职责 | `format-spec-v1.md:175` 称校验死链/孤儿；实现只有 duplicate-id / nonstandard-checkbox / invalid-document（`main.rs:2818-2878`） | 修订文档或实现，Phase 0 仅登记 |
| VPC006 | 文档称 VPC001-007；仓库无 VPC006 实现/表项 | ADR-025 |
| `.virgo/snapshots/` | `docs/workspace-project-knowledge-spec.html:222` 规划仓库内快照；决策为本机库 | 以 ADR-002 为准，修订旧文档 |
| 全局任务 ID | `format-spec-v1.md:84` 称全局唯一；`project_root.rs:68` 允许两文件同 ID 两任务 | v1 仅要求 TODO.md + archive 跨文件唯一；全项目唯一另行 |
| VPC003 文档 | `project-contract-spec.md:52-56` 称非 Enforced 为 warning；代码对任务/agent_instructions 为 Error（`contract.rs:464-470`） | 登记；Phase 2 修订 |
| CLI evidence | Desktop/Serve 校验；CLI 不校验（`main.rs:1852-1889`） | Q23 收紧；迁移说明 |

## 4. 理由摘要

- **独立库**：审计历史与任务库生命周期不同；workspace v4 不能承载追加式历史；独立库可整体回滚。
- **证据模型**：只有内容指纹 + 逐字引文 + blob/snapshot 才能抵抗编辑漂移与伪造；行号只是锚点。
- **四态 + Suppressed**：区分“问题消失”“被替代”“人工接受风险”；避免把抑制伪装成修复。
- **增量 + 全量等价**：性能优化不能牺牲正确性；无法确认范围时全量是唯一安全选择。
- **规则快照**：没有规则快照就没有可复现的审计历史；版本号本身不足以复现语义。
- **LockedRawWriter**：现有 `LockedWriter` 只懂 TODO；YAML/权威文件必须有自己的预览、指纹、备份与回滚。
- **Prompt/Review**：保留外部 Agent 的灵活性，但不把验证权交给 Agent；本机引擎掌握最终证据等级。

## 5. 决策记录（Agent 自主决策，供审阅）

记录时间：2026-11-27。决策人：本 Agent（依据用户“自行决策、自行验收、记录每次决策”的授权）。这些决策是设计基线，不构成 Phase 1 代码实施授权。

| ID | 决策 | 依据与证据 | 备选与否决 | 影响 | 验收/置信度 |
|---|---|---|---|---|---|
| D1 | 容量采用 2,000 文件 / 64 MiB / 单文件 2 MiB / Review 1 MiB / Evidence Copy 512 KiB、8 MiB、单次最多 256 文件 | 任务书 §8 默认值；现有 knowledge 上限 2,000/512 KiB（`knowledge.rs:23-24`）；8 MiB/256 ≈ 32 KiB 平均，足以覆盖文本证据且限制库增长 | 不设 256 上限（元数据/小文件过多）；提高到 64 MiB 单次（审计库增长过快） | architecture §9、audit-spec §3.3、evidence-spec §6.2、data-model §6.4、test-plan §7 | 文档容量 grep 一致；Phase 1 基准后校准；置信度中高 |
| D2 | TODO 高版本：v1 审计拒绝并 exit 7、不执行、不写入；通用 parser 保持硬失败（exit 1）；完整“只读+提示”Deferred 至 todo-spec v2 | `parse.rs:57-61` 当前硬失败；`format-spec-v1.md:234` 承诺只读+提示；v2 语法未发布，宽容解析可能静默改变语义 | 立即实现完整只读（无 v2 规范，风险高）；把所有命令改为 exit 7（无关行为变化） | audit 输入、CLI 错误、测试 | todo-spec 2 fixture：审计 7、无写入；置信度高 |
| D3 | VPC001 保留聚合 ID；新增 optional `sub_rule_id`（如 `VPC001.schema`/`VPC001.path`）；不新增顶层 ID；VPC006 仅修文档 | VPC001 聚合 ≥8 语义（`contract.rs:299,315,326-345,439,457`）；新顶层 ID 会破坏既有 exit 6/测试；`sub_rule_id` 提供历史粒度 | 拆成 VPC008+（破坏兼容）；保持无子规则（历史不可复现） | findings schema、contract JSON 可选字段、Ruleset | 契约测试允许缺省字段；置信度高 |
| D4 | 接受旧二进制忽略 acceptance 的残余风险；用 `requires.tool` + CI 版本断言 + 文档/发布说明缓解 | 旧二进制无法被新文件警告；Q26/Q38 已确认该风险 | 要求旧二进制必须失败（无法做到）；运行时标记（同） | 兼容、发布流程 | CI 版本检查示例；置信度高 |
| D5 | 敏感文件 deny-list 采用 D5 清单；`.env.example/.template/.sample` 允许但受内容启发式；命中即不存正文、只存 hash/元数据，证据等级 ≤ Suspected | Q39/Q40；任务书 §4.6 列表；`read_capped`/SKIP_DIRS 原语（`profile.rs:19,81`、`knowledge.rs:27-36`） | 阻断全部 `.env*`（伤 onboarding）；仅按路径不扫内容（任意文件可能含密钥） | evidence-spec §6、安全测试 | 安全 fixture；置信度中高 |
| D6 | 不引入 `semver` 依赖；`requires.tool` 使用受限比较器：`>=`/`>`/`=`/`<=`/`<` + 三段数字；非法表达式报错、规则不执行、exit 7 | 仓库无 semver 依赖；Q38 要求受限明确规则；当前 0.1.0 需避免自拒绝 | 新增 semver（依赖/CI 成本）；字符串比较（`0.10` < `0.9` 错误） | rule-spec §7.1、审计版本检测 | 单元测试版本序；置信度高 |
| D7 | Phase 1 代码不自动启动；先完成 D1–D8 文档同步与 Phase 0 复验，再建议授权 1A | 任务书 §9 要求 Phase 1 单独批准；用户当前要求是决策记录与参考 | 立即开始 1A（越过阶段门禁） | 阶段计划 | 本文件记录；置信度高 |
| D8 | Finding ID 采用 `f_` + SHA-256(project_key \x1f rule_id \x1f sub_rule_id \x1f subject_kind \x1f subject_id \x1f path_rel \x1f quote_sha256) 前 20 hex；空字段用空串；无 salt | 需要稳定、可复现的本地 ID；引文变化是语义变化，产生新 Finding 更诚实；80 bit 足够本地规模 | 随机 UUID（不可复现、难 diff）；仅 rule+subject（同规则多位置冲突）；含 snapshot/行号（重跑即变） | data-model §1/§6.1、test-plan §3.6 | 单元测试稳定性/长度/碰撞样例；置信度中高 |
| D9 | 实施 Phase 1A 核心：`IntelligenceStore`、canonical digest、`capture_manifest`、`LockedRawWriter`；CLI/UI 不接入 | 用户明确“接受 D1–D8，授权 1A 实施”；任务书 1A 范围 | 直接进 1B（越阶段）；接 CLI（越范围） | 新增 `crates/todo-core/src/intelligence/` | `cargo test -p todo-core` 与 clippy 通过；置信度高 |
| D10 | `.virgo/backup/` 加入 `.gitignore`；备份为本地恢复产物，不随仓库提交 | 1A 备份路径为 `.virgo/backup`；避免权威文件历史污染 Git | 提交备份（泄露旧密钥/膨胀）；放系统临时目录（跨会话难找） | `.gitignore`、migration-plan | `git check-ignore`；置信度高 |
| D11 | Type Profile 不做隐式框架推断：无 `acceptance.yaml` → `other` + `derived_from: scan`；有文件但 kind 非法 → 配置错误 | 误分类会让规则误判；Q21 要求显式 acceptance；scan 只能标记候选，不能冒充用户意图 | 按 `package.json`/`Cargo.toml` 猜类型（误报）；无 acceptance 时拒绝审计（过度阻断） | profile.rs、后续 1F | 3 个 profile 单元测试；置信度高 |
| D12 | 1B 证据只产出 `EvidenceCandidate`（引文/行号/文件/ blobs），不写 Finding/Evidence 表；规则 `reads` 聚合待 1C | 1B 无规则引擎与 Finding；提前写证据会伪造生命周期 | 直接建 Finding（越 1C）；只存 quote 不校验（伪证） | evidence.rs、snapshot.rs | 3 个 evidence 测试；置信度高 |
| D13 | 1C 内置 4 条规则（TODO 存在、重复 ID、acceptance profile、Contract 有效）；Ruleset 仅由内置规则解析，Contract/acceptance/frontmatter 优先级、规则覆盖与 completion gate 延后 | 1C 要先把引擎/历史/退出码跑通；完整规则优先级属于 1F/2，贸然合并会造出未经验证的 effective rules | 立即实现完整四层优先级（无 acceptance schema 与 frontmatter resolver）；只做 Finding 不做 Ruleset（历史不可复现） | audit.rs、ruleset | 11 个 audit 测试；置信度中高 |
| D14 | Finding 自动生命周期：规则消失→Superseded；完整重跑且无 Finding→Resolved（absence evidence，level=supported/validation=verified）；规则不完整→Stale；Suppressed 不自动迁移 | 1C 需要可解释状态；absence 证据明确是“完整重跑未发现”而非引文 Verified；Suppressed 正交，自动改状态会破坏人工接受风险 | 把 absence 伪装成 Verified（虚假证据）；不处理旧 Finding（历史永远 Active） | audit.rs、findings/evidence | resolved/stale/superseded/repeat/reactivate 测试；置信度中高 |
| D15 | e2e 以 core 公共 API 为边界，使用真实临时目录 + 真实 SQLite + 真实文件/Snapshot/Audit/Writer/Model；不 mock DB/文件系统；CLI/UI e2e 等命令/路由存在后再补 | 当前没有 `todo audit`/Desktop/Serve 入口，伪造 CLI e2e 会测试不存在的命令；core e2e 已覆盖跨层契约 | 只保留单元测试（漏掉跨层集成）；用 mock DB（无法验收真实事务/FK） | `crates/todo-core/tests/intelligence_e2e.rs` | 15 个 e2e 通过；置信度高 |
| D16 | 1D 新增 `model_nodes`/`model_edges`，库 schema 从 v1 升到 v2（加性迁移）；模型校验 DAG/端点/自环/重复 ID | 1D 需要新表；版本必须升，否则 v1 库静默缺表；加性迁移可保留历史审计表 | 继续复用 v1（缺表/隐式漂移）；破坏性重建（丢历史） | store.rs、model.rs、migration-plan | schema v2 e2e 断言；置信度高 |
| D17 | 模型只存当前图，不存历史版本；Goal/Decision approved 只能来自 user/project_file；derived 只能 proposed/unknown；不做自动目标推断 | 1D 先保证批准意图与 DAG 正确；历史模型版本属于后续演进；自动推断会把代码事实伪装成目标 | 自动从代码/commit 推 approved goal（违背 Q21/模型≠Finding）；引入未定义的 model 历史版本 | model.rs、data-model | 2 个 model 单元 + 1 个 e2e；置信度中高 |
| D18 | 1E 新增 `roadmap_proposals`，库 schema v2 升 v3；proposal 状态 proposed/approved/rejected，approved/rejected 终态；提案不修改 roadmap.yaml | 1E 需要派生提案表；权威文件只能用户/确认写入；终态防止误重开 | 提案直接写 roadmap.yaml（越权）；允许 approved 回到 proposed（审计语义模糊） | roadmap.rs、store.rs | 3 个 roadmap 单元 + 3 个 e2e；置信度高 |
| D20 | 1F Standards 只由显式 Type Profile 确定性生成，输出 AGENTS.md/Skills/验收规则提案；不写文件、不新增 schema | 避免 AI/扫描把建议伪装成已生效规范；写入需 Diff+确认；1F 不引入新持久层 | 自动改 AGENTS.md（越权）；按类型自动装 Skill（供应链风险） | standards.rs | 2 个标准单元 + 1 个 e2e；置信度高 |
| D21 | 1F Review 输入不可信：`deny_unknown_fields`、1 MiB 上限、Finding ID 白名单、引文逐字校验；Review 无 status/level 字段，不写 Finding | 外部 Agent 只能解释/质疑，不能自封 Verified/Resolved；保证证据等级仍由引擎控制 | 允许 Review 写 status（越权）；接受不存在路径/伪造引文（注入） | review.rs | 2 个 e2e；置信度高 |
| D22 | 1G 所有入口共用 AuditContext；`auto` 只刷新索引、永不建 Snapshot；`incremental` 当前按 full-equivalent 执行但保留 scope；Session Finish 写 Session Snapshot，审计失败不回滚会话 | 入口不统一会产生不同 Finding/退出码；增量优化需要基线，先保证正确性；Session 审计是旁路 | 各入口各自建 Snapshot（历史分裂）；Auto 建快照（噪音/失败面）；会话回滚（用户数据丢失） | context.rs、audit.rs、main.rs | 3 个 e2e + 1 CLI；置信度中高 |
| D23 | 1G Desktop/Serve 只读展示历史/规则/Finding/Standards/Roadmap；UI 不提供提案批准或写入；GC 只删未引用旧 Snapshot | 先让证据可见、可追溯；批准/写入必须走确认与 LockedRawWriter，1G 不扩大写面 | UI 直接改 roadmap/AGENTS（越权）；GC 删被引用 Snapshot（审计断链） | desktop/lib.rs、serve.rs、IntelligenceView | 1 CLI + 1 Serve + 23 e2e；置信度中高 |
| D24 | Evidence Copy GC 只删 `expires_at <= now` 且 `pinned=0` 的行；删除写 `retention_log`；Evidence/Finding 保留 | 证据正文是容量风险，审计事实不应消失；pinned 代表用户/审计Run 正在引用 | 删除 pinned/未过期正文（审计断链）；删除 Evidence 行（历史丢失） | history.rs、main.rs | 1 个 e2e；置信度高 |
| D25 | UI e2e 强制 mock bridge（abort health probe），断言历史/详情/Finding/Standards/Roadmap 与“无批准/写入按钮”；不依赖真实项目或用户库 | 视图是只读展示，测试应证明它没有越权入口；真实后端交互由 CLI/Serve/core 测试覆盖 | 只测编译（漏掉 DOM 行为）；用真实用户数据（不可重复/污染） | IntelligenceView.tsx、intelligence.spec.ts | 3 个 Playwright 用例；置信度高 |
| D19 | 1E roadmap.yaml 采用 `schema_version: 1` + `workstreams/milestones/todo_mappings/module_evolution`；`deny_unknown_fields`；done milestone 必须有 evidence_refs；proposal 增加 source_path/task_id 支撑 TODO 映射 | 现有仓库无 roadmap 文件，需要可执行契约；显式拒绝未知字段避免静默漂移；完成必须有可验证证据 | 允许未知字段（拼写错误静默）；done 允许无证据（状态造假） | roadmap.rs、data-model §7.5 | 3 个 e2e；置信度高 |

### D5 具体 deny-list

路径/名称命中（大小写不敏感，项目根相对）：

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
- 通用高熵 token（长度 ≥ 32、字符集混合）仅在文件本身属于配置类时触发，避免误伤

处理：命中路径或内容 → `denied=true`，仅保存 `path_rel`、`size`、`sha256`；不保存正文；证据等级封顶 `Suspected`；不因此让审计 exit 7（除非规则必须读取该文件才能执行，则 `partial` + 7）。

## 6. 待审阅与剩余事项

D1–D8 已接受；D9–D25 为 1A–1G 执行记录：

- D1–D8：容量、TODO 兼容、VPC001、旧二进制风险、敏感文件、semver、Phase 1 门禁、Finding ID。
- D9：Phase 1A 核心实现。
- D10：`.virgo/backup/` 忽略。
- D11：Type Profile 不隐式推断。
- D12：1B 证据只到 candidate。
- D13：1C 内置规则集，完整优先级/completion gate 延后。
- D14：1C 生命周期与 absence evidence。
- D15：e2e 以 core 公共 API 为边界。
- D16：1D schema v2 与 model 表。
- D17：1D 当前模型/批准意图约束。
- D18：1E proposal 表与终态约束。
- D19：1E roadmap.yaml 契约。
- D20：1F Standards 提案。
- D21：1F Review 只读契约。
- D22：1G 共享 AuditContext。
- D23：1G 只读 UI 与 GC。
- D24：Evidence Copy GC。
- D25：UI e2e 只读断言。

剩余事项：

1. ADR-025 文档冲突修订（lint/VPC006/`.virgo/snapshots/`/全局 ID）尚未执行。
2. 备份保留策略（建议 30 次/90 天）尚未实现。
3. 1C 的完整规则优先级、acceptance rules 覆盖、completion gate 未实现。
4. Phase 1H/2 是否授权；仍按子阶段单独批准。
5. 1G 的 `incremental` 尚未利用基线，实际执行 full-equivalent；Auto 只拒绝建快照，未接文件 watcher。
6. 1G UI 只读；Standards/Review 提案批准、Roadmap 写入、模型编辑仍未接。
7. completion gate 未接入 Desktop/Serve 的完成动作。
8. Evidence Copy GC 只按过期/pinned；没有按总容量水位淘汰。
9. UI e2e 只覆盖 mock bridge；未覆盖 Tauri WebView 与真实 Serve 的 Intelligence 路由。

## 7. Phase 0 完成检查

- [x] 8 份文档路径明确、互相引用。
- [x] 产品闭环与“模型 ≠ Finding”写入架构。
- [x] 数据模型覆盖 Graph/Goal/Decision/Module/Dependency/Workstream/Milestone/Task Mapping/Finding/Evidence/Snapshot/AuditRun/Ruleset/Provenance。
- [x] 规则优先级、版本、执行状态、门禁、退出码一致。
- [x] Evidence 五级、指纹、blob、敏感文件、保留/重验一致。
- [x] AuditContext、Input Manifest、触发、增量、错误语义一致。
- [x] 迁移、回滚、禁止事项明确。
- [x] 测试计划覆盖增量等价、退出码、并发、回滚、部分失败。
- [x] 容量已决策（D1）并标 Confirmed；未决项标 Open。
- [x] 未修改代码/配置/数据库/权威文件；未运行构建/测试/二进制；未 commit/push/deploy。

## 7. 最终验收问题

只看这八份文档，开发者能否明确知道：

1. 如何理解项目（Discovery/Model/证据职责）？
2. 如何形成全景图（Graph/DAG/Provenance）？
3. 如何解释项目演进（Snapshot/AuditRun/历史）？
4. 如何规划未来（Roadmap/Workstream/Milestone）？
5. 如何把项目类型规范变成可执行 Agent 规则（Profile/Ruleset/Prompt/Review）？

若答案是否定的，即使 Audit/Evidence/Snapshot 设计完整，Phase 0 仍不合格。
