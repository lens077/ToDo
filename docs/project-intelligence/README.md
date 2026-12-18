# Project Intelligence 文档索引

状态：归档整理（2026-12-18）。**只做了资料收纳，没有执行任何重实施工作。**

八份正式设计文档（`architecture` / `data-model` / `rule-spec` / `evidence-spec` / `audit-spec` / `migration-plan` / `test-plan` / `adr`）是 Phase 0 的交付物，彼此互相引用，术语、状态、退出码、优先级、容量与生命周期保持一致。本目录另外收录三份**历史输入资料**，它们不是设计规范，只用于恢复决策来源：

| 文件 | 性质 | 内容 |
| --- | --- | --- |
| `project-intelligence-v1-final-agent-execution-plan.html` | 历史设计输入（v1 冻结稿） | 产品定位、六段能力闭环、Project Graph/DAG、事实来源、系统分层、数据模型、Phase 0 八份文档要求、Phase 1A–1G 路线 |
| `project-intelligence-v1-v1.1-decision-review.html` | 历史决策审阅稿（v1 → v1.1） | 决策逐项对照、四种结果不要混为一谈、容量与保留建议、仍需拍板事项、阶段授权边界、名词白话解释 |
| `project-intelligence-q21-q30-technical-audit.md` | 历史只读技术核对（Q21–Q30） | 决策与现有代码兼容性矩阵、四个结构性缺口、P0/P1 风险、Q26–Q30 调查与待决策问题 |

重实施任务书在 `tasks/project-intelligence-reimplementation-brief.md`；它要求产出的 `VIRGO-REIMPLEMENTATION-BASELINE.md` 与 `VIRGO-REIMPLEMENTATION-PLAN.md` 尚未创建。

## 来源与去重

本批资料原先放在仓库根目录的 `plan/`（未跟踪），按项目既有布局归档：

| 原路径（已删除） | 现路径 | SHA-256 |
| --- | --- | --- |
| `plan/project-intelligence-v1-v1.1-decision-review.html` | `docs/project-intelligence/project-intelligence-v1-v1.1-decision-review.html` | `c7738b31…` |
| `plan/粘贴的 Markdown (1)(2).md` | `docs/project-intelligence/project-intelligence-q21-q30-technical-audit.md` | `8e0f6c5d…` |
| `plan/Virgo-Project-Intelligence-Agent-Recovery-and-Reimplementation-Brief.md` | `tasks/project-intelligence-reimplementation-brief.md` | `7ba60897…` |
| `plan/index(1).html` | **已丢弃**，与 `virgo-project-contract-spec/index.html` 逐字节相同 | `5236c25a…` |
| `plan/project-intelligence-v1-final-agent-execution-plan.html` | **已丢弃**，与 `docs/project-intelligence/` 下同名文件逐字节相同 | `bbb368ec…` |
| `plan/project-intelligence-v1-v1.1-decision-review(1).html` | **已丢弃**，与上表决策审阅稿逐字节相同 | `c7738b31…` |

Project Contract v1.0 的完整实施规范（Workspace / Project / Source、文档角色映射、项目接管、Skill 与 Agent 指令、Hooks/CI）留在 `virgo-project-contract-spec/`，未复制第二份。

## 已知缺口

- **Q31–Q47 的原始记录不在仓库内**：决策台账大量引用这些编号（ADR-010 ← Q31、ADR-011 ← Q32、ADR-012 ← Q33、ADR-013 ← Q34/Q45、ADR-014 ← Q40、ADR-015 ← Q41、ADR-016 ← Q42、ADR-017 ← Q43、ADR-018 ← Q44，以及 ADR-006 ← Q36、ADR-007 ← Q37、ADR-023 ← Q38、ADR-009 ← Q39、ADR-008 ← Q46/Q47），但仓库只有 Q21–Q30 的核对稿。任务书要求找不到时标 `UNKNOWN`，不得补写成已确认决策。
- **`粘贴的文本 (1)(2).txt` / `粘贴的文本 (1)(3).txt` 未提供**：任务书 §1.B 要求核查它们是否为 Q21–Q30 的重复版或增量版，目前无法判断。
- **状态自相矛盾**：`project-intelligence-adr.md` 的 ADR-030 写「Phase 1 代码实施：Deferred（未启动，需单独授权）」，而同目录 `architecture` / `data-model` / `migration-plan` / `test-plan` 的状态行写「Phase 1A–1G 已实现」；仓库也确实存在 `crates/todo-core/src/intelligence/`、`tests/intelligence_e2e.rs`、`todo audit` 子命令与 `IntelligenceView.tsx`。哪一边是当前事实，需要在重实施 Step 0 用可复核证据判定，本索引不替任何一方下结论。

## 使用约定

- 历史资料是**设计依据**，不是当前代码事实；其中的「建议」「Proposed Default」不自动成为用户批准。
- 修改这八份设计文档前先看 diff，不要覆盖用户工作。
- 归档不改动任何权威文件；`TODO.md` 的重实施条目是 `q21uqf`。
