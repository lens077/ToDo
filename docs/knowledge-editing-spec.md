# 知识文档编辑 — 产品需求与实施方案

日期：2026-12-11
状态：M0–M3 与 M4 局部（本地 CLI）已实现（2026-12-11）；HTTP/sync 未开工。实施记录见 §16。
关联：`PRODUCT.md`、`docs/desktop-mvp-spec.md` §1、`crates/todo-core/src/knowledge.rs`、`DECISIONS.md`（本需求需要一条「知识文档可写」的决策）
首个落地场景：`~/.agents/skills` 技能库（磁盘实测 696 个 Markdown、63 个 `SKILL.md`；扫描会跳过隐藏文件与符号链接目录）

## 0. 摘要

让桌面端把**已索引的 Markdown 知识文档原地改写并安全保存**：文件仍是唯一事实源；保存只写用户改过的内容，未改部分逐字节保留；外部修改后保存必定失败而不是覆盖；每次保存留下还原点；保存后标题、哈希、FTS 搜索索引在一次调用内更新。

这是一条**独立产品需求**，不依附于任何外部博客或站点。它的价值是：把「改一段规则 / 改一篇项目文档」从 Finder + 编辑器搬回 Virgo，并复用已有的索引、搜索、分类与写入纪律。

## 1. 定位与边界修订

现状边界（代码注释原文）：

> existing documents are indexed in place — never moved, rewritten, or renamed.
> —— `crates/todo-core/src/knowledge.rs:4-8`

本需求需要把「永不改写」修订为：

> **应用永不隐式改写知识文件。** 只有用户对单个文件发出显式保存时，才写入该文件；写入只替换用户改动的文本，不格式化、不重排、不移动、不重命名；每次写入可回滚。

这条修订必须进入 `DECISIONS.md` 后才开工（见 §14）。除此之外，知识文档的发现、索引、分类、搜索语义不变。

## 2. 现状与证据

| 事实 | 证据 |
| --- | --- |
| 知识文档只读：扫描 / 列表 / 确认类型 / 读取 / 搜索，没有写入端点 | `crates/todo-core/src/knowledge.rs:99/195/211/246/279`；Tauri 命令表 `apps/desktop/src-tauri/src/lib.rs:1204-1208` |
| 阅读视图每次从磁盘重建 HTML，从不落盘 | `knowledge.rs:246-277`；`ProjectDetailPanel.tsx:476` |
| 索引只存元数据 + 内容哈希，不存正文 | `knowledge_documents` 列定义见 `knowledge.rs:131-143` |
| 扫描上限：2000 个文件、单文件 512 KiB，非 UTF-8 直接跳过 | `knowledge.rs:23-24`、`knowledge.rs:367-374` |
| 不跟随符号链接（`ignore` 默认行为），隐藏文件跳过 | `knowledge.rs:334-340` |
| 已有可复用的写入原语：文件锁、乐观校验、原子替换、还原点 | `lock.rs:35-96`、`write.rs:82-135`、`write.rs:137`、`history.rs:52-76` |
| 冲突错误已存在：`ConcurrentModification` | `error.rs:40` |
| 桌面端知识区只有列表 + 读者视图，没有编辑入口 | `ProjectDetailPanel.tsx:449-489` |
| 浏览器 mock 与服务端同契约，E2E 不依赖文件系统 | `apps/desktop/src/lib/knowledge.ts` |
| `todo serve` 没有知识相关路由（写入面为零） | `crates/todo-cli/src/serve.rs:146-178` |

**首个语料的实测形状**（2026-12-11，`~/.agents/skills`）：696 个 `.md`、63 个 `SKILL.md`；有两个符号链接目录——`measure`（坏链，目标不存在）与 `ego-browser -> ~/.local/share/ego/ego-skills`（有效）。扫描不跟随符号链接目录，所以 `ego-browser` 不会被索引；路径与链接防护不是纸面需求。

## 3. 目标与非目标

### 3.1 目标（全部可验收，见 §12）

1. 桌面端打开任一已索引文档，可进入编辑、保存，磁盘内容与编辑器一致。
2. **字节保真**：未编辑的行在保存前后逐字节相同，包含行尾风格与 BOM。
3. **冲突安全**：读取后文件被外部修改，保存返回 `conflict`，磁盘不变。
4. **可回滚**：每次有效保存产生一个还原点，可恢复任意版本，恢复也要通过冲突校验。
5. **索引自洽**：保存后标题、`content_hash`、`modified_at`、FTS 在同一命令内更新；搜索立即命中新文本。
6. **失败可诊断**：超限、非 UTF-8、混合行尾、符号链接逃逸、锁超时各有明确错误与界面文案。
7. **首个场景可用**：在 `~/.agents/skills` 里改一个 `SKILL.md`，完成编辑、保存、还原的端到端闭环。

### 3.2 非目标（本版明确不做）

- 新建、删除、重命名、移动文档（保持索引身份与「不搬迁」边界）。
- 多端同步。`todo-sync` 的事实域是阅读库，知识同步是另一个域，另立需求（ADR-0003 边界不变）。
- WYSIWYG、图片粘贴、附件、表格可视化编辑。
- 序列 / 映射 / 块标量等复杂 frontmatter 结构——M3 只编辑标量键，其余继续用源码编辑。
- HTTP 写入口与多端同步。本地 CLI（`todo knowledge`）已在 M4 局部实现；`todo serve` 继续只读/受控写入，移动端继续走 `--read-only`，同步另立需求。
- 自动保存、自动合并、冲突后的强制覆盖。
- 发布到任何外部站点（博客目录、静态站导出）——本需求只解决「文件可被安全编辑」。

## 4. 用户与场景

**主用户**：与 AI agent 协作的个人开发者，单人使用，本地优先，不登录。

**场景 A（首个）**：技能库维护。`~/.agents/skills/<skill>/SKILL.md` 是 agent 加载的规则文件；改一段触发条件、补一个示例，目前必须切到 Finder 或命令行编辑器。期望：在 Virgo 里按项目打开技能目录，搜索到文档，就地改，保存即生效，改错可回滚。

**场景 B**：项目文档。README、ADR、进度记录、实施方案散落在仓库里；阅读与轻量修订在同一个视图完成，不再为改一行打开 IDE。

**场景 C（后续）**：手机上只读查看（既有 `todo serve --read-only`），编辑仍限定在桌面端。

## 5. 产品模型

| 概念 | 定义 |
| --- | --- |
| 可编辑对象 | `knowledge_documents` 中 `tombstone = 0` 的 Markdown 文件 |
| 文档身份 | `document_id`（由 `project_id + relative_path` 派生），保存前后不变 |
| 编辑单位 | 整份文件文本（源码编辑），不是字段表单 |
| 保存语义 | 单文件、显式、CAS 校验、原子替换、一条还原点 |
| 事实源 | 磁盘文件；SQLite 与 HTML 都是可重建投影 |
| 标题 | 取首个 `# ` 标题；保存后按新内容重算 |
| 类型 | 用户确认过的 `logical_type` 不因保存而改变 |
| 元数据 | 不向 frontmatter 写入 `updated_at` 之类的新字段；时间以文件 mtime 与还原点为准 |

**为什么不复用任务写入**：任务写入是「解析 → 计算字节区间 → 只改识别的行」；知识文档是任意 Markdown，没有可解析的固定结构，正确做法是「整文件 CAS + 原文往返」，两者共享锁/历史/原子写原语，但不共享 `Change` 枚举。

## 6. 交互与信息架构

### 6.1 入口

阅读器头部新增两个操作：**编辑**、**历史**（M2 起）。列表项不加编辑按钮，避免误触。

### 6.2 编辑态

- 读者视图原地切换为编辑器：等宽字体、整宽、最小高度覆盖正文区；上方一行工具条。
- 工具条：`保存`（⌘S / Ctrl+S）、`取消`（Esc）、`预览`（M2）、右侧显示「未保存 / 已保存 / 保存失败」状态。
- 脏状态：`buffer !== original` 时保存可用；无改动时保存为 no-op，不产生还原点。
- 离开保护：切换文档、切换项目、关闭窗口时若有未保存修改，弹出确认（沿用现有对话框样式），默认焦点在「继续编辑」。
- 空内容：允许保存，但保存前二次确认「这会清空该文件的全部内容」。
- 大文件：>512 KiB 的文档不进入索引，因此不可编辑；不做「只读打开」。

### 6.3 冲突态

保存返回 `conflict` 时：

- 顶部出现 `role="alert"` 横幅：「文件已在外部修改，保存被拒绝。」
- 操作：`重新加载`（丢弃本地修改）、`复制我的修改`（把编辑器内容复制到剪贴板）。
- **不提供**「强制覆盖」。理由：覆盖会无提示地抹掉外部编辑（可能来自 agent 或另一台设备），与「对账只报告、不擅自改写」的产品纪律冲突。

### 6.4 历史态（M2）

- 版本列表：时间、操作（`knowledge-edit` / `knowledge-restore`）、字节数。
- 选中版本显示与当前文件的左右 diff（复用 `history::diff_lines`）。
- 恢复：要求当前文件与打开时一致；不一致返回 `conflict`，先重新加载再恢复。

### 6.5 可访问性与视觉

- 键盘可完成编辑、保存、取消、恢复；保存结果通过 `aria-live` 状态区播报。
- 焦点管理：进入编辑聚焦编辑器；保存/取消后焦点回到「编辑」按钮。
- 视觉沿用 `apps/desktop/DESIGN.md`，不新增配色；编辑器正文使用等宽字体，其余沿用现有 token。

## 7. 写入协议（核心）

### 7.1 保存流程

```text
knowledge_save(document_id, base_hash, content):
  1. 查文档行；不存在 → not_found；tombstone → read_only("文件已删除")
  2. 解析项目根，safe_join(root, relative_path)；符号链接逃逸 → read_only("路径越界")
  3. 校验：content 字节数 ≤ 512 KiB（否则 too_large）；必须是合法 UTF-8（否则 invalid_utf8）
  4. LockedWriter(path, 2s).lock()                 # 只约束本应用；外部编辑器不遵守
  5. current = fs::read(path)；hash(current) ≠ base_hash → conflict
  6. normalized = apply_eol_bom(content, doc.line_ending, doc.bom)
  7. normalized == current → 返回 unchanged（不建还原点、不写盘）
  8. history.record(relative_path, current, "knowledge-edit")
  9. OptimisticLock(current).validate()            # 历史 I/O 之后、替换之前再校验一次
 10. atomic_write(path, normalized)                # 临时文件 + rename，同目录
 11. 更新索引：title/content_hash/modified_at/indexed_at + FTS 重建该条
 12. 返回 { document, history_version, indexed }
```

### 7.2 关键规则

- **CAS 令牌**：`base_hash` 是 `knowledge_read` 时对磁盘字节计算的哈希。客户端不生成哈希，只回传；服务端以当前字节重算比较。
- **二次校验**：乐观锁在历史写入之后再验一次，关闭「快照 → 历史 I/O → 写盘」之间的竞争窗口（与任务写入同一模式，`lock.rs:56-60`）。
- **索引失败不回滚文件**：文件是真源。索引更新失败返回 `indexed: false`，界面提示「已保存，索引稍后刷新」，并触发一次项目重扫；下次 `knowledge_scan` 自愈。
- **不跑任务解析器**：保存不调用 `crate::parse`（那是 `todo-spec: 1` 文件专用），只做 UTF-8 / 大小 / 行尾校验。
- **不做格式化**：不 trim、不重排列表、不统一标题层级。

### 7.3 行尾与 BOM

| 情况 | 读取 | 保存 |
| --- | --- | --- |
| 纯 LF | `line_ending = "lf"` | 原样写入 |
| 纯 CRLF | `line_ending = "crlf"` | 把编辑器返回的 LF 还原为 CRLF 后写入 |
| 混合 | `line_ending = "mixed"`，`editable = false` | 拒绝编辑（v1），提示原因 |
| 带 BOM | `bom = true`，编辑器内容去掉 BOM | 写回时重新加 BOM |

理由：HTML `textarea` 的 value 在读写时会把 CRLF 归一成 LF；若不还原，保存会静默重写整个文件的行尾。混合行尾无法在 v1 做到逐字节保真，直接标为不可编辑比「看起来能改、实际全变」诚实。

## 8. 数据与还原点

### 8.1 索引

不新增事实表。保存路径只更新既有列：`title`、`content_hash`、`modified_at`、`indexed_at`，并删除/重建该文档的 `knowledge_fts` 行（`knowledge.rs:155-160` 的同一套 CJK 分词处理）。

注意既有耦合：`knowledge_scan` 对 `classification_source = 'confirmed'` 的文档保留存储的标题（`knowledge.rs:141-143`）。保存路径显式写新标题，已确认类型保持不变；后续扫描会保留这个标题。需要在实现时用一个用例锁住这个行为。

### 8.2 还原点

现有 `History` 不适合直接复用：

- 它把快照放在**任务文件同级**的 `.todo/history/`（`history.rs:52-58`），嵌套知识文档会在每个子目录生成 `.todo`；
- 索引条目只记录文件名，不含相对路径（`history.rs:33-43`），同名文件会串。

因此新增一个**按项目隔离**的历史存储：

```text
~/.todo/workspace/knowledge-history/<project_id>/
  index.jsonl      # {version, at, relative_path, op, bytes, blob}
  v000001.snap
```

- 理由：应用的既有状态（`workspace.sqlite`）就在 `~/.todo/workspace/`（`workspace.rs:5`、`70-71`）；把恢复状态放这里，不向 `~/.agents/skills` 这类共享目录写入 `.todo`。
- 保留：每项目默认 100 个版本，保存后按时间裁剪最旧的；裁剪失败不影响保存结果。
- 恢复：读取快照 → 与当前文件做 CAS → 记录当前状态为 `knowledge-restore` → **按快照原始字节写入**（不做行尾/BOM 转换）→ 更新索引。

（备选：放项目内 `.todo/knowledge/history/`。优点是跟随项目迁移；缺点是污染用户目录，尤其技能库。推荐应用状态目录，列为待拍板项。）

## 9. 接口契约

### 9.1 扩展现有读取

`knowledge_read` 返回值新增字段（旧客户端忽略即可）：

```ts
interface KnowledgeDocumentContent {
  // ...既有字段
  content: string;            // 原文，未做任何格式化
  base_hash: string;          // CAS 令牌
  line_ending: 'lf' | 'crlf' | 'mixed';
  bom: boolean;
  editable: boolean;
  read_only_reason: string | null;
}
```

### 9.2 新增命令

| Tauri 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `knowledge_save` | `documentId, baseHash, content` | `KnowledgeSaveResult` | 唯一写入口 |
| `knowledge_preview` | `content` | `string`（清洗后的 HTML） | 预览，不写盘 |
| `knowledge_history` | `documentId` | `KnowledgeHistoryEntry[]` | 版本列表 |
| `knowledge_restore` | `documentId, version, baseHash` | `KnowledgeSaveResult` | 恢复，同样走 CAS |

```ts
interface KnowledgeSaveResult {
  document: KnowledgeDocument;  // 新标题、新哈希、新 mtime
  history_version: number | null;
  indexed: boolean;             // false 时界面提示重扫
}
```

### 9.3 结构化错误

现有命令把错误压成字符串（`workspace.rs:200-246`），界面只能猜。知识写入改为可序列化错误：

```ts
type KnowledgeWriteError =
  | { kind: 'conflict'; message: string }
  | { kind: 'read_only'; message: string; reason: string }
  | { kind: 'too_large'; message: string; limit: number }
  | { kind: 'invalid_utf8'; message: string }
  | { kind: 'locked'; message: string }
  | { kind: 'not_found'; message: string }
  | { kind: 'io'; message: string };
```

`conflict` / `locked` / `read_only` 是预期分支，界面不弹通用错误；`io` 才按失败处理。

### 9.4 Mock 契约

`apps/desktop/src/lib/knowledge.ts` 的 mock 增加 `save / preview / history / restore`：内存里保存原文与哈希，CAS 失败返回同一份错误结构。浏览器构建与 E2E 因此不需要 Tauri 运行时。

## 10. 安全与可靠性

| 风险 | 处置 |
| --- | --- |
| 路径逃逸 | `safe_join`：canonicalize 根与目标，目标不在根下 → 拒绝 |
| 符号链接 | 写入前 `symlink_metadata` 检查；目标为符号链接一律拒绝（本机 `measure` 为坏链） |
| 超大文件 | 与扫描一致：≤ 512 KiB；超限不可编辑 |
| 非 UTF-8 | 扫描阶段已跳过；保存再做一次校验，双保险 |
| 外部编辑器并发 | 文件锁 + CAS + 历史后二次校验；外部改动一律 `conflict` |
| 崩溃 | 历史后写前崩溃：多一条无害快照；写后索引前崩溃：索引旧，下次扫描自愈 |
| 磁盘写满 | 原子写失败返回 `io`，编辑器保留脏缓冲，不丢用户输入 |
| 隐私 | 内容不出本机；不经过任何网络路径 |

## 11. 里程碑

| 阶段 | 交付 | 估算 |
| --- | --- | --- |
| M0 内核与契约 | `knowledge_read` 扩展、`knowledge_save`、项目级历史存储、结构化错误、Rust 集成测试 | 2–3 天 |
| M1 桌面编辑 | 编辑器 UI、脏状态、离开保护、冲突横幅、mock 与 Playwright | 2–3 天 |
| M2 预览与历史 | `knowledge_preview`、版本列表、diff、恢复 | 1–2 天 |
| M3 结构化 frontmatter | 只识别 `name` / `description` / `tags` 等已知标量键，写回只替换对应区间，其余字节不动 | 2–3 天 |
| M4 其他表面 | 本地 CLI（`todo knowledge`）已落地；`todo serve` 写入口、同步仍另立需求 | CLI 局部完成 |

估算为工程量级，不是承诺；M0 完成前不排 M3/M4。

## 12. 验收标准

| 编号 | 标准 | 验证方式 |
| --- | --- | --- |
| A1 | 打开文档 → 不改 → 保存：不写盘、不产生还原点、mtime 不变 | 集成测试断言 |
| A2 | 改一行 → 保存：磁盘内容 = 编辑器内容；未改行的字节（含 CRLF/BOM）与原文完全一致 | 字节级断言 |
| A3 | 纯 CRLF 文件保存后仍是 CRLF，不出现混合行尾 | fixture 断言 |
| A4 | 混合行尾文件 `editable=false`，界面给出原因 | 集成 + E2E |
| A5 | 读取后外部修改文件 → 保存返回 `conflict`，磁盘不变 | 集成测试 |
| A6 | 保存后 `knowledge_list` 的标题 / 哈希 / mtime 更新；`knowledge_search` 能命中新文本 | 集成测试 |
| A7 | 保存产生 1 个还原点；恢复后文件字节与快照完全一致，并新增 1 个还原点 | 集成测试 |
| A8 | 墓碑文档、越界路径、符号链接、>512 KiB、非 UTF-8 各自返回对应错误 | 集成测试 |
| A9 | 有未保存修改时切换文档/项目/关闭窗口会拦截 | Playwright |
| A10 | 冲突横幅出现时，`重新加载` 丢弃本地修改、`复制我的修改` 可粘贴出完整内容 | Playwright |
| A11 | 编辑器可全键盘操作；保存结果被 `aria-live` 播报 | Playwright + 手工 |
| A12 | `make check-quick` 绿；`cargo test -p todo-core` 含新增用例；桌面 E2E 全绿 | 命令输出 |

性能目标（假设，M0 实测校准）：200 KiB 文档保存往返 p95 < 150 ms（M1 上本机测量）。

## 13. 测试计划

**Rust 集成测试**（建议 `crates/todo-core/tests/knowledge_edit.rs`，沿用 `advisory_lock.rs` 的临时目录模式）：

- fixtures：`lf.md`、`crlf.md`、`mixed.md`、`bom.md`、`nested/dir/doc.md`、`symlink-out.md`、`over-limit.md`、`utf16.md`。
- 用例：A1–A8；另加「标题随 H1 变化」「已确认类型保持不变」「索引更新失败时返回 `indexed:false`」。
- 属性测试：随机挑选一行做替换，断言编辑区间之外的字节完全相同。

**前端**：

- `knowledge.ts` mock 单测：CAS 命中 / 未命中、no-op。
- Playwright：编辑保存、取消、离开保护、冲突横幅、历史恢复（mock 驱动）。

**门禁**：

```bash
make check-quick
cargo test -p todo-core knowledge
pnpm --filter @todo/desktop e2e
```

## 14. 风险与待拍板

1. **边界修订**：`knowledge.rs` 注释是「never rewritten」。本需求要改成「只有显式单文件保存才写」，需在 `DECISIONS.md` 记一条；未拍板前不开工。
2. **历史位置**：应用状态目录（推荐，避免污染 `~/.agents/skills`）vs 项目内 `.todo/`。影响备份与迁移。
3. **哈希稳定性**：索引用 `DefaultHasher`（`knowledge.rs:493-498`），跨 Rust 版本不保证稳定。作为会话内 CAS 令牌够用；跨版本打开的旧编辑器会得到 `conflict`（安全方向）。是否换成稳定哈希（SHA-256）另做评估。
4. **标题与已确认类型耦合**：确认类型会冻结标题；保存要显式更新标题。实现需锁住该行为，避免「改了 H1 列表不变」。
5. **历史磁盘占用**：100 版 × 512 KiB 上限；技能库文档普遍很小，但仍需在 M0 记录实际占用。
6. **技能目录由谁管理**：`~/.agents/skills` 可能被其他工具写入或含符号链接；CAS 能保证不覆盖，但用户需要理解「冲突 = 别处改过」。
7. **是否允许空文件**：当前定为「允许 + 二次确认」；若产品认为风险高，改为禁止。
8. **符号链接目录不索引**：`ignore` 默认不跟随链接，本机 `ego-browser` 这类符号链接技能不会出现在列表里。是否支持、以及支持时如何约束「链接目标必须在允许根内」，需单独拍板；本版按现状记录为限制。

## 15. 参考

| 位置 | 内容 |
| --- | --- |
| `crates/todo-core/src/knowledge.rs:4-8` | 知识「不移动/不改写/不改名」边界 |
| `knowledge.rs:23-24` | 扫描上限 |
| `knowledge.rs:99/195/211/246/279` | 扫描 / 列表 / 确认 / 读取 / 搜索 |
| `knowledge.rs:334-374` | 目录遍历、跳过规则、大小与编码 |
| `knowledge.rs:441-498` | 类型建议、标题提取、内容哈希 |
| `crates/todo-core/src/lock.rs:35-96` | 加锁 → 读 → 校验 → 历史 → 原子写 |
| `crates/todo-core/src/write.rs:82-137` | 乐观锁校验与原子替换 |
| `crates/todo-core/src/history.rs:33-76` | 还原点条目与记录 |
| `crates/todo-core/src/error.rs:40/53` | `ConcurrentModification`、`LockTimeout` |
| `crates/todo-core/src/workspace.rs:5/70-71/222` | 应用状态目录与项目注册 |
| `apps/desktop/src-tauri/src/lib.rs:1204-1208` | 知识命令注册 |
| `apps/desktop/src/lib/knowledge.ts` | 前端契约与 mock |
| `apps/desktop/src/components/ProjectDetailPanel.tsx:449-487` | 知识列表与读者视图 |
| `crates/todo-cli/src/serve.rs:146-178` | 现有 HTTP 路由（无知识端点） |
| `PRODUCT.md`、`docs/desktop-mvp-spec.md` §1 | 产品定位与信息架构 |
## 16. 实施记录（2026-12-11）

### 16.1 已落地（M0–M2）

| 层 | 交付 | 位置 |
| --- | --- | --- |
| 合同 | `knowledge_read` 新增 `content` / `base_hash` / `line_ending` / `bom` / `editable` / `read_only_reason` | `crates/todo-core/src/knowledge.rs` |
| 写入 | `knowledge_save`：锁 → CAS → 历史 → 二次校验 → 原子替换 → 索引/FTS 同步 | `crates/todo-core/src/knowledge_edit.rs` |
| 还原 | 项目级 `knowledge-history/<project_id>/`，100 版保留；`knowledge_restore` 按快照原始字节写回 | `crates/todo-core/src/knowledge_edit.rs` |
| 预览/历史 | `knowledge_preview`、`knowledge_history`、`knowledge_history_diff` | Tauri `workspace.rs` + `lib/knowledge.ts` |
| 桌面 | 编辑器、脏状态、离开保护（文档/项目/窗口）、冲突横幅（重新加载 / 复制我的修改，无强制覆盖）、历史列表与 diff、预览 | `ProjectDetailPanel.tsx`、`style.css` |
| 测试 | A1–A8 + 不变量/属性测试 21 例；Playwright 编辑/冲突/离开保护/历史/预览 7 例 | `crates/todo-core/tests/knowledge_edit.rs`、`apps/desktop/e2e/knowledge-editing.spec.ts` |
| M3 内核 | 行级 frontmatter 扫描器：只识别 `name` / `description` / `tags` 顶层标量，记录值区间；写回只替换该区间 | `crates/todo-core/src/knowledge_frontmatter.rs` |
| M3 桌面 | 元数据表单（标量可编辑、序列/映射/块标量只读并给出原因）、`knowledge_save_frontmatter` 命令、阅读投影隐藏 frontmatter | `ProjectDetailPanel.tsx`、`workspace.rs`、`lib/knowledge.ts` |
| M3 测试 | 区间保真、引号风格、空值+注释、CRLF/BOM、序列只读、CAS、恢复、属性测试 9 + 集成 13 + E2E 3 | `knowledge_frontmatter.rs`、`tests/knowledge_frontmatter.rs`、`knowledge-editing.spec.ts` |

### 16.2 与方案的差异与拍板

- **还原点位置**：选应用状态目录（`~/.todo/workspace/knowledge-history/`），不在 `~/.agents/skills` 生成 `.todo/`。
- **文件锁**：锁文件放在应用状态的 `knowledge-locks/`，不向被编辑的共享目录写 `.SKILL.md.lock` 之类的 sidecar。
- **空文件**：允许保存，界面二次确认。
- **混合行尾**：保持只读，读取时返回原因；不做「看起来能改、实际全变」的兼容。
- **CAS 哈希**：沿用索引的 `DefaultHasher`；跨 Rust 版本的旧编辑器会得到 `conflict`（安全方向），SHA-256 迁移另行评估。
- **新增命令**：`knowledge_history_diff`（§9.2 未列出，M2 的 diff UI 需要；只读，返回既有 `TextDiff`）。
- **属性测试发现并修复的真实缺陷**：无 BOM 文件的第一个字符若是 U+FEFF，旧实现会把它当作 BOM 吞掉。修复后 `TextFormat::apply` 只在文件本身带 BOM 时剥离/补回。
- **M3 只编辑标量**：`tags: [a, b]` 这类序列、映射、块标量在表单里只读并给出原因；把它们格式化成表单值会重写结构，违反「其余字节不动」。
- **M3 写回区间**：值区间从冒号后到行尾（或注释前），引号风格（双引号/单引号/plain）原样保留；新值不安全时自动加双引号。注释、未知键、键顺序、空行、CRLF、BOM 均不动。
- **M3 阅读投影**：frontmatter 不再渲染进正文 HTML，元数据只由表单展示。

### 16.3 未完成

- M4 剩余：`todo serve` HTTP 写入口、多端同步；移动端继续只读。
- 稳定哈希（SHA-256）与索引迁移评估。

### 16.4 遗留风险

- 桌面端 `beforeunload` 在 Tauri webview 中能否拦截窗口关闭需要真机/桌面手测；文档与项目切换已由确定性确认框覆盖（Playwright A9）。
- `~/.agents/skills` 的符号链接目录仍不索引（现状），支持需另立需求。
- M3 的「写回只替换值区间」由 proptest 与集成测试锁住；真实 YAML 别名/锚点（`&a` / `*a`）不在识别范围内，遇到时按普通标量处理，若用户改用表单编辑会得到 plain/引号值——这类文档应继续用源码编辑。

### 16.5 自验证清单（2026-12-11 补强）

除验收标准 A1–A12 外，以下不变量各有确定性测试：

| 不变量 | 测试 |
| --- | --- |
| 并发保存只允许一个赢家，其余返回 `conflict`，磁盘等于赢家内容 | `concurrent_saves_serialize_on_the_document_lock` |
| 索引更新失败时文件仍落盘、还原点存在、返回 `indexed:false`，下次扫描自愈 | `index_failure_writes_the_file_and_reports_unindexed_until_rescan` |
| 每项目保留最近 100 个还原点，历史跨进程重开仍在 | `history_keeps_the_newest_versions_and_survives_reopen` |
| 512 KiB 含边界可编辑，+1 拒绝 | `size_limit_is_inclusive` |
| 读取后文件被删除：保存失败且不复活文件、不产生还原点 | `deleting_the_file_after_read_does_not_resurrect_it` |
| 历史 diff 的 removed/added 方向与行内容 | `history_diff_reports_the_replaced_lines`、`history_diff_reports_the_frontmatter_value_change` |
| 未知还原点版本返回 `KnowledgeHistoryVersionNotFound` | `unknown_history_versions_are_reported_not_guessed` |
| 父目录符号链接逃逸被拒绝，外部文件不变 | `parent_directory_symlink_outside_the_root_is_rejected` |
| 任意文本不 panic，报告区间均为合法 UTF-8 边界；用当前值编辑恒为 no-op | `arbitrary_text_never_panics_and_ranges_are_valid` |
| 元数据脏状态参与离开保护；无 frontmatter 不渲染表单；历史 diff 可点击 | E2E `knowledge-editing.spec.ts` |

### 16.6 M4 局部：本地 CLI（2026-12-11）

| 命令 | 说明 |
| --- | --- |
| `todo knowledge scan --project <id\|path>` | 扫描并刷新该项目索引 |
| `todo knowledge list --project <id\|path>` | 列出文档（含墓碑） |
| `todo knowledge search --project <id\|path> <query>` | FTS 搜索 |
| `todo knowledge read --document <id>` | 输出原文与 `base_hash`（JSON 含 frontmatter） |
| `todo knowledge save --document <id> --base-hash <hash> --content <file\|->` | 整文件保存 |
| `todo knowledge save --document <id> --base-hash <hash> --frontmatter key=value` | 只改 frontmatter 标量值 |
| `todo knowledge history --document <id>` | 还原点列表 |
| `todo knowledge diff --document <id> --version <n>` | 左右 diff |
| `todo knowledge restore --document <id> --version <n> --base-hash <hash> [--yes]` | 恢复；无 `--yes` 只预览 |
| `todo knowledge confirm --document <id> --type <logical-type>` | 确认类型 |

- 与桌面端共享同一 `WorkspaceStore`；项目选择器接受项目 ID 或目录路径，未注册项目直接报错，不在 CLI 隐式注册。
- JSON 信封沿用 `todo` 约定：`{schema, ok, data}`；冲突退出码 5、锁超时 4。
- `todo serve` 的 HTTP 写入口与同步不在本版，继续按 M4「另立需求」处理。
