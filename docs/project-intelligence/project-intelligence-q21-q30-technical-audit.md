## 只读说明

本轮未修改任何文件、未运行构建/测试/二进制。上一轮用 `/tmp` 临时目录做的两次行为验证不在本轮范围。以下「确认」= 代码可复核，「推断」= 由代码推导。

## 一、Q21–Q25 决策 ↔ 现有代码兼容性

### 1.1 结论速览

| 决策                               | 兼容性     | 关键原因                                                       |
| -------------------------------- | ------- | ---------------------------------------------------------- |
| Q21 acceptance.yaml + 类型权威       | **有条件** | 文件本身零破坏；但 Desktop 无写 `.virgo` 的通道，扫描也无法推断类型                |
| Q22 独立 intelligence.sqlite + 三触发 | **有条件** | 独立库可行；但「扫描完整成功」需先事务化，且无稳定项目身份                              |
| Q23 逐规则优先级 + 统一完成门               | **兼容**  | 四类规则今天没有交叉，新增解析器不破坏现有数据                                    |
| Q24 三模式行为差异 + Enforced 阻断完成      | **阻断**  | 今天 Observe ≡ Guided；contract 规则是文档级，无法直接阻断任务完成；退出码 0–7 已占满 |
| Q25 roadmap + archive 增强         | **有条件** | archive 语义可复用；但 roadmap 无任何代码、无 YAML 写入通道，且 ID 唯一性与现有规范冲突  |

### 1.2 逐项矩阵

**Q21 类型与 acceptance.yaml**

| 项                     | 证据                                                                                                                                                                 |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 类型今天只有「列 + UI 下拉」     | profile.rs:25、319-362；ProjectDetailPanel.tsx:28、318-325；workspace.rs:505-515                                                                                       |
| 类型零行为读者               | 全仓无 `match project_type`；扫描只产 runtimes（profile.rs:89-250），不推断类型                                                                                                    |
| Desktop 唯一写入口是 sqlite | tauri workspace.rs:139-149；无写 project.yaml/acceptance.yaml 的命令                                                                                                     |
| acceptance.yaml 零引用   | 旧二进制不报错、不提示、不执行                                                                                                                                                    |
| 复用                    | serde_yaml（Cargo.toml:12/14）、atomic_write（write.rs:137）、fs2 锁（lock.rs:100-130）、adopt 备份/manifest（main.rs:2411-2425、2496-2510）                                      |
| 必须新增                  | acceptance.rs（schema+逐规则解析+provenance）、通用 `LockedRawWriter`（`LockedWriter` 的 update/transform 绑定 TODO 解析：lock.rs:46-66、80-110）、`todo acceptance` 子命令、Desktop 写文件命令 |
| 冲突                    | ① Desktop 下拉仍写 sqlite → 双源漂移；② `derived_from: scan` 无实现（扫描无法映射 7 类）；③ kind 枚举在 TS 硬编码（ProjectDetailPanel.tsx:28），后端无 codegen；④ 旧二进制静默忽略                            |
| 迁移/回滚                 | 现有 sqlite 类型值映射为 kind；未采纳项目需显式生成 acceptance.yaml；回滚删除文件（规则停用）                                                                                                      |

**Q22 Snapshot / Audit Run**

| 项     | 证据                                                                                                                                                                                                                                                                                        |
| ----- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 独立库先例 | reading 用 `~/.todo/reading/reading.sqlite`（reading.rs:351/367）；AI 用 JSON（ai.rs:459）；workspace 用 v4 versioned meta（workspace.rs:22、547-576）                                                                                                                                                |
| 复用    | workspace 的 meta 版本化、SHA-256 canonical JSON（ai.rs:590-635）、`atomic_write`、session finish（session.rs:121-188）                                                                                                                                                                              |
| 必须新增  | intelligence store（5 表）、三态 complete/partial/failed、三触发、dedup_key、retention_log、JSON/MD 导出、session begin 记 HEAD（session.rs:85-118 今天不记）                                                                                                                                                    |
| 冲突    | ① knowledge_scan 无事务（knowledge.rs:99-193），「完整成功」无法判定；② `content_hash` 用 DefaultHasher 落盘（knowledge.rs:493-497），不能当去重键；③ 无稳定项目身份（见 Q28）；④ `Snapshot` 命名已被 4 个内存视图占用（project.rs:82、desktop.rs:35、reading.rs:48、model.rs:53）；⑤ 若把表加进 workspace.sqlite，v4→v5 会让旧二进制拒绝整库（workspace.rs:560-565） |
| 迁移/回滚 | 新库无需迁移，惰性创建；回滚删除目录；`~/.todo` 全局态不进 Git                                                                                                                                                                                                                                                    |

**Q23 验收优先级与统一完成门**

| 项     | 证据                                                                                                                         |
| ----- | -------------------------------------------------------------------------------------------------------------------------- |
| 现有规则源 | Contract checks 只做角色存在性（contract.rs:472-481）；completion-policy 只在完成门（model.rs:87-107）                                      |
| 重复判定  | 说明必填 6 处（main.rs:1684、desktop.rs:406/456/501/528/544）；无统一纯函数                                                               |
| 入口分歧  | CLI `evidence` 只解析 commit（main.rs:1852-1889、1891-1905）；Desktop/Serve 额外要求非空且止于 HEAD（desktop.rs:1004-1028；serve.rs:249-256） |
| 死字段   | `require_test_evidence` 零读者（contract.rs:231）                                                                               |
| 必须新增  | acceptance.rs 的 resolve_rules/completion_gate/validate_evidence + provenance；CLI evidence 收紧                               |
| 冲突    | CLI 行为变更（`H..H`、`HEAD~1` 将开始失败）；`acceptance:` frontmatter opt-in 与 acceptance.yaml 的 enforcement 优先级需明确                    |
| 兼容    | 不改任何数据；现有规则互不交叉，逐规则解析属净新增                                                                                                  |

**Q24 三模式 / Enforcement**

| 项                        | 证据                                                                                                                                          |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------- |
| 当前只有 Enforced 改 severity | contract.rs:419（VPC007）、464-469（缺失角色升降级）                                                                                                    |
| Observe ≡ Guided         | `blocking()` 不看 enforcement（contract.rs:263-268），两者都 exit 6（main.rs:2729-2730）                                                              |
| 文档漂移                     | docs/project-contract-spec.md:52-56 称 VPC003 非 enforced 为 warning，代码对 tasks 恒 Error（contract.rs:464-467）                                    |
| 完成门不读 contract           | CLI main.rs:650-652；Desktop desktop.rs:398-430                                                                                              |
| hooks 缺口                 | 从不跑 contract check（hooks.rs:392-420），只收退出码 0/6，7 被整段丢弃（hooks.rs:442）                                                                        |
| 必须新增                     | EnforcementVerdict、task 级可阻断规则（来自 acceptance.yaml，不是 Contract）、完成门插入点、hooks 注入、测试                                                           |
| 冲突                       | ① 0–7 退出码已占满（main.rs:37）；② VPC001 永不降级 vs Observe exit 0（唯一合理解读：VPC001 始终阻断，Observe 的 0 只适用于非 VPC001）；③ Guided「写成功但 exit 6」会让 `set -e` 脚本误判 |

**Q25 Roadmap / Archive**

| 项               | 证据                                                                                                                                                                                              |
| --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| roadmap 零代码     | 全仓仅决策记录提及；`ROADMAP.md` 只是 plan 文档候选（adoption.rs:47-72、contract.rs:145-146）                                                                                                                      |
| `.virgo` 三重不可见  | 知识索引 SKIP_DIRS 含 `.virgo`（knowledge.rs:27-36、337）；项目 discover `hidden(true)`（project.rs:458）；两者都不看 `.virgo`                                                                                     |
| YAML 写入不可复用     | `Change` 全为任务级（write.rs:15-65）；`LockedWriter` 强制 parse TODO（lock.rs:46-66）；`todo restore` 对 YAML 会被 parse 拒绝（lock.rs:80-91、main.rs:1065-1107）                                                   |
| archived_at 无来源 | 全仓无该字段；History `at`（history.rs:32-44）是一次 archive 操作共享时刻，不能回填到每个任务                                                                                                                               |
| 归档现状            | 仅搬「顶层+整子树已完成」（main.rs:2065-2080）；ID 原样保留；无 unarchive                                                                                                                                            |
| 必须新增            | roadmap schema + YamlLockedWriter、映射表、`--dry-run`、unarchive、归档前依赖检查、跨文件 ID 检查、archived_at                                                                                                       |
| 冲突              | ① Q25 与「不自动修改权威文件」：archive 内自动写 roadmap 是否属于「自动」，需明确；② format-spec:84 要求 ID 全局唯一，project-root-spec.md:17 与 project_root.rs:68 断言跨源同 ID = 两个任务（见 Q30）；③ `.virgo` 未 gitignore，备份/session 会被提交（P2） |

### 1.3 四个结构性缺口

1. **通用权威文件写入器缺失**。`LockedWriter`/`History` 绑定 TODO 解析；adopt 的 `ensure_unmodified` 传入「刚读到的同一份内容」，调用恒真（main.rs:2438-2440；adoption.rs:191-198），contract install 无指纹无备份（main.rs:2255-2330）。Q21/Q23/Q25 要求的 `Preview Diff → Fingerprint → Lock → Backup → Write → Verify` 目前无实现，必须新建 `LockedRawWriter`（复用 lock.rs:100-130 + write.rs:137，SHA-256 指纹）。
2. **稳定项目身份缺失**。registry id 是 12 位本地 base36（workspace.rs:453-469）；project.yaml id 是 slug+6 位且无读者（adoption.rs:158-183）；无 UUID、无 `git_remote` 列。Q22 的「Snapshot 关联稳定身份」无现成键。
3. **最低版本检测缺失**。只有 `todo-spec: 1`（parse.rs:57，硬错）、contract `schema_version`（contract.rs:315）、DB meta；旧二进制对 acceptance.yaml 完全无感。真正能阻断旧二进制的只有升 `todo-spec`（破坏性）。
4. **任务级规则缺失**。Contract 的五类 finding 都是文档/结构级；Q24 的 Enforced「阻止任务完成」目前没有任何可执行规则，必须由 Q23 的 acceptance 规则提供。

### 1.4 P0 / P1

- **P0** 任何 `project.yaml` 新键 → 旧二进制整体拒绝（contract.rs:168/181/196/205/213/226；main.rs:2703-2721）。
- **P0** snapshot/audit 表进 workspace.sqlite → v5 → 旧二进制拒绝整库（workspace.rs:560-565）。独立库规避。
- **P1** knowledge_scan 非事务 + DefaultHasher 落盘（knowledge.rs:99-193、493-497）→ 快照基础不可信。
- **P1** Desktop 无 `.virgo` 写通道 → 类型权威双源。
- **P1** 归档造成依赖死锁（main.rs:1912-1923），且无跨文件 ID 检查。
- **P1** hooks 丢弃 exit 7（hooks.rs:442），审计未完成会被读成干净。
- **P1** 规范自相矛盾：format-spec:84（全局唯一）vs project-root-spec.md:17（跨源本地身份）。

## 二、下一批调查 Q26–Q30

### Q26 acceptance.yaml schema 与最低版本检测

**事实（确认）**：版本面只有 clap `--version`（Cargo 0.1.0，main.rs:33-36）、`todo-spec: 1`（parse.rs:57）、contract `schema_version: 1`（contract.rs:315）、emit schema 名（`todo.contract.v1` 等，main.rs:2709/2733/2945）、workspace meta（workspace.rs:547-570）。session frontmatter 无版本键（session.rs:335-345）；AGENTS managed block 是常量、无版本（contract.rs:28-46）。

TODO.md frontmatter 未知键被原样保留（parse.rs:13-20 无 `deny_unknown_fields`；format-spec-v1.md:49 强制保留），所以 `requires:` / `acceptance:` 标记可被旧二进制保留但不读——**只能提示，不能阻断**。

写入通道现状：adopt 写 project.yaml 用 `atomic_write`，无锁/无指纹/无备份（main.rs:2427-2433）；AGENTS.md 的「并发校验」恒真（main.rs:2438-2440）；contract install 无备份（main.rs:2255-2330）；`LockedWriter` 不能写 YAML；`todo restore` 对 YAML 必失败（lock.rs:80-91）。

**标记**：EXISTING（serde_yaml、atomic_write、fs2 锁、adopt backup/manifest）；EXTEND（contract install 补指纹+备份、restore-last 支持前缀）；NEW（acceptance.rs、LockedRawWriter、`todo acceptance check/init/restore`）；CONFLICT（README.md:387 宣称的「预览锁定指纹」在 adopt/install 未落实；format-spec-v1.md:234 承诺高版本只读+提示，parse.rs:57 实为硬错）。

**推荐**：acceptance.yaml 顶层 `schema_version: 1` + `requires: {virgo: ">=x", toolchain: {...}}` + `policy` + `rules[]`（`id` 稳定、`kind` 封闭、`severity`、`derived_from`）；**不设** `deny_unknown_fields`，未知键 warning；provenance 由 loader 内存计算（`BTreeMap<RuleId, {layer,path,line}>`），与文件里的 `derived_from` 分离。版本检测采用 A+C+B：A 新二进制读 `requires` 并拒绝自身过低；C TODO.md frontmatter 标记供 agent/新工具提示；B CI 增加 `todo --version` 断言（rust-check.yml、verify-quick.sh）；**D（升 todo-spec: 2）不用**。

**替代**：仅 A（旧二进制风险留给 CI）；仅 B（只在流水线拦）；D（唯一真阻断，但破坏面最大）。

**决策点**：`requires` 违例是硬失败（exit 6）还是 warning？`schema_version > 1` 时新二进制的降级语义（忽略/只读/硬错）？

### Q27 roadmap.yaml schema 与写入权威

**事实（确认）**：`.virgo/roadmap.yaml` 无任何代码；`ROADMAP.md` 是 plan 角色候选（adoption.rs:49、contract.rs:145-146），与 roadmap.yaml 同词不同层，若把 plan 指向 YAML 只会得到「存在即通过」的假关联（contract.rs:351-365）。`.virgo` 不进知识索引（knowledge.rs:27-36）也不进项目发现（project.rs:458），YAML 本身也不在 walk_markdown 范围。`Change` 无 YAML 能力；`LockedWriter` 对 YAML 直接报错（NotTaskFile/InvalidFrontmatter），因此也不能借 History 做备份/恢复。`archived_at` 全仓不存在；history 的 `at` 是一次操作时间，无法拆到每个任务（history.rs:32-44；测试 cli.rs:276-279）。`unarchive` 不存在（Command 枚举 main.rs:94-275）。生命周期可从 TODO.md/archive 存在性派生；完成只能来自 checkbox，证据只有 reconcile 的 suspected/confirmed 报告级，无 verified 态（reconcile.rs:11-13、312-326）。

**标记**：EXISTING（serde_yaml、fs2、atomic_write、manifest 模式、单文件父子/依赖解析）；EXTEND（restore-last 前缀过滤、plan 角色文档化）；NEW（RoadmapSchema、YamlWriter、roadmap 命令、映射表、dry-run、unarchive、archived_at）；CONFLICT（contract `deny_unknown_fields` 不能挂 roadmap 指针；`.virgo` 索引盲区；history 落点污染 `.virgo`；跨文件 ID）。

**推荐**：roadmap.yaml 只落「人工意图」——`goals/tracks/milestones` + `tasks: [{task_id, source, track, milestone, archived_at}]`；`lifecycle/completion/evidence` 一律派生（不落盘，避免第二事实源）；映射键用 `(source_path, task_id)`；`archive` 在显式命令内、且 roadmap.yaml **已存在**时写映射（否则 warning，不隐式创建）；新增 `todo roadmap init/import/link` 与 `--dry-run`；`.virgo` 的 SKIP_DIRS 不改，roadmap 走独立 UI 视图，不进 FTS。

**替代**：把 lifecycle/completion/evidence 也落盘（简单，但双写漂移）；沿用 TODO.md frontmatter 映射（需 YAML 子树编辑器，风险最高）。

**决策点**：archive 是否允许自动写 roadmap 映射（还是必须 `todo roadmap link`）？状态派生 vs 落盘？

### Q28 intelligence.sqlite 的身份键与审计协议

**事实（确认）**：`projects.id` 是 12 位 base36（约 60 bit，workspace.rs:453-469），不是 UUID（workspace.rs:3-5 的注释与实现不符）；`project.yaml` 的 id 是 slug+6 位、无读者（adoption.rs:158-183）。`canonical_path UNIQUE`（workspace.rs:487-495）；无 `git_remote`。独立库有两种模式：reading 用 `ensure_columns` 无版本 meta（reading.rs:1847-1862），workspace 用 versioned meta + 未来版本拒绝（workspace.rs:22、547-576）。审计代码为零；五种报告全部只到 stdout（contract/docs/lint/reconcile/alignment）；AI Feed 限 4000 字节（ai.rs:33），装不下报告。证据校验只有 HEAD/commit 解析（desktop.rs:1004-1028；main.rs:1852-1889），**无 blob 正文读取**（`git show`/`cat-file -p` 零命中）→ 逐字引文比对为 NEW。knowledge 落盘的 `content_hash` 是 DefaultHasher（knowledge.rs:493-497），不可作跨版本去重键。

**标记**：EXISTING（workspace 版本化模式、canonical SHA-256、emit 信封、6/7、路径安全、HEAD、knowledge 表）；EXTEND（validate_evidence 统一、hooks 接受 7）；NEW（intelligence 库 5 表、三态三触发、dedup_key、retention_log、audit 四命令、证据分级、blob 比对、JSON/MD 导出）；CONFLICT（无 UUID；`ProjectSnapshot` 命名；DefaultHasher；跨库 FK 不可行）。

**推荐**：复制 workspace 的 versioned-meta 模式（不复制 reading 的 ensure_columns）；表：`snapshots(id, project_key, registry_project_id, contract_project_id, canonical_path, git_remote, head, status_json, state, trigger, spec, payload_json, dedup_key UNIQUE, captured_at, bytes)`、`audit_runs(snapshot_id REFERENCES snapshots ON DELETE RESTRICT, ...)`、`findings`、`evidence`、`retention_log`。v1 身份 `project_key = registry project_id`，冗余 `canonical_path` + `contract_project_id`；CLI/未注册目录回退 `path:<sha256 前 16>`；UUID 延后。审计命令 `todo audit check|prompt|review|report`，schema 独立 `todo.audit.*`，退出码 0/6/7，复用 emit 与错误信封。证据等级 Verified/Supported/Suspected/Inference/Rejected；逐字比对需新增 blob 读取或审计期内容捕获（推荐：AuditRun 仅捕获被引用文件的原文，Snapshot 不存全文）。

**决策点**：v1 身份键选 registry id + 路径 + contract id，还是现在引入 UUID（需 workspace v5 兼容方案）？审计证据是否允许 AuditRun 单独捕获被引用文件原文（否则 Q15 的逐字校验无法实现）？

### Q29 完成门错误契约

**事实（确认）**：退出码 0–7 已占满（main.rs:37；`error_code` main.rs:3135-3144）；无 enforcement 错误变体（error.rs:3-105）。三入口完成路径都收口到 `LockedWriter::update_labeled`（lock.rs:46-66），门必须在闭包内、parse 之后、apply_changes 之前；失败零写盘、零 history（history 在 lock.rs:61 才记录）。`InvalidTaskLine` → exit 1、Serve 400（serve.rs:81）；409 → 前端 `DesktopBridgeError.kind='conflict'` 并自动刷新（desktop.ts:613、useDesktop.ts:332），不可用于策略拒绝。Desktop 只有一条文本错误通道（desktop.ts:251-258、StatusBanner.tsx:12-19）。`ContractFinding` 只有 rule/severity/message/path，无 line/origin（contract.rs:246-253）。hooks 收 0/6，丢 7（hooks.rs:442）。

**推荐**：新增 `Error::EnforcementBlocked{rule, origin, path, line, message}` → CLI exit 6（`todo.error.v1` 内加 `kind:"enforcement"`、`verdict`）；Serve 422（加法加 `code`/`verdict`）；Desktop 保持 `Err(String)`，message 前置 `[enforced] rule path:line`；Guided 写成功并返回 `Ok(6)`；门放 `update_labeled` 闭包；hooks 补 `Some(0|6|7)` 并注入 contract check；`ContractFinding` 加 `line`/`origin`（v1 加法，不改 schema 名）。VPC001 始终 exit 6，不受 Observe 降级。

**冲突**：Guided「写成功+6」与 `set -e` 脚本；VPC001 与 Observe=0 的字面冲突；Serve 信封无 code；`rule: &'static str` 无法承载动态规则 ID。

**决策点**：批准上述错误契约（6/422/文本前缀），还是复用 `InvalidTaskLine`（1/400、零前端改动）？Guided 的「写成功+6」是否接受？

### Q30 跨文件任务 ID 唯一性

**事实（确认）**：所有 `generate_task_id` 调用只喂单文档集合（main.rs:1476-1480、1965-1975、scan.rs:416-432、reconcile.rs:251、desktop.rs:1196）；`init --adopt` 的 `existing` 从空开始且不收录正文既有 ID（main.rs:3190、3216-3242）→ 可撞号。项目发现只对每个 source 单独查重（project.rs:536-538），跨 source 不查；archive 与 TODO.md 从不互查（main.rs:1996-2011、2109-2134）。`format-spec-v1.md:84` 要求 ID 全局唯一；`project-root-spec.md:17` 与 `project_root.rs:68` 明确断言跨源同 ID 是两个任务——**规范直接冲突**。修复风险：`Change::SetMetadata` 改 ID 不跟随 `<!--n:ID-->` 说明锚点（write.rs:27-31、300-310），跨文件 ⛔/→ 引用会断，无安全自动改号路径。

**推荐**：v1 只取 B 范围（TODO.md + TODO.archive.md）——lint/reconcile 出 report-only 跨文 finding；archive 前置依赖检查（阻断，沿用 main.rs:2158 先例）；`todo id audit --dry-run/--fix` 只改本文件且无引用者，并输出清单；unarchive 反向搬回前查 TODO.md；roadmap 映射用 `(source_path, task_id)` 复合键。范围 A（全项目）需先改 format-spec:84、project-root-spec.md:17 与 project_root.rs:68，迁移面过大。

**替代**：A 全源唯一（与现有规范/测试冲突）；只在 lint 报告不阻断（无法防止新撞号）。

**决策点**：唯一性范围取 B（TODO.md+archive）还是 A（全项目源）？`init --adopt` 的既有 ID 撞号是否按缺陷修复？

## 三、待决策问题（Q26–Q30，各一个）

**Q26（acceptance 版本策略）**：推荐 acceptance.yaml 顶层 `schema_version: 1` + `requires.tool`，不启用 `deny_unknown_fields`；新二进制对 `requires` 违例硬失败，旧二进制由 CI 的 `todo --version` 断言 + AGENTS.md/README 提示兜底，不使用 `todo-spec: 2` 硬破坏。请确认：`requires` 违例按 exit 6 硬失败还是 warning？`schema_version > 1` 时新二进制是忽略、只读还是硬错？

**Q27（roadmap 写入权威）**：推荐 roadmap.yaml 只存 goals/tracks/milestones 与 `(source_path, task_id)` 映射，lifecycle/completion/evidence 全部派生；`archive` 仅在 roadmap.yaml 已存在时写映射并支持 `--dry-run`，不隐式创建文件。请确认：archive 是否允许在显式命令内自动写映射？状态派生是否接受（代价是每次读取重算）？

**Q28（项目身份键）**：推荐 v1 用 registry id 作本地主键，冗余 canonical_path 与 contract id，UUID 延后；证据逐字校验由 AuditRun 单独捕获被引用文件原文，Snapshot 不存全文。请确认：接受「本地 registry id 主键 + 无 UUID」，还是现在引入 UUID（需 workspace v5 兼容方案与升级窗口）？

**Q29（错误契约）**：推荐新增 `EnforcementBlocked` → CLI exit 6、Serve 422、Desktop 文本前缀 `[enforced] rule path:line`；Guided 写成功但返回 6；gate 放在 `update_labeled` 闭包内；`ContractFinding` 加法加 `line`/`origin`。请确认该契约，特别是 Guided「写成功 + exit 6」是否可接受。

**Q30（ID 唯一性范围）**：推荐先取 TODO.md + TODO.archive.md，lint/reconcile report-only、archive 阻断、`todo id audit --fix` 只改无引用者；roadmap 用 `(source_path, task_id)` 键。请确认范围 B，还是要求全项目源唯一（若选后者，需同步修订 format-spec、project-root-spec 与 project_root.rs:68 的既有断言）。

调查到此为止，未开始实施；等待你对 Q26–Q30 的确认。