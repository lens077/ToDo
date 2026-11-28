# Project Intelligence v1 — Rule Specification

- 状态：Phase 1C core 已实现内置 4 规则；完整优先级/completion gate 未实现
- 版本：v1.1-draft
- 关联：[architecture](project-intelligence-architecture.md) · [data-model](project-intelligence-data-model.md) · [evidence-spec](project-intelligence-evidence-spec.md) · [audit-spec](project-intelligence-audit-spec.md) · [adr](project-intelligence-adr.md)
- 决策标记：`Confirmed` / `Proposed Default` / `Open` / `Deferred`

## 1. 范围

本规范定义：

1. `.virgo/acceptance.yaml` 的规则格式与版本策略。
2. 规则的来源层级、优先级与 provenance。
3. Project Type Profile 与项目类型模型。
4. Enforcement 模式、Audit Verdict 与 Completion Gate 的分离。
5. 规则执行状态、版本、变更历史与错误语义。
6. 内置规则（Contract/Docs/Lint/Reconcile/Alignment）的稳定 ID 与兼容边界。

不定义：具体规则的业务判断算法（属于各规则实现）、UI 呈现细节（属于 Desktop 规范）、数据库 DDL（属于 data-model）。

## 2. Acceptance 文件

### 2.1 位置与权威

- 路径：`.virgo/acceptance.yaml`（`Confirmed`，Q21/Q38）。
- 项目级权威；不扩展 `.virgo/project.yaml`，不升 Contract v2。
- 机器环境与个人覆盖保存在本地库或本地配置，不得写入项目文件。

### 2.2 v1 Schema（`Proposed Default`，字段名已定，具体默认值待批准）

```yaml
schema_version: 1

requires:
  tool: ">=0.1.0"        # 受限比较，见 §7

project_type:
  kind: backend           # 封闭枚举
  detail: "golang-microservice"  # 自由文本
  derived_from: user      # user | scan

task_sources:
  - "TODO.md"
  - "TODO.archive.md"

rules:
  - id: "acceptance.test-evidence"
    version: 1
    kind: completion
    severity: error
    enforcement: enforced
    applies_to: [audit, completion]
    reads:
      - "src/**/*.go"
      - "tests/**/*.go"
      - "go.mod"
      - "go.sum"
    excludes:
      - "vendor/**"
    depends_on: []
    scope: file
    git_sensitive: false
    message: "完成任务必须提供通过测试的证据"
```

字段规则：

| 字段 | 必填 | 说明 |
|---|---|---|
| `schema_version` | 是 | acceptance schema 版本；v1 为 1 |
| `requires.tool` | 否 | 受限版本约束；不满足时相关规则不可执行 |
| `project_type.kind` | 否 | 封闭枚举：`web / desktop / backend / library / infra / game / other`（沿用 `PROJECT_TYPES`，`apps/desktop/src/components/ProjectDetailPanel.tsx:30`） |
| `project_type.detail` | 否 | 自由字符串；不得作为身份 |
| `project_type.derived_from` | 否 | `user / scan`；用户设置优先于扫描 |
| `task_sources` | 否 | 默认 `TODO.md` + `TODO.archive.md`；不得把每个 source 当独立项目 |
| `rules[].id` | 是 | 稳定 ID，永不复用 |
| `rules[].version` | 是 | 语义版本；语义变化必须递增 |
| `rules[].kind` | 是 | `structure / docs / git / test / completion / security / custom` |
| `rules[].severity` | 是 | `error / warning / info` |
| `rules[].enforcement` | 否 | `observe / guided / enforced`；缺省继承项目模式 |
| `rules[].applies_to` | 否 | `[audit, completion]`；默认 `[audit]`；只有含 `completion` 才能进入 Completion Gate |
| `rules[].reads` | 条件 | 增量/Input Manifest 的输入声明；缺失则强制全量 |
| `rules[].excludes` | 否 | 覆盖全局排除；不可覆盖敏感文件拒绝策略 |
| `rules[].depends_on` | 否 | 其他 rule_id；必须无环 |
| `rules[].scope` | 否 | `file / repo`；`repo` 强制全量 |
| `rules[].git_sensitive` | 否 | 依赖 Git 历史/HEAD 时置 true |
| `message` | 否 | 人读结论；不得替代证据 |

### 2.3 未知字段与未知规则

- 不使用整份文件的 `deny_unknown_fields`（`Confirmed`，Q26/Q38）。
- 未知顶层/规则字段：`Warning`，保留原始内容；写入时必须保留未知键（`LockedRawWriter` 合并，`Open` 具体实现）。
- 未知 `kind`、未知 `rule_id`（非内置、非 declared）：不得静默视为已执行；规则状态 `errored`，Audit `partial`，exit 7。
- 缺少必填字段：明确报告；相关规则不执行；完成门不得判定通过。

## 3. 规则来源与优先级

### 3.1 层级（`Confirmed`，Q23）

```text
Preset（内置/类型模板） < Contract（.virgo/project.yaml） < acceptance.yaml < TODO.md frontmatter
```

- 逐规则解析：每个 `rule_id` 独立解析来源；**不允许整份配置覆盖**。
- 每条有效规则记录：`rule_id, source_layer, configured_value, effective_value, provenance`。
- 无法安全合并的冲突必须报告（例如同一 rule_id 在 Contract 与 acceptance 中语义不同、参数互斥）。
- TODO frontmatter 的最高优先级仅作用于任务级覆盖（如 `completion-policy`），不得覆盖项目级安全规则。

### 3.2 Preset

- Preset 是随二进制发布的规则模板（按 Project Type Profile 组合），不是项目文件。
- Preset 规则可被 Contract/acceptance/frontmatter 覆盖，但安全规则（敏感文件、VPC001 等）不可被覆盖。
- Preset 的加载与版本跟随 `tool_version` + `manifest_version`（`Open`：preset 是否允许用户本地覆盖，Phase 2 决定）。

### 3.3 Provenance 字段

| 字段 | 说明 |
|---|---|
| `rule_id` | 稳定 ID |
| `source_layer` | `preset / contract / acceptance / frontmatter` |
| `source_path` | 来源文件路径（preset 可为 `builtin:<name>`） |
| `configured_value` | 来源中的原始值 |
| `effective_value` | 合并后的有效值 |
| `rule_version` | 有效语义版本 |
| `overridden_by` | 若被更高层覆盖，记录覆盖者 |

## 4. Project Type Profile

项目类型不是单一 UI 下拉字段（`Confirmed`）。Profile 由主类型 + 技术特征组合：

```text
Profile = kind (closed enum) + detail (free) + detectors[] + checks[] + test_requirements[]
        + build_release_constraints[] + agent_skills_proposals[] + acceptance_rules[]
```

- `kind` 封闭枚举，`detail` 自由；`derived_from` 区分用户设置与扫描建议。
- 扫描只能建议，不能未经用户确认覆盖用户明确设置的类型。
- Profile 声明发现器、架构检查、测试要求、构建/发布约束、Agent Skills 与验收规则。
- Profile 生成的是**提案**：`AGENTS.md`、Skills、验收规则都必须经过 Diff 与用户确认后写入。
- 不可执行的空话（如“保持高质量”）不得作为验收规则。

## 5. Enforcement、Verdict 与 Completion Gate

### 5.1 模式

| 模式 | Audit Verdict | 是否阻断完成 | 说明 |
|---|---|---|---|
| Observe | 仅报告 | 否 | 非 VPC001 的普通 Finding exit 0 |
| Guided | 报告 + 修复建议 | 否 | 审计/检查命令 exit 6；完成变更 exit 0 |
| Enforced | 规则违反 | 是（仅白名单） | 审计/检查 exit 6；命中完成门禁的变更 exit 6 |

### 5.2 VPC001

- 任何模式（含 Observe）都按既有 CLI 契约 `exit 6`（`Confirmed`，Q36）。
- Observe 的 `exit 0` 只适用于非 VPC001 普通 Finding。
- VPC001 不自动推导为任务完成门禁；是否阻断完成由独立 `applies_to: completion` 规则决定。

### 5.3 退出码矩阵（`Confirmed`，Q36）

| 命令类型 | 模式 | 退出码 | 写入 |
|---|---|---|---|
| Audit / Contract Check | Observe | 0（VPC001 例外为 6） | 不适用 |
| Audit / Contract Check | Guided | 6 | 不适用 |
| Audit / Contract Check | Enforced | 6 | 不适用 |
| Audit / Scan | partial / failed | 7 | 不适用 |
| Completion Mutation | Observe | 0 | 允许 |
| Completion Mutation | Guided | 0 | 允许 |
| Completion Mutation | Enforced，未违反门禁 | 0 | 允许 |
| Completion Mutation | Enforced，违反门禁 | 6 | 拒绝 |

优先级（`Confirmed`）：同时存在阻断性 Finding 与未执行规则时，`6` 优先于 `7`；JSON 必须保留 `state=partial` 与 `partial_reasons`，不能用 `6` 丢失不完整信息。

### 5.4 Completion Gate 白名单

只有显式 `applies_to` 含 `completion` 的规则可进入门禁。v1 必须包含：

1. `completion-policy: strict` 的完成说明必填（现有行为在 `crates/todo-cli/src/main.rs:1679-1699`；Desktop 在 `crates/todo-core/src/desktop.rs:398-449`）。
2. 证据必须止于当前 HEAD（现有 Desktop/Serve 行为在 `crates/todo-core/src/desktop.rs:1004-1028`；CLI 需收紧，`Confirmed` Q23）。
3. 测试证据要求（Contract `checks.require_test_evidence` 目前无读取点，需在 acceptance 中显式重建，`Confirmed` 迁移要求）。
4. 任务依赖检查。
5. Acceptance 完成条件（显式声明）。
6. 其他显式 `applies_to: completion` 规则。

默认**不**进入门禁：项目结构检查、文档完整性、文档链接、Git 历史检查、VPC001 自动推导。

统一入口：`completion_gate(...)` 由 todo-core 提供；CLI、Desktop、Serve 不得自行解释规则。拒绝写入必须零任务文件写入、零 History 记录，并返回 rule_id/path/line。

## 6. 规则执行状态

| 状态 | 含义 |
|---|---|
| `executed` | 已执行 |
| `skipped` | 明确跳过（原因必填） |
| `errored` | 执行失败 |
| `partial` | 执行但不完整 |

`complete` 定义（`Confirmed`，Q44）：`executed` + 全部 `reads` 成功读取 + 无截断 + 无依赖 `skipped` + 无输入超限。

- 规则级 `partial` 与 AuditRun 级 `partial` 分开表达。
- 未执行/不完整规则不得视为通过；对应 Finding 不得标 Resolved。
- 每次 AuditRun 为每条规则写 `audit_rule_states`。

## 7. 版本与兼容

### 7.1 Acceptance 版本

| 场景 | 行为 |
|---|---|
| 当前支持版本（1） | 正常解析 |
| 可兼容旧版本 | 兼容解析并提示（v1 不存在旧版本，保留未来路径） |
| 更高 `schema_version` | 只读，不执行规则；Audit `partial`，exit 7 |
| 缺少必填字段 | 明确报告；相关规则不执行 |
| 未知字段 | Warning，保留原文 |
| `requires.tool` 不满足 | 拒绝执行相关规则；exit 7 |
| 未知规则内容 | 不得静默忽略；`errored` + exit 7 |

`requires.tool` 使用受限比较（`>=`、`>`、`=`、`<=`、`<` 与三段数字），不引入 `semver` 依赖（`Confirmed`，D6）。非法表达式明确报错，相关规则不执行，exit 7。

当前工具版本为 `0.1.0`（`crates/todo-cli/Cargo.toml:3`）。项目自身 `.virgo/acceptance.yaml` 不得预设 `>=0.2.0` 导致 Phase 2 自拒绝；建议使用 `>=0.1.0` 或省略 `requires`。

### 7.2 规则版本与变更

- 每条规则有稳定 `rule_id` 与 `version`；语义变化必须递增 `version`，不得改同版本含义。
- 规则删除：旧 Finding 保留，下次完整审计标 `Superseded(rule_removed)`；不自动 Resolved。
- 规则降级（error→warning）：旧 AuditRun 保留原 `severity`；新 run 使用新级别；历史不改写。
- 规则升级/新增：新 run 重新评估；新 Finding 以 `supersedes_id` 关联旧结论（若适用）。
- 参数变化：写入新的 `ruleset_digest`；旧 Finding 标 `Superseded(params_changed)`；受影响规则全量重审。
- 提示词变化（Alignment）：提示词摘要进入 Ruleset Snapshot；不静默沿用旧结论。
- 旧 AuditRun 无 ruleset 记录：标 `legacy`，禁止与新 run 严格 diff。
- 规则快照与 manifest 不匹配：`ruleset_mismatch`，不删除历史 Finding。

### 7.3 VPC001 聚合

- 当前 `VPC001` 聚合多种语义：缺文件、schema、空字段、重复 source、路径安全等（`crates/todo-core/src/contract.rs:299,315,326-345,439,457`）。
- 子条件增删不改变 ID，因此语义变化不可追踪。
- v1 处置（`Confirmed`，D3）：保留 `VPC001` 聚合 ID 以维持 exit 6 与既有契约；为每条 finding 增加 optional `sub_rule_id`（如 `VPC001.schema`、`VPC001.path`、`VPC001.duplicate_source`）；**不新增顶层 ID**。
- Contract Check 的 JSON 可增加 optional `sub_rule_id` 字段（缺省不输出），旧消费者不受影响。
- 文档称 VPC001-007，但仓库无 VPC006 实现/表项；v1 仅修文档，不猜测 VPC006 语义（ADR-025）。

## 8. 内置规则清单

| 规则 ID | 来源 | 稳定性 | 备注 |
|---|---|---|---|
| `VPC001` | Contract（compiled） | 稳定聚合 ID + sub_rule_id | 缺失文件/schema/字段/路径等 |
| `VPC002` | Contract | 稳定 | 缺失文档 |
| `VPC003` | Contract | 稳定 | 角色映射/引用 |
| `VPC007` | Contract | 稳定 | Enforced 下缺失角色 |
| `VDS001`–`VDS004` | Docs validate（compiled） | 稳定，无版本字段 | 会话/文档验证 |
| `duplicate-id` / `nonstandard-checkbox` / `invalid-document` | Lint（compiled） | 稳定，无版本字段 | `crates/todo-cli/src/main.rs:2818-2878` |
| reconcile judgments | Reconcile（compiled） | 字符串，无版本 | confirmed / suspected |
| `todo.alignment.v1` verdict | Prompt（compiled） | 仅提示词版本 | accepted/rejected/missing |

内置规则无独立规则文件；其语义版本随 `tool_version` + `manifest_version`。变更内置规则语义必须同时提升工具版本与 manifest 版本（`Confirmed` 设计约束）。

## 9. 错误语义

| 情况 | Audit 退出码 | 规则状态 | 完成门 |
|---|---|---|---|
| 普通阻断 Finding | 6 | `executed` | 仅白名单规则阻断 |
| VPC001 | 6 | `errored`（配置级） | 不自动阻断 |
| 高 schema / requires 不满足 | 7 | `skipped`/`partial` | 不得判定通过 |
| 未知字段 | 0（Warning） | `executed` | 不受影响 |
| 未知规则 | 7 | `errored` | 不得判定通过 |
| 输入超限/截断 | 7 | `partial` | 不得判定通过 |
| TODO 格式高于支持版本（审计） | 7 | 输入不支持 | 不得判定通过；不写入 |
| 非 Git 项目 | 0/6（内容规则） | `executed` | 可用 SHA-256 证据 |

完整退出码与 CLI/Serve/Desktop 映射见 [audit-spec](project-intelligence-audit-spec.md) §7。

## 10. 代码事实与待核实

已核实：

- `Enforcement` 默认 Guided（`crates/todo-core/src/contract.rs:160-165`）。
- `blocking()` 只看 `Severity::Error`，不看 enforcement（`crates/todo-core/src/contract.rs:263-268`）。
- Contract Finding 只含 rule/severity/message/path（`contract.rs:247-253`）。
- 现有 completion-policy strict 门禁（`crates/todo-cli/src/main.rs:1679-1699`）。
- Desktop evidence 必须止于 HEAD（`crates/todo-core/src/desktop.rs:1004-1028`）；CLI evidence 未校验（`:1852-1889`）。
- 文档级 finding 不应自动成为任务门禁（Q37 决策）。

待核实 / Open：

- Preset 的来源与用户覆盖规则（Phase 2）。
- `sub_rule_id` 的命名表与 VPC001 子条件映射（D3 已定方向，表待实现）。
- VPC006 的真实语义（文档缺失；仅修文档，不猜实现）。
- acceptance 未知键的字节级保留实现（依赖 LockedRawWriter 的 YAML 合并策略）。
