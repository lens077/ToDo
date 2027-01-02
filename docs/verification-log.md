# 验证日志(captain 独立验证记录)

> 分工:codex-engineer(openai/gpt-5.6-sol)实现,captain(claude-opus-5)独立验证。
> 原则:**不采信实现方的自测结果** —— 每项都用实现方未见过的样本/场景复验;验证方自身的错误也如实记录。

## T1 — 解析 + 保真回写(通过)

| 验证项 | 方法 | 结果 |
|---|---|---|
| 测试复现 | 独立 `cargo test` | 8 passed |
| 无 AST 重序列化 | 逐行审 `write.rs` | ✅ 确认是字节区间 `replace_range`,无序列化路径 |
| 保真性 | **captain 自造恶意样本**(BOM+CRLF / LF,含代码围栏假任务、行内代码假任务、表格、图片、mermaid、制表符缩进、变体选择符、未知 frontmatter 键) | ✅ 空变更逐字节相同;切换状态只改 1 行且总字节不变;6 个真任务全识别、假任务零混入 |
| 属性测试是否摆设 | 读测试源码 | ✅ 多重集不变式断言属实,覆盖 CRLF/LF 与脏内容;toggle 对合断言逐字节还原 |

**超出要求的设计**:`validate_changed_lines` 逐段比对 edit 之间的保留区必须逐字节相同,能在写盘前抓住「区间被撑大」;写盘前重新 parse 输出,避免写出自己都解析不了的文件。

**因本轮暴露而修订的 spec**(根因在 spec,非实现):
1. §1.3 非标准 checkbox:pulldown 不把 `[-]`/`[/]` 当 task item,实测 5 任务文件只解析出 3 个,**两行完全不可见**。改为:必须记录进 `unrecognized_task_like_lines` 并由 lint 警告。理由:**静默不可见比不支持更危险**。
2. §1.2 列归属:原写「非列标题下的任务归属最近上游列」,实测导致用户章节若位于「已完成」列之后,其下未完成任务被判为 `done` 列 —— **列归属与 checkbox 自相矛盾**。改为:一律 `column: null`。

## T2 — SQLite 投影(通过)

首次尝试因 4 个 rusqlite 生命周期错误(E0700 + E0597×3)编译失败中断;captain 提供精确诊断与修法后恢复,未推倒重来。

| 验证项 | 方法 | 结果 |
|---|---|---|
| 测试复现 | `cargo test` + `clippy -D warnings` | 13 passed / 干净 |
| **不成为第二事实源** | 审查全部 pub API | ✅ 所有函数要么吃 `&Document`、要么往外读;**无任何反向写文件路径** |
| 增量 == 全量 | **captain 自造场景**:跨两文件的改名+完成翻转+新增+删除 | ✅ 两条路径快照完全相同 |
| 增量是真增量 | 检查未受影响文件的行 | ✅ 更新 a.md 时 b.md 行未被动 |
| 幂等性 | 重复全量重建 | ✅ 快照一致 |
| 性能 | captain 独立复现 benchmark | ✅ median **8.99ms** / p95 9.54ms(预算 100ms,~11 倍余量) |
| spec 修订是否真修 | 读 `parser_revisions.rs` 断言 | ✅ 两项均真实断言,且正确区分「真非标准 checkbox」与「代码块内的假货」 |

## T4 — 子树移动 + advisory lock(通过)

| 验证项 | 方法 | 结果 |
|---|---|---|
| 测试复现 | `cargo test` | 17 passed |
| **真·多进程并发** | captain 编译独立二进制,**16 个进程同时写同一文件**(实现方只测了 12 线程,语义不等价) | ✅ 16 进程全成功;文件恰好 17 任务(1 seed+16);**零丢失更新**;无重复/损坏 ID;写后仍可解析 |
| 锁超时 | 真进程持锁下写入 | ✅ 2.005s 后返回明确错误(点名锁路径与超时值),**未永久挂死** |
| 崩溃恢复 | `kill -9` 持锁进程 | ✅ 下一个写入者 **12ms** 获锁(OS 自动释放 flock);残留 0 字节锁文件无害 |

**关键设计**:`update()` 把 read 放在锁内,使排队写入者不会基于陈旧快照操作 —— advisory lock(防并发踩踏)与乐观锁(防陈旧快照)**正确组合而非冗余**。

## T3 — CLI 骨架(通过,带 3 项已知缺口)

| 验证项 | 方法 | 结果 |
|---|---|---|
| 测试复现 | `cargo test` | 21 passed |
| 基本流程 | 实跑 init/add/list/done/lint | ✅ 正常 |
| JSON envelope | 消费 `--json` 输出 | ✅ `schema`/`ok`/`data` 三段式,schema 串带版本(如 `todo.list.v1`) |
| **exit code 守约** | 逐个制造对应错误 | ✅ 0 成功 / 1 一般错误 / 2 用法 / 3 未初始化 / 4 锁超时(真进程持锁下测)/ 6 lint 发现问题 —— **全部正确** |
| lint 有效性 | 注入重复 ID | ✅ 正确检出 |
| init 数据安全 | 重复 init、16 并发 init、init+add 混合并发 | ✅ 重复 init 拒绝且不覆盖(重要任务存活);16 并发产出唯一合法文件;混合并发文件合法且 lint 通过 |
| 性能 | 1000 任务实测 | `list` ~31ms、`add` ~38ms(**含进程启动开销**) |

### 已知缺口(裁决:v1 接受,记录待办)

1. **`list` 未走 SQLite 投影**(实现方主动申报)。裁决:**v1 接受**。依据:实测 1000 任务 `list` 约 31ms,而 T2 全量投影重建仅 9ms —— 说明**解析不是瓶颈,进程启动才是**,接 SQLite 不会显著改善单次 CLI 调用。**触发条件**:当任务量达到 ~10000,或出现常驻进程(GUI / `todo serve`)时必须接入,那时投影的价值才真正兑现。
2. **`init/adopt` 未走 LockedWriter**(主动申报,存在 TOCTOU 窗口)。裁决:**v1 接受**。依据:实测三种并发场景均未造成数据损失或文件损坏(合法 v1 文件尚不存在时无法用现有 API 加锁,这是鸡生蛋问题)。**待办**:改用 `create_new` 原子创建消除窗口。
3. **ID 为「时间+PID」base36,非真随机**(主动申报)。裁决:**v1 接受,但必须在多分支场景前修**。依据:24 进程并发实测无碰撞;但实测确认 ID **单调可预测**(`5ddh`→`5e89`→`5e8c`→`5e8f`),与 spec §2「随机 base36」的初衷不符 —— 该设计的目的不只是防碰撞,更是防**跨分支合并时的相邻/易混淆 ID**(beads 用 hash ID 正是为此)。**待办**:改为随机源。

### 其他缺陷(captain 发现)

- **错误信息张冠李戴**:重复 `init` 时报「operation would create an invalid task line: TODO.md already exists」—— 复用了错误的 Error variant,前缀误导。exit code 与 `--json` envelope 均正确,仅文案问题。

## 验证方自身的错误(如实记录)

1. 首次写验证程序时误用 `todo_core::projection::Projection`,实际类型已在 crate 根导出 —— **captain 未先读接口**,非实现缺陷。
2. 猜测 `LockedWriter` 方法名为 `write`,实际是 `update` —— 同上。
3. 崩溃恢复首测用了 macOS 不存在的 `flock`/`timeout` 命令,持锁脚本根本没拿到锁,测试无效 —— 已用 Rust 重写后重测。
4. 误判重复 `init` 返回 exit 0,实为 `echo $?` 捕获了管道中 `head` 的退出码 —— 实际是 1(正确)。**险些据此误报产品缺陷。**
5. t7 验收时 JSON 解析报 KeyError,一度以为是回归;实为 §6.5.6 落地后 schema 新增 `data.report` 层级,**我的脚本用了旧结构**。
6. 首次 shallow clone 测试的克隆源提交里根本没有 TODO.md(创建时序错误),引擎正确返回 exit 3,被我误读为异常 —— 重新构造后才是有效测试。

---

## T5 — 随机 ID(通过)

| 验证项 | 方法 | 结果 |
|---|---|---|
| 真随机而非仅无碰撞 | 生成 200 个 ID 做**单调性统计** | ✅ 相邻递增对 **103/199 ≈ 51.8%**(真随机应 ≈50%,旧时间戳方案 ≈100%)。首字符覆盖 36/36,前 2 位 189/200 种 |
| 碰撞加长 | 读测试源码 | ✅ 用**注入式假随机源**强制制造碰撞并断言加长到 7 位,非靠撞运气 |
| 错误文案 | 重复 init | ✅ 已改为专门的 `FileAlreadyExists`,文案说人话 |

## T6 / T7 — 对账引擎(通过,经一轮打回)

### 首轮(t6)通过项
干净仓库零输出、非 git 优雅降级(含 `skipped` 说明)、物证三态(`evidence-reverted` 与 `evidence-missing` 区分)、状态只升不降、语义层只吃收窄候选集(`SemanticCandidate` 不含仓库全量内容,mock 用 `received()` 使收窄可测)。

### 首轮发现的真缺陷
**shallow clone 未识别 → 大规模误报**。实测 `git clone --depth=1` 后 `is-shallow-repository` 为 `true`,但引擎报 4 条 suspected、`skipped` 为空,把截断历史外的物证全判为失效。**CI 默认即 `--depth=1`,首次运行就会满屏误报。** 注:实现方 t6 output 自称已处理 shallow,实测证明未兜住 —— 这正是独立验证的价值。

### 打回原因(严重)
`--apply` **删除了 `🔗` 物证与 `⛔` 依赖 token**。一个「工作被 revert」的任务在对账后退化为看不出任何问题的普通未完成任务,**下次对账再也发现不了**,漂移被永久掩埋。等于发现火灾后拆掉火警。

根因一半在 captain:该裁决当时只存在于聊天消息,且消息晚于实现方完工。**已将规则写入 spec §6.5「对账引擎的不可协商约束」**,不再依赖对话传递。

### 修补后复验(全部通过)
| 验收项 | 结果 |
|---|---|
| `--apply` 后 `🔗`/`⛔`/`→` 是否保留 | ✅ 三类全部原样保留,无可自动修项时文件**逐字节未变** |
| §6.5.6 未处理项提示 | ✅ 输出 `applied 0, skipped 3 (manual judgment required)` |
| 干净仓库零输出(回归) | ✅ 保持 |
| shallow clone 降级 | ✅ 完整克隆 0 findings 无跳过;shallow 克隆 0 物证 findings + 明确 skip 原因。**两者对比证明是真识别 shallow,而非碰巧没检查** |
| 重复 ID 分层 | ✅ 无引用者自动修、有引用者只报不修(`applied 1, skipped 1`) |

### 由实现方发现、captain 采纳的 spec 缺陷
实现方指出 §6.5.2 与 §6.5.3 自相矛盾:前者称重复 ID 属 confirmed,后者称有外部引用时降级 suspected。
**裁决:错在 §6.5.3,已更正。** 依据 §6.5.2 判据 —— `confirmed` 表示**事实确定**,`suspected` 表示完成判定或**事实存疑**。重复 ID 是确定事实,不确定的只是修法,而修法不唯一已由 `suggested_action == null` 表达,不应再用层级重复表达一次。实际后果亦支持:重复 ID 会静默破坏一切基于 ID 的操作,埋进 suspected 更危险。

## T10 — Tauri 后端骨架与 DesktopBackend(通过)

原实现成员长时间无文件或构建活动后被移除。`desktop-sol-engineer` 使用同一路由 `openai/gpt-5.6-sol`、推理档位 `xhigh` 接管现有磁盘成果；未重建或丢弃既有文件。

| 验证项 | 方法 | 结果 |
|---|---|---|
| Rust 回归 | captain 独立运行 `cargo test --workspace` | ✅ workspace 全部测试通过；Desktop 专项 12 项通过 |
| 严格静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` | ✅ 通过 |
| 稳定 ID 移动 | 审查接口并复跑「旧 Snapshot 后外部插入」用例 | ✅ 前端只提交 `MoveTarget` 稳定 ID；索引在 `LockedWriter::update` 的新鲜 `Document` 内解析 |
| Today 边界 | 注入 `FakeClock` | ✅ 使用本地日期；`upcoming` 仅包含严格未来 7 天；第 8 天被排除 |
| Capture 数据安全 | marker-like Unicode、多行、截断、错误长度、首次并发 append | ✅ length-prefixed 格式可无损往返任意 UTF-8；损坏文件被拒绝；首次创建无丢失更新 |
| Triage 部分成功 | 人为破坏 Capture 删除阶段 | ✅ 返回已创建的 `task_id`，不谎报完整成功 |
| 文件 watcher | 连续 5 轮真实测试；每轮两次 temp-file + rename | ✅ 监听父目录后两次替换均收到最新内容；`notes.md`、锁文件与临时文件噪音不触发 |
| 1000 任务性能 | captain 独立 `--nocapture` 复测 | ✅ **16.42 ms**，低于 100 ms 预算 |
| Tauri 编译 | 项目本地 CLI：`tauri build --debug --no-bundle` | ✅ 生成 `target/debug/todo-desktop`；图标为合法 128×128 RGBA PNG |

后端命令包含 `open_project`、`snapshot`、`mutate`、`capture_list`、`capture_append`、`capture_delete`、`capture_triage` 与 `desktop_status`。Tauri host 直接调用 `todo-core`，未启动 CLI 子进程。

## T11 — 看板、今日视图与随记 UI(通过浏览器验收，Tauri 真机见 T12)

| 验证项 | 方法 | 结果 |
|---|---|---|
| 前端门禁 | captain 独立运行 `pnpm typecheck && pnpm build` | ✅ 最终 typed bridge 收紧后复跑通过；生产 JS gzip 约 75.58 kB，CSS gzip 约 9.82 kB |
| 离线字体 | 审查源码与构建资产 | ✅ Bricolage Grotesque 与 JetBrains Mono 均打包为本地 `.woff2`；源码无 Google Fonts 或其他外部字体 URL |
| 看板主路径 | Playwright browser mock | ✅ 新增任务；键盘「移动到列」菜单；authoritative Snapshot 返回后落位；横向列滚动 |
| 今日视图 | Playwright 切换并检查分组 | ✅ 逾期、今天、未来 7 天三组均可访问 |
| 随记与 Triage | 新增包含 `<!--/capture-->` 的 marker-like 文本，再分拣 | ✅ Capture 出现后可分拣；分拣后从 ledger 移除并进入 Project Task mock |
| 全局速记窗口 | 520×180 viewport；`Ctrl+Enter` | ✅ textarea 自动聚焦；保存后清空；成功状态仅出现一次 |
| 响应式 | 1180×780 与 720×780 截图和可访问性树 | ✅ 主窗口与窄窗口均可使用；720 宽保留横向看板与紧凑导航 |
| 控制台与网络 | Playwright console/requests | ✅ 无应用错误；仅加载本地静态资产 |
| 真实 Tauri bridge | 对照 `src-tauri/src/lib.rs` 逐项审查 | ✅ `MoveTarget`、`desktop_status`、Capture authoritative list、Triage `CommandValue` 已按真实返回结构解包；启动主动尝试 `snapshot`，不依赖早期事件 |

视觉采用工程笔记/编辑台方向：暖纸网格、墨色侧栏、cobalt/朱红/苔绿状态色。没有引入 UI kit 或全局状态框架。

## T12 — macOS 真机、性能与打包(通过，保留一项人工验收)

| 验证项 | 方法 | 结果 |
|---|---|---|
| 最终 Rust 门禁 | captain 独立运行 `cargo test --workspace` 与严格 Clippy | ✅ 全部通过；Desktop 专项增至 13 项 |
| 并发 Triage | 两个线程、两个 `DesktopBackend` 同时分拣同一 Capture | ✅ Capture lock 覆盖读取、创建任务与删除；仅 1 次成功、项目中仅 1 个同正文任务 |
| 测试数据隔离 | debug-only `TODO_DESKTOP_TEST_CAPTURE_PATH` | ✅ 真机测试可使用 `/tmp` inbox；release 仍固定使用 `~/.todo/inbox.md`；验收结束后真实 `~/.todo` 仍不存在 |
| 主窗口可见 | CoreGraphics `optionOnScreenOnly`，确认 layer 0 的 1180×780 窗口 | ✅ standalone 连续 5 次为 **330.5–370.0 ms**；低于 2 s 预算 |
| setup 指标 | 原生 `desktop_status` debug log | ✅ 本轮实测 **274 ms / 334 ms**，`shortcut_status=registered` |
| 全局快捷键 | 系统级 `CGEvent` 发送 `Cmd+Shift+Space`，再用 CoreGraphics 查窗；人工物理操作复核 | ✅ 出现 520×180、layer 0 的预创建窗口；handler dispatch log 为 **2–4 ms**；正式 `.app` 能获得前台焦点 |
| Escape | 增加 window-level `keydown`，不再依赖 textarea 焦点；人工操作正式 `.app` | ✅ Esc 能正常隐藏速记窗口；按钮焦点也走同一 handler |
| `.app` bundle | `tauri build --debug --bundles app` | ✅ 生成 `target/debug/bundle/macos/Todo.app`，36 MB，arm64 |
| bundle 签名 | 本地 ad-hoc 深签名后 `codesign --verify --deep --strict` | ✅ 通过；这是开发签名，不是 Developer ID 签名，也未 notarize |
| bundle 启动 | 直接启动 bundle 内二进制并等待 layer 0 主窗 | ✅ 首次 **1204.9 ms**，签名后复核 **590.5 ms**，均低于 2 s |
| 进程清理 | 检查 `todo-desktop` 与 TCP 1420 | ✅ 无残留原生进程或 Vite listener |

收尾时收到一组晚于首个 bundle 的 bridge 类型收紧：Rust `DesktopStatus` 与 UI 派生 `WorkspaceStatus` 被分离，Triage 改为强制非空 `task_id` 的 tagged union，全局 `Cmd/Ctrl+Enter` 也移到 window handler。captain 发现同一批晚到文件还留下了引用缺失 `native_test.js` 的 debug harness，导致 bundle 编译失败；该 harness 从未接入 setup，已完整移除。随后重新通过前端门禁、桌面 crate 测试、严格 Clippy、`.app` 构建、ad-hoc 深签名和 LaunchServices 双窗口验收。

### 未自动化的真机路径

当前 macOS 会话拒绝向 System Events 发送 Apple Events，错误为 `-1743`。因此，没有把「点击原生文件选择器、在 WKWebView textarea 输入文字、观察界面刷新」写成自动化通过项。用户已在正式 `.app` 上人工确认速记窗口获得前台焦点且 Esc 可正常隐藏。其余逻辑由三组独立证据覆盖：

1. browser mock 的完整交互路径；
2. Rust 的 authoritative mutation、Capture、watcher 与并发测试；
3. TypeScript bridge 与 Rust command 的参数和返回结构逐项对照。

正式对外发布前仍应由具备 Accessibility 权限的人工作一次原生文件选择、任务写回、Quick Capture 文本保存与外部编辑刷新。此限制不影响当前开发 `.app` 的可运行性，也不改变已测得的启动与快捷键窗口性能。

## T3 缺口 2 修复 — init/adopt 原子创建(通过)

T3 验收时记录的「`init/adopt` 未走 `LockedWriter`，存在 TOCTOU 窗口」已修复。

| 验证项 | 方法 | 结果 |
|---|---|---|
| 缺陷可复现 | 并发 `init`，统计同时成功的调用者 | ✅ 修复前 **5/40 轮**出现多个成功者，最多 2 个同时成功 |
| 真实数据损失 | 预置两条用户任务后并发 `init --adopt` | ✅ 修复前 **2/40 轮**用户任务被覆盖丢失 |
| 修复后 init | 120 轮 × 32 进程，共 3,840 次并发创建 | ✅ **0** 轮多成功者；`max-simultaneous-winners=1` |
| 修复后 adopt | 120 轮 × 6 进程并发接管 | ✅ **0** 轮丢失用户任务 |
| 回归测试有效性 | 把新测试跑在**旧代码**上 | ✅ 确实失败(4 个成功者而非 1 个)，证明不是永远为绿的空测试 |
| 行为未回归 | 重复 `init`、已有 frontmatter 的 `adopt` | ✅ 均退出码 1；重复 `init` 后文件逐字节未变 |
| 门禁 | `cargo test -p todo-cli`、`clippy -D warnings`、`cargo fmt --check` | ✅ 16 项测试通过，静态检查与格式干净 |

实现要点：`init` 用 `create_new` 把创建窗口交给内核裁决；`adopt` 因为是重写既有文件，改为先取 advisory lock 再读，写入走 `atomic_write`。回归测试使用真实多进程，因为该竞态只存在于进程之间，进程内测试会给出虚假信心。

验证方自身的错误：首个探针让 24 个进程并发 `echo >>` 同一文件统计成功数，实测会丢行，导致高并发下反而「测不出问题」。改为每个胜出者写独立标记文件后结果才可信。**这个假阴性差点让我判定竞态不存在。**

## 桌面端命令层 e2e 契约测试(通过)

此前桌面端没有任何自动化测试，Rust 与 TypeScript 之间的契约只靠人工逐项审查。而已发现的桌面缺陷**全部是 shape mismatch，没有一个是逻辑错误**，因此测试断言序列化后的 JSON，而不是 Rust 值——断言 Rust 结构体一个历史缺陷都抓不到。

测试位于 `apps/desktop/src-tauri/tests/command_contract.rs`，共 11 项，覆盖 snapshot、mutation、Capture、Triage 与 status 全部命令，并直接使用 `apps/desktop/src/lib/desktop.ts` 中的真实 payload 字面量。

为避免出现「测试路径」与「生产路径」两份实现，命令体已抽到 `ops::DesktopOps`，`#[tauri::command]` 退化为薄适配层。测试驱动的是生产同一份代码。

### 反证：注入缺陷确认测试会变红

绿色测试本身不构成证据。以下每类缺陷都单独注入、确认变红后还原：

| 注入的缺陷 | 结果 |
|---|---|
| `MoveTarget`/`DesktopIntent` 的 serde tag 由 `type` 改为 `kind` | ✅ 变红 |
| `snapshot.project_path` 改为 camelCase | ✅ 变红(2 项) |
| `TriageResult` 的 `task_id` 改名 | ✅ 变红 |
| `CommandValue` 去掉 `status` tag 改为 untagged | ✅ 变红(2 项) |
| `ShortcutStatus` 不再是 tagged union | ✅ 变红 |

这五类正是此前实际发生过的 bridge mismatch。

### 覆盖的产品红线

除 shape 外，测试还锁住三条行为红线：完成状态写回后未触碰行逐字节保留且行数不变；marker-like 与多行 Capture 无损往返；截断的 inbox 必须报错而不是静默丢记录。

| 门禁 | 结果 |
|---|---|
| `cargo test --workspace` | ✅ 70 项通过 |
| `cargo clippy --workspace --all-targets -- -D warnings` | ✅ 干净 |
| `cargo fmt --all -- --check` | ✅ 干净 |
| `pnpm typecheck && pnpm build` | ✅ 通过 |

未重建 `.app` bundle，人工验收对象保持不变。

遗留：前端交互层(Playwright)自动化尚未纳入 CI，Tauri IPC 的实际序列化由本测试的 `wire()` 以同一 serde 路径模拟，而非经过真实 webview。

## MSRV 下限实测(对抗 3 C3)

对抗 3 C3 判定:README 的 Rust 版本承诺不能只抄 `Cargo.toml` 的 `rust-version`,必须由锁定依赖图证明,否则严格照做的新用户会在第一条构建命令上失败。此处记录双向实测,使该字段不再是未经验证的愿望值。

| 验证项 | 方法 | 结果 |
|---|---|---|
| 锁定图真实 MSRV | `cargo metadata --locked` 汇总各 package 的 `rust_version` 取最大值 | 1.88.0(`globset 0.4.20`、`icu_* 2.3.x`、`time 0.3.55`、`plist 1.10.0`、`darling 0.23.0`) |
| 声明下限可构建 | `rustup run 1.88.0 cargo build --locked -p todo-cli` | ✅ 通过 |
| 低一版必失败 | `rustup run 1.87.0 cargo build --locked -p todo-cli` | ✅ 如期失败(exit 101,`rustc 1.87.0 is not supported by the following packages`) |

反向用例是这组验证的关键:它证明 1.88 是**精确下限**而非保守高报 —— 低于它会在依赖解析阶段直接失败,失败早于任何编译。

CI 不硬编码版本号,而是由 `.github/workflows/ci.yml` 与 `release.yml` 用 `awk` 从 `Cargo.toml` 的 `rust-version` 读出并安装同一工具链,因此 README、manifest、CI 三者不会再各自漂移。日后抬升依赖导致 MSRV 变化时,只需改 `Cargo.toml` 一处,CI 自动跟随;但**必须重跑上表的双向实测并更新此节**,否则 C3 会以新版本号原样复发。

## lint 重复 ID 复验(对抗 3 C14)

对抗 3 C14 判定第 54 行「lint 有效性｜注入重复 ID｜正确检出」已与源码分叉,因为当时的 `lint` 不调用 `duplicate_ids()`。本轮重新核对:该结论**当前成立**,不是失真记录 —— `crates/todo-cli/src/main.rs` 的 `lint()` 已经遍历 `document.duplicate_ids()` 并产出 `duplicate-id` 问题。故保留第 54 行原状。

| 验证项 | 方法 | 结果 |
|---|---|---|
| 重复 ID 检出 | captain 自造含重复 `t:aaa111` 与 `[/]` 非标准 checkbox 的文件,实跑 `todo lint` | ✅ 同时报 `duplicate-id`(error)与 `nonstandard-checkbox`(warning),exit 6 |
| JSON 契约 | 消费 `todo lint --json` | ✅ `severity`/`code`/`line`/`message` 齐备;重复 ID 定位到**第二次出现**的行 |
| 回归锁定 | 读 `crates/todo-cli/tests/cli.rs:313` `lint_reports_duplicate_stable_ids` | ✅ 断言 exit 6、`severity=error`、精确行号 9、message 含 ID,非占位测试 |

仍需注意 C14 的另一半:lint 只覆盖**纯文档结构**(解析错误、重复 ID、非标准 checkbox)。依赖、死引用与 Git 物证问题由 `reconcile` 检出,跑 lint 绿色不等于这些层也干净。README 命令表已据此写明范围与分工,不再使用「检查格式问题」这一泛称。

## 对抗 3 全条目复核与 C7/C1/C15 修复

对 16 条逐条重新取证(每条独立核查 + captain 抽验 C7/C16/C6/C8)。结论:**C2、C3、C4、C10、C14、C16 已失效**(后续提交已修);**C1、C5、C12、C15 半修**;**C6、C7、C8、C9、C11、C13 仍成立**。本轮修掉其中三条无需产品决策的。

### C7 — hooks 输出默认不再打印配置正文

修复前实测:造含假密钥的 `settings.json` 后,`preview` / `install` / `uninstall` 三条命令**全部**原样打印密钥(各命中 1 次),而 README 只警告 `preview`。这个限定措辞比不警告更糟——它暗示写入类命令的输出是安全的。

| 验证项 | 方法 | 结果 |
|---|---|---|
| 默认不泄漏 | 三条命令 × 人类/`--json` 两种输出 | ✅ 密钥命中 0;仍打印路径、`changed`、备份位置 |
| opt-in 仍可见 | `--show-content` | ✅ 完整正文照常输出 |
| 回归锁定 | `hook_commands_never_print_config_secrets_without_show_content`、`show_content_still_prints_the_full_config_when_asked` | ✅ 通过 |

`--json` 的 `content` 字段同样替换为占位符 —— 只改人类输出会留下等价的泄漏面。原有三个断言正文的测试改为显式 `--show-content`,保留其覆盖而非削弱。

### C1 — 已配置 provider 却静默跳过语义层

修复前实测:`TODO_LLM_PROVIDER` 已配置时,不带 `--semantic` 的 `todo reconcile` 返回 **exit 0 且 `checks_skipped` 为空**,与 C2 刚建立的「7 才表示没查完」契约直接冲突。

关键分寸在于**区分三种情况**,而不是一律报跳过:

| 场景 | 期望 | 实测 |
|---|---|---|
| 配了 provider,未带 `--semantic` | 7 + 具名原因 | ✅ `semantic check skipped: a provider is configured but --semantic was not passed` |
| 显式 `--no-semantic` | 0 | ✅ 0 |
| 未配 provider,默认运行 | 0 | ✅ 0 |

第一版改法把「只要没跑语义层就报 skipped」写进 core,结果 `reconcile_defaults_to_structural_only_in_a_complete_git_repository` 立刻变红。该测试是对的:`hooks.rs:235` 注入给 agent 的指令要求收工前跑 `todo reconcile --no-semantic`,若那条路径恒返回 7,退出码 7 会退化成永久噪声,反而摧毁 C2 建立的信号。故改为只在 CLI 层针对「配了却没用」这一真实危险情形报跳过。回归测试 `configured_semantic_provider_that_never_runs_is_reported_as_incomplete` 三种场景全覆盖。

### C15 — `--help` 退出码文案

`main.rs` 的 `after_help` 仍写「6 lint issues」且完全没有 7,而 `hooks.rs:235` 给 agent 的口径已是「6 findings, 7 checks incomplete」——同一仓库内自相矛盾。已统一为「6 findings (lint issues or reconcile findings); 7 checks incomplete (a check could not run — unverified, not clean)」。7 的缺失比 6 的措辞更危险:`--help` 读者根本看不到 7 的存在,容易把它当未知错误或误判为通过。

### 门禁

| 门禁 | 结果 |
|---|---|
| `cargo test --workspace` | ✅ 全绿,0 failed(新增 3 项回归测试) |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | ✅ 干净 |
| `cargo fmt --all -- --check` | ✅ 干净 |
| `pnpm typecheck` | ✅ 通过 |

未修的高危项与其阻塞原因:**C6**(hook 裸 `todo` + `|| true` 吞错,需改 `current_exe` 并加 `hooks doctor`)、**C8**(仍无 LICENSE,`DECISIONS.md:58-62` 四个选项未拍板,属产品决策)、**C5**(adopt 遇普通 frontmatter 报错、既有标题致真任务变 `column:null` 从默认视图消失)、**C9/C11/C13**(README 措辞层,可合并处理)。

## C6 / C5 / C9+C11+C13 修复(三 agent 并行)

由三个 openai/gpt-5.6-sol 成员并行处理,captain 对每项**独立复验**(实跑,不采信成员的自测报告)。

### C6 — hook 不再吞错,且不再依赖 PATH

两层缺陷。成员先修了「吞错」一层:去掉 `|| true`(保留 `2>/dev/null` 以免 SessionStart 输出 shell 噪音,但非零退出码得以传播),并新增 `todo hooks doctor`。captain 复验时发现**主因未修** —— 落盘的 hook 仍是裸 `todo`,`current_exe` 全仓零引用,`run_capture` 仍是 `Command::new("todo")`。

关键区分:去掉 `|| true` 只是把失败从**静默地永远失败**变成**响亮地永远失败**,并未移除导致失败的 PATH 依赖。成员用受限 PATH 下 exit 127 作为修复证据,但那恰恰是**残留 bug 的复现**,不是修复的证明。据此开 t4 要求补齐。

| 验证项 | 方法 | 结果 |
|---|---|---|
| 落盘命令含绝对路径 | 装入临时 HOME 后读 `settings.json` | ✅ `TODO_HOOK_ID=... '/Users/.../todo' hooks context --agent claude 2>/dev/null` |
| 受限 PATH 下真能注入 | 真实项目内 `env -i PATH=/usr/bin:/bin sh -c "$CMD"` | ✅ exit 0,输出 `TODO next: [m38737] visible task` |
| 旧 hook 不被孤儿化 | 预置裸 `todo` 旧 hook 后重装 | ✅ SessionStart 条目数 1(替换而非重复);卸载后残留 0 |
| `run_capture` | 读 `hooks.rs` | ✅ 改用解析出的 executable |

复验中一个自身失误值得记录:首次受限 PATH 实跑得到 exit 0 且**零输出**,形似静默失败;实为当时目录没有 `TODO.md`,空输出正确。改到真实项目内重跑才得到正确结论 —— 若采信首次结果,会误报一个不存在的 bug。

**测试覆盖的一处倒退**:doctor 集成测试被改为新的健康契约(`available=true`、exit 0)是对的,但这样一来 exit 1 分支**完全失去覆盖**。该分支只有 `current_exe()` 失败才可达,集成测试无法触发,故 captain 在 `hook_command` 接缝处补了单元测试:未解析出可执行文件时回退裸 `todo`、含空格路径的 shell 引用、以及**路径内含单引号**的转义(否则引号提前闭合,路径会裂成多个 shell 词)。captain 自己最初写的一条断言也是错的(断言回退命令不含 `/`,但 `2>/dev/null` 就含 `/`),已改为剥掉 marker 前缀后再判断。

### C5 — adopt 不再让真任务消失

| 验证项 | 方法 | 结果 |
|---|---|---|
| 普通 frontmatter 可接管 | 含 `title:`/`author:` 的文件跑 `init --adopt` | ✅ exit 0(此前 exit 1 报 "already has frontmatter") |
| 真任务保持可见 | 自定义 `## Backlog`/`## In Progress` 下各一条真任务,跑 `todo list` | ✅ 两条都在默认视图(此前默认列表为空,仅 `--all` 可见) |
| frontmatter 无损合并 | 读接管后文件 | ✅ 注入 todo-spec/columns,用户 `title`/`author` 逐字保留 |
| 围栏假任务不被插 ID | ```markdown 围栏内假任务 | ✅ 全文恰好 2 个 `<!--t:`(仅两条真任务) |

列映射规则:既有 H2 标题保守降级到生成的 Todo 列之下(`## Backlog` → `### Backlog`),不猜测工作流语义。满足「真任务绝不从默认视图消失」这一硬性不变量,同时不发明工具无法验证的语义映射。

### C9/C11/C13 — README 措辞

C13 开头重写为「问题→方法→当前边界」,三要素护城河(Git 物证 / 字节区间无损回写 / 只报告不擅改)首次同时出现在首屏 —— 其中**无损回写此前在开头完全缺席**。C11 事实源限定到 per-repo Project Task,并写明 Capture 的 `~/.todo/inbox.md` 不进 Git、不受 `.todo/history/` 还原点保护、需单独备份。C9 新增实验性 MVP 与待验收项披露,以及首次使用前提交/备份并审查 diff 的建议。

captain 复验:五处近期修好的段落(MSRV 1.88 行、lint 范围行、退出码 7、语义对账节、hooks 密钥警告)全部完好;零许可证声明;零不可核实断言。

**成员的一处正确克制值得记录**:任务描述里提供了 dogfooding 起始日、两周基线、5 人试用等具体事实,成员**主动不写**,理由是这些只出现在调研/对抗материал中,无法从权威项目状态文件独立核实。这是对的 —— 把无法核实的具体数字写进成熟度披露,正是 C9 所指控的同一类缺陷。

### 最终合并门禁

成员各自的绿色门禁**不构成合并态证据**(两名工程师并发编辑同一 `main.rs`,期间确实出现过一次瞬时编译中断,由成员间直接沟通解决)。以下为 captain 在全部工作落地后运行的权威结果:

| 门禁 | 结果 |
|---|---|
| `cargo test --workspace` | ✅ 0 failed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | ✅ 0 error |
| `cargo fmt --all -- --check` | ✅ clean |
| `pnpm typecheck` | ✅ pass |
| `git diff --check` | ✅ clean |

### 已知残留(记录而非扩大范围)

`run_capture` 在 spawn 失败时仍返回 `String::new()`,而 `context() -> String` 没有位置区分「无内容可注入」与「子进程根本没启动」。要传播这一差异需改 `context()`/`context_with_deadline()` 的返回契约,超出 C6 范围。

实际风险已显著下降:接入 `current_exe()` 后自调用不再依赖 PATH ——

```
$ env -i PATH=/nonexistent HOME=/tmp/spawn todo hooks context --agent claude
TODO next: [gl7ocv] a task     (exit 0)
```

即 PATH 完全不可用时自调用仍成功,C6 场景已无法触达该分支。剩下的是真正罕见的情形(绝对路径已解析但 exec 仍失败:二进制被中途删除、权限变更、进程表耗尽),且 `todo hooks doctor` 已为运维方提供检查手段。若日后要闭合,应连同 `context()` 的错误契约一并设计。

对抗 3 剩余未闭合项:**C8**(无 LICENSE)—— 属产品决策,`DECISIONS.md:58-62` 四个选项仍未拍板,不在工程范围内。

## 证据门:已跑与不可跑

证据门的权威定义在 `调研文档/dk/我的理解-调研方案与当前实现对照3.md:71`:「漂移报告能否让看板重新被信任、round-trip 无损率基线,都要等 2 周 dogfooding 与外部试用数据」。本节把其中**当下可测的部分**跑出实测数字,并明确区分**结构上无法补的部分**。

### 一、无法补的部分(先说清楚,避免伪造成熟度)

| 门项 | 现状 | 为何补不了 |
|---|---|---|
| 2 周 dogfooding 基线 | ❌ 不可得 | 仓库首个 commit 为 2026-08-31,最新为 2026-09-01,**全部生命周期 2 天**。任何「两周基线」都是伪造。 |
| 5 名外部开发者试用 | ❌ 不可得 | 无外部用户;本机无法产生他人试用数据。 |

`TODO.md` 的真实自举足迹:`git log --follow -- TODO.md` 共 **6 个 commit,全部集中在 2026-08-31**。当前 13 条任务、1 条完成、2 个真实 `🔗` 物证区间。这是「自举已启动」的证据,**不是**「已持续运行两周」的证据。

因此 README 的成熟度披露继续**不写**具体天数与试用人数(见前节 readme-writer 的克制),只写可核实的状态。

### 二、round-trip 无损率基线(可测,已跑)

样本为含中文、emoji、制表符、变体选择符、代码围栏假任务、行内代码假任务、非标准 checkbox `[-]`、tag/priority/order_key 的文件。

| 验证项 | 方法 | 结果 |
|---|---|---|
| 反复 mutate/undo 后逐字节还原 | `done`/`undone` 循环 **100 次**,每次与原文 diff | ✅ **drifted 0 / 100**,末态逐字节相同(441 → 441 bytes) |
| 围栏假任务不被动 | 同上样本 | ✅ 围栏内容原样,全文 ID 数恰为 2(仅两条真任务) |
| 非标准 checkbox 不被吞 | `[-]` 行 | ✅ 保留,由 lint 以 warning 暴露 |

**基线结论**:在上述样本与 100 次循环下,round-trip 无损率 **100%**。这是本轮能给出的最强 round-trip 数字,但**样本由我构造**,不等于真实用户文件分布。

### 三、漂移报告是否可信(可测,已跑)

「看板能否重新被信任」的可测代理是:reconcile 在**健康**与**被破坏**两种输入下是否给出不同且正确的判断。

| 场景 | 结果 |
|---|---|
| 本仓库真实历史 | ✅ `no reconciliation findings (all checks ran)`,exit 0,**0 check did not run** |
| 构造仓库:物证区间有效 | ✅ 同上,exit 0 |
| 构造仓库:注入死 commit 引用 | ✅ `confirmed: evidence-missing`,exit 6 |

反向用例是关键:仅有「健康时为绿」不能证明报告有判别力,必须证明**被破坏时会变红**。两者齐备,该门项在结构层成立。语义层仍未接真实 provider(见 C1),故不能声称「任务正文与代码已核对」。

### 四、本轮暴露的真实缺陷:progress 标记无法清除

跑 round-trip 时首次得到 **DRIFTED**,根因不是回写失真,而是一条缺失的 CLI 能力:

- `todo progress <id> 50 --note "..."` 写入 `◐50`;
- `todo note <id> --clear` 只清 `↳` 说明行,**`◐50` 残留**;
- `todo progress <id> 0` 被拒:`progress must be 1-99; got 0. Use 'todo done' for complete, or leave progress unset for not started`;
- 但 `percent` 是**必填位置参数**,「leave progress unset」在 CLI 上**根本无法表达**;
- 目前唯一清除路径是 `done` 再 `undone`,即「先谎报完成再撤回」。

即帮助文本承诺了一条不存在的操作。改用 `done`/`undone` 清除后,100 次循环 drifted 0 —— 故**无损回写本身没问题**,缺的是清除 progress 的正当入口。已记入 `TODO.md` 待办,不在本轮扩范围修复。

## 配置任务列与 ecommerce 实战适配

对应任务 `57wlfi`；需求、接口与边界见 `task-columns-spec.md`。

问题并非空子菜单的 CSS 颜色：ecommerce/TODO.md 只有 `todo-spec: 1`，没有列声明；其二级标题是文档组织、三级标题是领域、四级标题是优先级。将它接管为任务来源不能等同于把分类章节改成状态列。

用户明确选择保留原结构，只追加空默认状态列。本轮新增任务菜单入口「配置任务列…」，支持默认列或显式勾选现有唯一二级标题。预览只读；确认绑定项目、来源、typed selection 和文件指纹，后台重算受控修改，写前创建历史。不会执行客户端的任意 proposed Markdown。

### 已取得的证据

- Rust 核心回归覆盖 ecommerce 脱敏结构、原正文逐字节前缀、任务 ID/顺序/checkbox、BOM/CRLF、未知 YAML、重复标题、未闭合围栏、陈旧指纹、只读/越界来源、2 MiB 大小与 diff 内存预算。workspace tests 与严格 Clippy 通过。
- HTTP 和 Tauri 命令层契约测试验证精确来源、项目切换拒绝、取消零写入、重复确认冲突与只读保护。HTTP red 测试在新增路由前返回 404，新增能力后的同一路径通过。
- API-shaped UI 与原生 invoke/event 桩覆盖两种配置、显式完成列、取消/返回/改选择、重复提交、权限撤销、迟到预览以及写入后迟到快照。审查发现的旧快照覆盖较新 watcher 权限结果已由先红后绿的回归锁定。
- WebKit 的 Tab 初始焦点落到 body 问题已复现并修复；320×568 与 986×320 对话框可访问，支持双向键盘循环，差异两侧与底部操作可滚动访问。WebKit 配置/菜单专项 37 项通过；此入口跳过的真实服务用例另行执行。
- `E2E_COLUMNS_BROWSER=webkit bash scripts/e2e-columns.sh ../ecommerce/TODO.md` 在真实文件的临时副本上通过：预览和取消后字节/历史未变；确认后的正文仍以完整原正文为前缀，所有任务的来源、ID、正文、完成状态、层级与说明保持；新增三个空列；随后显式移动才更改任务位置。测试前后原 ecommerce 文件 SHA-256 相同。Chromium 的真实副本流程也已通过。

### 最终门禁

- `cargo fmt --all -- --check`、`cargo test --workspace --locked`、严格 Clippy：通过。
- Chromium/移动端完整串行回归：126 项通过；该入口的 16 项 live 用例按设计跳过，分别在真实服务门禁运行。
- 真实 `todo serve` 全链路：15 项通过，包含配置后移动。
- WebKit 配置/菜单回归：37 项通过；真实 ecommerce 副本 WebKit 链路另 1 项通过。
- `pnpm build`（含 TypeScript 检查）与 `git diff --check`：通过。

完整 Chromium 第一次运行曾在页面初始化时失败一项，当时另一套 live 脚本正重建同一 `dist`；未把该次运行记为成功。停止并行构建后对同一最终产物完整重跑通过。测试采用独立端口/输出目录，既有失败断言未被删除或放宽。

### 验证边界

没有直接修改或提交 ecommerce 工作树，也没有把已有领域、状态表和说明重排到默认模板。没有访问 ecommerce 生产服务或凭据。WebKit 浏览器与 Tauri invoke/event 桩是自动化证据，但不等同于已自动操作用户那一个原生 WKWebView 窗口；最终原生视觉仍需区分。开发进程已编译注册新的原生命令。

## 未归列任务直接推进

对应任务 `angi74`。无列来源的卡片可以直接拖入「推进中」，或通过菜单「开始处理」打开固定的 `defaults_and_start` 预览；确认创建默认列并移动指定任务，不需要配置后再拖一次。已有同来源推进列时使用原有移动接口，不借用其他文件的列。

- 新变体在 core 中验证来源内 ID、未完成/未归列状态，并复制 Markdown 解析器识别的完整列表项。普通续行、嵌套子任务、已完成子任务与锚定说明均保留；只在嵌套任务脱离父项时按需减去原缩进。
- 预览零写入；确认经过同一锁、指纹与历史机制，一个还原点、一次原子写入。重复确认、陈旧指纹、来源只读、任务已变化或跨来源 ID 都拒绝。
- Rust 回归复现了「已有未声明的进行中标题且任务位于首项」的零距离移动误拒绝，修复后与 CRLF、长任务、子任务及续行保真回归一起通过。完整 Rust tests、格式、Clippy 通过。
- ecommerce 真实文件临时副本已在 WebKit 完成实际拖放：取消保留全部原文与历史，确认后的文件等于后端预览，指定任务出现在推进中，仅新增一个历史条目；原 ecommerce 文件 SHA-256 未变。
- 全量门禁曾再次发现旧的折叠待办栏拖放用例不稳定。临时事件探针复现 8 次中 1 次失败：动画未结束时落点为 y=579 且真实事件命中 Doing；正常落点为 y=676 命中折叠 Todo。测试改为等待实际 grid 动画结束，再拖动；不改变任务状态/排序断言，8 次复验均通过。探针已移除。
- 最终验证：Chromium/移动端完整串行 132 项通过，16 项真实服务用例按设计在默认入口跳过；WebKit 配置/菜单 43 项通过；真实服务 15 项通过；ecommerce 真实副本拖放与取消/确认另行通过。构建/类型检查、Rust 全量测试、格式与严格 Clippy 通过。
- 按用户要求，开发应用与 1420 热更新服务在测试期间关闭，最终门禁通过前不重新启动。

## 2026-09-27 至 2026-09-30 功能交付补记

本节由 2026-10-25 的任务对账补记：以下功能已进入代码与自动化测试，但此前未写入本日志。门禁在补记当天的修复后工作树上重新执行，数字是复验结果，不是原提交当天的记录。

### 任务正文 Markdown 与原地编辑（d140ad9、aebcfee）

- core 新增受控 `set_body` intent：只重写解析器识别的任务正文，保留稳定 ID、token、续行与文件其余字节；外部修改经锁与指纹拒绝。
- 桌面端按 Markdown 渲染卡片正文，编辑在居中浮层内完成；取消、空正文与冲突路径都有交互回归。
- `task-body-markdown.spec.ts` 与 Rust workspace 回归通过。

### 本地阅读库（f8afcbc、fb7975a、2ef9e9c）

- 阅读库归档到 `~/.todo/reading/`（SQLite + 图片），属于个人数据，不进入项目文件或 Git；ADR 见 `docs/adr/0003-reading-library.md`。
- 抽取用 `readabilityrs`，抓取在 Rust 端完成以绕开跨域与 Referer 限制；微信懒加载图片就地补丁，正文经 `ammonia` 清洗后进入 webview。
- 笔记使用 W3C 文本锚点（quote + 字符偏移），阅读位置同时存百分比与块序号；0 与 100 不存锚点。
- 浏览器可导入当前页面；`todo serve` 的 HTTP 传输暂不开放阅读库，桌面端通过 Tauri asset 协议读取 `$HOME/.todo/reading/**`。
- `reading.spec.ts` 与 reading 相关 Rust 回归通过（10 通过、1 忽略）。

### AI 会话与 DSH 桥（3ab4f11、48ff807）

- `todo ai` 的会话状态以 `(source, session_id)` 为主键，存于 `~/.todo/ai/sessions.json`，不进入 `TODO.md` 与 Git；状态机、排序与退出码见 `docs/ai-feed-spec.md`。
- DSH 桥接按宿主生命周期发布 `running` / `waiting` / `unread` / `seen` / `failed` / `handled`，并监听 `session/created` 与 `session/disposed`，避免保留已释放会话。
- `ai.spec.ts`、`crates/todo-cli/tests/ai.rs`、`serve_ai.rs` 通过；桥接目录自带独立依赖，本次未重新安装或重跑其测试。

### 匿名使用统计（0ad565f）

- 桌面端默认向自托管 Umami 发送视图名、动作名、版本、平台与屏幕尺寸；不发送任务内容、文件路径或项目名，不设 Cookie、不记录身份，可在设置关闭；CLI 不发送任何统计。
- 实现审查通过；该功能没有新增自动化测试，属于本节的验证边界。

### 双语官网与图标（ab7f200、f9e5f4b）

- `web/` 生成 `/en/`、`/zh/` 两份完整静态页与根路径语言路由，构建时校验两种语言结构一致；`npm run build` 通过。
- 图标改为图像优先的浅色/深色两版，favicon 跟随系统外观；`pnpm --filter @todo/desktop test:identity` 8 项通过。站点部署结果与图标视觉未在本轮浏览器中人工复核。

### 2026-10-25 对账与修复

- `todo evidence` 为 `n9f4pk`、`57wlfi`、`angi74` 补写了 Git 区间；`todo archive` 把 6 个已完成顶层任务移入 `TODO.archive.md`。本轮修复完成的 `krr4qq`、`z5t7gq`、`c2j6xb` 也随后归档（累计 9 项）。`todo lint` 无问题，`todo reconcile` 从 3 条 suspected 恢复为 0 finding（exit 0）。
- `todo progress <id> --clear` 删除 `◐` token，不再用 `◐0` 表达清除；`--clear` 与百分比互斥，严格策略下清除不要求说明。新增 `progress_can_be_cleared_without_claiming_completion` 与 `progress_requires_a_percent_or_clear` 回归。
- `hooks context` 的子进程在 Unix 放入独立进程组，超时用 `killpg` 终止整棵树；Windows 走 `taskkill /T /F`。新增 Unix 回归 `terminate_tree_reaches_descendants`，用 shell 派生的 `sleep` 验证后代确实被终止。Windows 分支未在 Windows 实机执行。
- 移除 README、DSH 桥文档、规格与调研文档中的本机绝对路径；验收清单里的错误家目录改为 `/path/to/ToDo`。
- 严格 Clippy 此前被 `crates/todo-core/src/reading.rs` 的 3 个既有 lint 阻塞：两处多余引用与一处相同分支。已修复，未改变行为。
- 同一批阅读库提交也未通过 rustfmt；`cargo fmt --all` 一并格式化了 `crates/todo-core/src/reading.rs` 与 `apps/desktop/src-tauri/src/reading.rs`，均为行为中性改动。

### 本轮门禁

| 门禁 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | ✅ clean |
| `cargo test --workspace --locked` | ✅ 0 failed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | ✅ 0 error |
| `pnpm typecheck` / `pnpm build` | ✅ pass |
| `pnpm e2e` | ✅ 145 passed, 16 skipped（真实服务用例按设计跳过） |
| `./scripts/e2e-web.sh` | ✅ 15 passed |
| `pnpm --filter @todo/desktop test:identity` | ✅ 8 passed |
| `web/npm run build` | ✅ pass |
| `git diff --check` | ✅ clean |

### 验证边界

- 本轮没有可用的 Developer ID 证书与 Apple 公证凭据，未产出可分发桌面端 release。
- 三条 `#manual` 验收（原生文件选择器、看板写回、外部编辑刷新）仍未由真人执行；WebKit 原生窗口与 macOS 菜单栏未在本次复核。
- Windows 进程树终止只通过编译分支审查，未在 Windows 实机运行。
- 阅读库的网页抓取依赖真实网络；自动化测试覆盖解析与交互层，不覆盖特定站点的反爬变化。

## 2026-10-31 Workspace / Project Registry（Phase 1）

依据 `docs/workspace-project-knowledge-spec.html` 与 Phase 0 审计（`docs/workspace-knowledge-phase0-audit.md`）。实现多项目虚拟工作空间的数据层、Tauri 命令与工作空间视图。未触碰 TODO.md、reading.sqlite、inbox.md；`~/.todo/workspace/workspace.sqlite` 为独立新文件，删即回滚。

### 修改文件

- 新增 `crates/todo-core/src/workspace.rs`：Workspace/Project/成员关系注册表；`meta.schema_version` 显式迁移（旧库拒绝打开并报错，新库静默建表）；canonical path 去重；稳定项目 ID 与重关联；10 个单测。
- 新增错误变体（`error.rs`）与模块导出（`lib.rs`）。
- 新增 `apps/desktop/src-tauri/src/workspace.rs`：9 个命令薄封装；`lib.rs` 注册 + `workspace_open_project`（按 ID 打开，缺路径时拒绝并提示重关联）。
- 前端：新增 `lib/workspace.ts`（API + 内存 mock）、`components/WorkspaceView.tsx`；`Sidebar.tsx` 增加"工作空间"导航（阅读仍第一）；`App.tsx` 接入视图；`useDesktop.ts` 增加 `openRegisteredProject`（按 ID 换项目快照）；`desktop.ts` 增加 `openRegisteredProject`；`style.css` 增加 ws-* 样式。
- 新增 E2E `e2e/workspaces.spec.ts`（3 用例）。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test -p todo-core --locked --lib workspace` | ✅ 10 passed |
| `cargo test --workspace --locked`（verify-quick 内） | ✅ 0 failed |
| `cargo fmt/clippy -D warnings` | ✅ clean |
| `tsc --noEmit` | ✅ pass |
| `playwright test`（全部） | ✅ 146 passed（含 3 个新增工作空间用例） |
| `make check-quick` | ✅ 绿（24s） |

### 已知边界 / 未完成

- 旧"选择目录"入口（CommandBar）仍独立存在，尚未合并为"添加项目到工作空间"；`desktop.json` 的 `last_project` 保持原语义（双读兼容，未迁移写入注册表）。
- 打开多项目后 `DesktopOps` 仍是单活动项目（backend 池化未做）；工作空间内"打开"通过切换活动项目实现，不并行持有多个 watcher。
- Phase 2（Project Profile / Environment）及之后的 Knowledge、Session、Reading 融合未开始。
- `todo contract check` 子命令仍不存在（AGENTS.md 与 CLI 不一致，遗留环境问题）。

## 2026-10-31 Project Profile 与 Environment（Phase 2）

依据同一蓝图。实现项目档案（用户确认字段）与 Declared/Observed 环境分离；扫描为只读、秘密不落库。schema v1→v2 增量迁移。

### 修改文件

- 新增 `crates/todo-core/src/profile.rs`：`scan_environment`（package.json/Makefile/compose/锁文件/`.env.example`，只记录环境变量名，绝不读 `.env` 或密钥文件）+ `ProjectProfile`/`EnvironmentProfile` 持久化；10 个单测。
- `workspace.rs`：schema_version 升至 2，新增 `project_profiles`、`environment_profiles` 表（声明与观测分列，扫描结构上不可能覆盖声明）；v1→v2 前向迁移测试。
- `apps/desktop/src-tauri/src/workspace.rs`：+5 命令（profile_get/set、environment_get/scan/set_declared）；`lib.rs` 注册。
- 前端：新增 `components/ProjectDetailPanel.tsx`（档案编辑 + 声明/观测双栏）；`WorkspaceView` 卡片增加"档案"展开；`lib/workspace.ts` 增加 API 与 mock；样式追加。
- E2E：`e2e/workspaces.spec.ts` +2 用例（档案保存、扫描保留声明）。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test -p todo-core --locked --lib` | ✅ 73 passed（含 10 个 profile、11 个 workspace、v1→v2 迁移） |
| `playwright test`（全部） | ✅ 149 passed, 16 skipped（新增 2 用例：扫描后声明 JSON 保持 `{"node":"22"}` 不变） |
| `make check-quick`（fmt/clippy/test/build/契约） | ✅ 绿（127s） |

### 秘密保护证据

- `scan_records_env_names_but_never_values_or_dotenv`：`.env` 中 `SECRET_TOKEN=supersecret` 不出现在扫描输出序列化结果中；`source_files` 不含 `.env`。
- 扫描文件名单为硬编码白名单；无 glob 读取。

### 已知边界 / 未完成

- 观测扫描未覆盖：运行时版本号（未执行版本命令）、部署文件（Helm/K8s）、服务依赖的深度识别。
- Declared 目前是自由 JSON，无结构校验；Mismatch（声明 vs 观测差异）对比视图未做。
- Phase 3（Knowledge 文档发现与阅读器）未开始。

## 2026-10-31 Knowledge 文档发现与阅读器（Phase 3）

实现项目内 Markdown 的只读索引：规则建议逻辑类型 → 用户确认（确认结果在重扫描和内容变更后保留）→ 消毒 HTML 阅读视图（每次从磁盘重建，不落盘）。schema v2→v3。

### 修改文件

- 新增 `crates/todo-core/src/knowledge.rs`：WalkBuilder 扫描（跳过 .git/node_modules/target/dist/.todo/.virgo/.venv，≤2000 文件、512KiB/文件）、文件名/目录规则建议 11 种逻辑类型、content_hash 增量（未变跳过）、删除文件墓碑化、`render_markdown`（pulldown-cmark + ammonia，复用 reading 的 sanitize）。9 个单测。
- `workspace.rs` schema v3：`knowledge_documents` 表（UNIQUE(project_id, relative_path)，FK 级联）。
- Tauri：+4 命令（knowledge_scan/list/confirm/read）。
- 前端：新增 `lib/knowledge.ts`（API + mock，mock 渲染器做转义）；`ProjectDetailPanel` 增加"知识文档"区（扫描、类型下拉确认、建议/已确认徽章、阅读视图）。
- E2E：+1 用例（建议→确认覆盖→阅读渲染、断言无脚本执行）。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test -p todo-core --locked --lib` | ✅ 82 passed（含 XSS 不通过、外部修改即读即得、墓碑保留、确认跨重扫描） |
| `playwright test`（全部） | ✅ 150 passed, 16 skipped |
| `make check-quick` | ✅ 绿（148s） |

### 边界与门禁对应

- 「现有文档不搬迁、不覆盖」：扫描只读，无任何写回文件的代码路径（单测断言扫描后文件原样、阅读即时反映外部编辑）。
- 「HTML 可由 Markdown 重建」：HTML 不持久化，`knowledge_read` 每次从磁盘渲染。
- 「恶意 Markdown」：`render_markdown_is_standalone_and_safe` 断言 `onerror` 属性被剥离。

### 已知边界 / 未完成

- notify watcher 增量扫描未接：目前是手动触发全量扫描（hash 对账后增量入库），自动触发留待后续。
- 无全文搜索（Phase 5 范围）；阅读器无目录大纲/锚点。
- Phase 4（Session 与上下文恢复）未开始。

## 2026-10-31 Session 与上下文恢复（Phase 4）

Session 存为项目内 Markdown（`<project>/.virgo/sessions/s-<ts>.md`），文件是事实源、Git 管历史；应用只渲染/校验。无数据库表——跨天恢复 = 读文件。

### 修改文件

- 新增 `crates/todo-core/src/session.rs`：begin（单活动会话约束）/ finish（写入 Goal/Completed/Files Changed/Decisions/Validation 表格/Unresolved/Next Actions/Context；**确定性收集** `git status --porcelain` 文件清单，非 git 或失败为空不报错；测试命令与结果由调用方提供，应用绝不运行测试）/ interrupt / list / resume（最新会话 + outstanding：active 取目标、completed 取下一步）。9 个单测。
- Tauri：+5 命令（session_begin/finish/interrupt/list/resume，按注册项目 ID 解析根目录）。
- 前端：新增 `lib/session.ts`（API + mock，同生命周期契约）；`ProjectDetailPanel` 增加"开发会话"区（恢复摘要、历史列表、开始/完成/中断表单）。
- E2E：+1 用例（begin→finish→resume，切视图后历史与待续保留；断言拒绝第二个活动会话）。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test -p todo-core --locked --lib` | ✅ 91 passed（含 git 收集用临时仓库实证、finish 后 resume 取 Next Actions、interrupt 解锁） |
| `playwright test`（全部） | ✅ 151 passed, 16 skipped |
| `make check-quick` | ✅ 绿（137s） |

### Gate 对应

- 「应用重启后能恢复最近 Session、未完成事项和下一步动作」：Session 落盘项目内 Markdown，resume 输出最新摘要 + outstanding；桌面端档案面板载入时自动调 session_resume。
- 「确定性收集」：git 变更文件来自 `git status --porcelain`（单测用临时 git 仓库验证）；验证证据表格由用户/Agent 填写，无任何自动执行。

### 已知边界 / 未完成

- Session 与 Task 的关联（task_ids）未做 UI（模板字段已预留于规范，实现待 Phase 5/6 一并接入任务引用）。
- 会话文件时间戳为 epoch 毫秒（可排序），未格式化为 ISO-8601 字符串。
- Phase 5（Agent Contract/Skill/CLI/Validator）未开始。

## 2026-10-31 Agent Contract、CLI 与 Validator（Phase 5）

在既有 contract/hooks 基建上扩展：Session CLI（稳定 JSON 信封）、docs 验证器（ERROR 阻断）、Agent 接入文档与 CI 模板。未新造框架。

### 修改文件

- `crates/todo-core/src/session.rs`：+`docs_validate`（VDS001/002 ERROR、VDS003 WARNING、VDS004 INFO）+ `docs_validate_blocking`；5 个单测。
- `crates/todo-cli/src/main.rs`：+`todo session {begin,finish,interrupt,list,resume}`（JSON 信封 `todo.session.v1` / `todo.session-list.v1` / `todo.session-resume.v1`；validation 参数 `command|result|evidence`）、+`todo docs validate`（ERROR → exit 6）。
- `crates/todo-cli/src/hooks.rs`：托管 instructions 块增加会话工作流 3 行（begin/finish/resume/docs validate）。
- 新增 `docs/workspace-agent-integration.md`：CLI 契约表、验证规则表、CI 模板（GitHub Actions，ERROR 阻断）、两种接入方式。
- `crates/todo-cli/tests/cli.rs`：+3 集成测试。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test --workspace --locked` | ✅ 409 passed, 0 failed（含 5 个验证器单测、3 个 CLI 集成测试） |
| `make check-quick` | ✅ 绿（136s） |

### Gate 对应

- 「CI 能阻断 ERROR」：`docs_validate_blocks_on_error_and_passes_clean_projects` 实测 exit 6；CI 模板见 docs/workspace-agent-integration.md。
- 「至少两种 Agent 接入方式」：① hooks 注入（instructions 块含会话工作流，测试验证落盘）；② 纯 CLI JSON 契约（begin/finish/resume 全链路 JSON 信封测试）。

### 已知边界 / 未完成

- CI 模板为文档形式，本仓库无 GitHub Actions 环境可实测（本地 `todo docs validate` 已实测 exit 6）。
- `todo serve` HTTP 未暴露 session/docs 端点（桌面端 Tauri 命令已覆盖）。
- Phase 6（Reading Context 融合，即早前审计的方案归位）与 Phase 7（Overview 汇总面板）未开始。

## 2026-10-31 Reading Context 融合（Phase 6）

阅读库升级为上下文阅读收件箱：收藏原因/关注问题/复访条件/个人笔记 + 项目任务多对多关联 + Markdown 引用导出。X/微信/网页解析器零改动。schema 以 `ensure_columns`（PRAGMA table_info 探测 + ALTER）原地升级，旧库无损。

### 修改文件

- `crates/todo-core/src/reading.rs`：articles 加 6 列（saved_reason/focus_questions/revisit_condition/personal_notes/revisit_type/parse_status）；新表 article_project_links、article_task_links（FK 级联、幂等）；`update_context`（这些字段的**唯一写路径**）、`add_failed`（解析失败仍保存 URL，parse_status=failed，可立即编辑上下文）、`refetch`/`replace_content`（只更新来源列——结构上不可能覆盖上下文）、link/unlink、`export_reference` 引用卡片、`export_project_index` 项目索引（按已读分组）。7 个单测。
- Tauri：+8 命令（update_context/refetch/link×4/export×2）。
- 前端：`lib/reading.ts` 类型与 API+mock；新增 `components/ReadingContextPanel.tsx`（阅读器内嵌面板：四字段、关联 chips、导出剪贴板、重新解析）；`useReading` 暴露 `applyDetail`。
- E2E：reading.spec.ts +1 用例。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test -p todo-core --locked --lib` | ✅ 103 passed（含 legacy 库原地升级无损、refetch 后上下文/进度逐字段断言、失败收藏去重、关联级联清理） |
| `playwright test`（全部） | ✅ 152 passed, 16 skipped（含重解析后上下文/关联逐项断言、导出剪贴板内容断言） |
| `make check-quick` | ✅ 绿（144s） |

### Gate 对应

- 「解析失败仍能保存」：`add_failed` 落库 failed 记录 + E2E/单测覆盖 URL 保留与上下文编辑。
- 「重新解析不会覆盖个人上下文」：`replace_content` 的 UPDATE 语句不提及上下文列（结构性保证）；单测逐字段断言 + E2E 断言。
- 「不写入项目文件」（ADR-0003）：关联只存 reading 侧引用（注册项目 ID / 任务 ID），导出为剪贴板 Markdown，无任何项目文件写路径。

### 已知边界 / 未完成

- 导出为复制到剪贴板；写入项目 `docs/references/` 的文件写入流（预览+确认）延后（需 Phase 3 文档写入基建）。
- 复访条件仅存储（revisit_type），日期/任务完成触发属 Phase 6 原规范的"重新激活"，蓝图未列入必做。
- Phase 7（Overview 汇总面板与 UX 收敛）未开始。

## 2026-10-31 Overview 汇总面板（Phase 7，蓝图最后阶段）

跨项目汇总面板：每个项目的状态、里程碑、下一步/待续、阻塞、文档分类提示，一屏可答。纯只读聚合，不新增写路径。

### 修改文件

- 新增 `crates/todo-core/src/overview.rs`：`WorkspaceStore::overview()` 聚合注册表 + Profile + `.virgo/sessions/`（active→目标、completed→下一步）+ knowledge 未分类计数；缺失占位符显式区分"无"与"未记录"。4 个单测。
- Tauri：+1 命令 `overview_summary`。
- 前端：新增 `lib/overview.ts`（mock 复用 workspace/session/knowledge fixtures）与 `components/OverviewView.tsx`（汇总行、状态筛选、项目卡片）；Sidebar 增加"总览"（第一项），落点视图保持"目标"不变。
- E2E：新增 `e2e/overview.spec.ts`（2 用例：汇总行+卡片+筛选、空态指引）；reading.spec 首项断言更新为 总览→阅读。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test -p todo-core --locked --lib` | ✅ 107 passed（含 finished 会话取 Next Actions、缺失路径计数、未分类文档计数） |
| `playwright test`（全部） | ✅ 154 passed, 16 skipped |
| `make check-quick` | ✅ 绿（178s） |

### Gate 对应

- 「用户可以从汇总面板判断每个项目的状态和下一步」：卡片展示 路径状态/生命周期/会话徽章/里程碑/下一步（优先 outstanding）/阻塞/文档分类提示；E2E 断言占位符显式（"—"）而非空白。

### 已知边界 / 未完成

- 落点视图保持"目标"（改为总览会破坏既有键盘/看板交互假设，留待 UX 收敛专项）。
- 键盘导航仅沿用既有全局行为，未为总览新增快捷键；"上下文过期（stale）提示"需要 Profile 的 confirmed_at 时间策略，未实现。
- 蓝图 Phase 0–7 全部交付；Reading Context 规范（原始文档）与蓝图 Phase 6 融合完成。

## 2026-11-06 M0-A 收口与门禁恢复（2026-11-03 审计 P0-1/P0-4/P0-5）

按 `docs/audits/2026-11-03-audit.md` 的 P0 项执行收口第一阶段（M0-A）：修复完整门禁红、消除文档阶段矛盾、忽略本地目录。本轮未执行任何 git commit / push（等用户批准 M0-B 提交计划）。

### 修改文件

- `apps/desktop/e2e/mobile.spec.ts`：导航断言由固定 `toHaveCount(6)` 改为断言 `Sidebar.tsx` navItems 的 9 个标签集合与顺序（按钮有显式 `aria-label`，徽标计数不干扰可访问名），数量由集合长度派生；新增/删除视图时测试会明确指出差异而非报莫名的数字差。
- `docs/workspace-knowledge-phase0-audit.md`：结尾"Phase 0 完毕，等待批准"加删除线并附 2026-11-06 更正——Phase 1–7 已全部交付（逐阶段证据见本日志 2026-10-31 各节），消除该文档与实际实现状态的矛盾。
- `CONTEXT.md`：新增 Progress 节，使 `.virgo/project.yaml` 的 `progress: CONTEXT.md` 映射指向真实进度内容（摘要 + 指向 `TODO.md` 与本日志）。
- `.gitignore`：忽略 `/x-downloader/`（17MB）与 `/.trae-html-share-packages/`（3.9MB）本地研究/工具导出，不再污染 `git status`。

### 验证

| 门禁 | 结果 |
|---|---|
| `cargo test --workspace --locked` | ✅ 420 passed / 0 failed（退出码 0） |
| `make check`（verify.sh 全量） | ✅ 退出码 0；mock E2E **155 passed / 16 skipped**（mobile 修复后由 154 passed + 1 failed 转绿），真实后端 web E2E **15 passed**（21.2s） |
| `make check-quick` | ✅ 绿（128s，退出码 0） |
| `todo contract check --root .` | ✅ `contract ok: ./.virgo/project.yaml (guided)`（退出码 0） |
| `todo lint` | ✅ `no issues`（退出码 0） |
| `playwright test mobile.spec.ts`（单 spec 复核） | ✅ 5 passed（2.3s） |

### Gate 对应

- 「mobile.spec.ts 不再依赖过时的固定导航数量」：`expectedNavLabels` 标签集合断言 + 数量派生，9 项与 `Sidebar.tsx:27-37` 的 navItems 一致。
- 「Phase 0 审计文档与实际实现状态一致」：文末更正块指向 Phase 1–7 的交付证据。
- 「CONTEXT.md 的进度映射指向真实进度内容」：Progress 节落地，`contract check` 复验通过。
- 「.gitignore 排除指定生成目录」：两目录已从 `git status` 消失（工作区条目 49→50：−2 已忽略目录，+3 本轮修改文件）。
- 「原有用户修改全部保留」：本轮仅新增 4 处修改（上列文件），26 处既有已修改文件与 19 处既有未跟踪文件逐字节未动（`git diff` 仅含本轮 4 文件）。

### 已知边界 / 未完成

- Phase 1–7 成果仍未提交 Git（等用户批准 M0-B 提交计划后执行）；本地 `main` 仍落后 `origin/main` 1 个提交（`3613d96`，只改 `web/deploy/chart/virgo/values-prod.yaml`，与本轮全部改动无文件交集）。
- `make check-quick` 128s 仍超脚本 2 分钟目标（沿用 2026-11-03 审计 P3 项，本轮未处理）。

## 2026-11-07 M0-B 提交执行（6 个提交，工作区清零，未 push）

用户批准 M0-B 计划（`docs/audits/2026-11-06-m0b-commit-plan.html`）后逐个执行；51 个文件全部入库，`git status` 清零。**未执行 push；与 `origin/main` 的合并留待 push 授权时处理。**

### 提交序列

| # | 提交 | 内容 |
|---|---|---|
| C1 | `77cf6ab` feat(core) | workspace/profile/knowledge/session/overview 五模块 + lib/error（+3,062） |
| C2 | `f33a9ff` feat(cli) | session/docs 子命令 + agent 会话指引 + 集成测试（+399） |
| F | `f5f3ed3` fix(core) | **计划外修复提交**：reading.rs 落库（+818），见下「执行偏差」 |
| C3′ | `ccd662e` feat(desktop) | 原计划 C3+C4 合并：九视图 + 23 命令 + 阅读上下文 UI + e2e（22 文件，+2,930） |
| C4′ | `3f243f1` chore(deps) | Tauri 客户端版本固定（用户自主变更独立成提交） |
| C5′ | `93d7965` docs | 阶段文档对齐 + 验证日志 + M0-A 杂项（17 文件，+2,142） |

### 执行偏差（两点，均有代码证据）

1. **原计划 C3+C4 合并为 C3′**：预检发现 `lib.rs` 的 diff 同时包含 workspace 命令注册与 C4 的 6 个 reading 命令注册（`reading::reading_update_context` 等，diff 行 69–76）——`generate_handler!` 引用尚不存在的函数会使 C3 单独无法编译，而 C4 又依赖 C3 的 `crate::workspace`，构成循环耦合。按计划排除的 `add -p` 宏内拆行不采用，合并为一个提交；总提交数仍为 6。
2. **计划外 fix 提交 `f5f3ed3`**：C1 提交后符号核查发现其快照不可编译——C1 的 `lib.rs` 再导出 `ReadingContext/ReadingContextInput/ReadingLink`，但三个类型在未提交的 `reading.rs` 中（`cargo test` 编译的是工作区而非提交快照，属验证盲区）。因 `git reset` 属禁令需单独批准，采用修复性提交落库 `reading.rs`；**`77cf6ab` 与 `f33a9ff` 两个快照保留该编译瑕疵**，push 前如需完全可二分的历史，可将 `f5f3ed3` 折叠进 `77cf6ab`（需届时批准 rebase/reset）。

### 逐步验证

| 时点 | 命令 | 结果 |
|---|---|---|
| C1 后 | `cargo test -p todo-core --locked` | ✅ 278 passed / 0 failed（注：编译对象为工作区，快照缺陷由后继符号核查暴露） |
| C2 后 | `cargo test -p todo-cli --locked` | ✅ 103 passed / 0 failed |
| fix 后 | `git show HEAD` 符号复核 | ✅ 三个类型齐备，HEAD 起每个提交可编译 |
| C3′ 前 | `pnpm typecheck` + `pnpm build` | ✅ tsc 0 错误、vite built |
| C4′ 前 | `pnpm install --frozen-lockfile` | ✅ 锁文件一致（275ms） |
| C5′ 后 | `make check` 全量 | ✅ 退出码 0；mock E2E 155 passed、web E2E 15 passed |

### 已知边界 / 未完成

- **未 push**：本地 `main` 现领先 `origin/main` 6 个提交、落后 1 个（`3613d96`）。push 前需合并该提交（零文件交集，预期无冲突），合并与 push 均待单独授权。
- C1/C2 快照编译瑕疵（上述偏差 2）；`f5f3ed3` 提交信息中已写明折叠方案。

## 2026-11-07 M1–M5 路线图交付（代决策模式，一次性验收）

授权方式：无需询问、逐里程碑代决策并记录到 `docs/audits/2026-11-07-m1-m5-decisions.html`（18 条，每条含「如何修改」），全部完成后统一验收。验收报告：`docs/audits/2026-11-07-m1-m5-acceptance.html`。

### 交付内容与提交

| 里程碑 | 提交 | 内容 |
|---|---|---|
| M1 | `01cdbb9` feat(session) | Session–Task 关联：finish `--task` 写 `## Task Links`（Markdown 事实源），resume 解析任务当前状态（found/completed/column/body，仅根 TODO.md，缺失降级不报错）；桌面表单+状态列表；mock 同契约 |
| M2 | `fa6171a` feat(ai) + `dbf0493` fix(ai) | 审批确认对象（ai-feed-spec v2）：`action`/`params` 发布、ToDo 侧规范化 JSON SHA-256 摘要、ack 门禁（盲/错摘要 exit 1，锁内校验）、参数重发自动作废旧审批、v1 发布方与存量文件双向兼容（真实 store 实测）、桌面「确认执行」卡片 |
| M3 | `5949fd6` feat(session) | 确定性验证器：finish 自动追加 lint / reconcile 结构层 / docs validate 三行 virgo 验证（agent 行在前、来源标注「virgo 自动（确定性检查，非 agent 自报）」），失败不阻断，仍不执行项目任意测试 |
| M4 | `03950f5` feat(knowledge) | 全文搜索：schema v4 FTS5（doc_id/title/body）、CJK 字间空格短语方案（两字中文可查）、逐词引号防注入、snippet 高亮展示、桌面搜索框；前端订阅既有 watcher 事件 5s 去抖自动重建（仅扫描过才触发） |
| M5 | `81fb857` docs(project) | 投影接入决策：新建 `benchmark_projection_10k_tasks`（`#[ignore]`）实测 release 10k 任务 parse **59ms** / 投影全量重建 **28ms** / 增量更新 **132ms** → **暂不接入**（`DECISIONS.md` 决策⑥，三触发条件重开）；`todo note b6r1vy` 更新备注 |

### 逐里程碑验证

| 门禁 | 结果 |
|---|---|
| `cargo test -p todo-core --locked`（session/ai/knowledge/workspace 分模块及全量） | ✅ 全绿（全量 284 passed 起步，逐里程碑递增） |
| `cargo test -p todo-cli --locked`（全量，含 serve_ai、ai 集成） | ✅ 104 passed / 0 failed |
| `cargo test -p todo-desktop`（src-tauri 测试，ai_feed 修复后） | ✅ 含于终验 |
| `pnpm typecheck` + `pnpm build`（各里程碑） | ✅ 0 错误 |
| `playwright test workspaces.spec.ts`（M1/M4） | ✅ 7 passed |
| `playwright test ai.spec.ts`（M2，徽标计数随演示确认记录更新） | ✅ 13 passed |
| `cargo test --release --test projection -- --ignored benchmark`（M5） | ✅ 数字见上表 |
| `todo lint` / `todo contract check --root .`（M5 后） | ✅ no issues / contract ok |
| **终验 `make check`（verify.sh 全量）** | ✅ **退出码 0**：cargo 429 passed / 0 failed，mock E2E 155 passed / web E2E 15 passed |

### 执行记录

- 过程中一次 `make check` 红被如实处理：① `cargo fmt` 对 M1/M3 测试代码的格式意见；② `todo-desktop` 的 `tests/ai_feed.rs` 仍在用 M2 之前的 `AiUpsert`/`ai_ack` 旧签名（此前仅 `cargo check` 未编译该 crate 测试）；③ AI 演示确认记录使 mock 徽标 +1，`ai.spec.ts` 四处计数断言随之更新。均修复后终验全绿。
- 全程未 push；本地 `main` 现领先 `origin/main` 13 个提交、落后 1 个（`3613d96`，零文件交集）。

### 已知边界 / 未完成

- 见决策文档各条「已知边界」：M1 多来源解析（D-M1-2）、M2 DSH 桥未升级（D-M2-3）、M4 无拼音/语义搜索（D-M4-1）、M5 `b6r1vy` 复选框状态待用户裁决（D-M5-1）。
- push、历史整理（`f5f3ed3` 折叠）、CSP 收窄三项均待用户验收时单独授权（D-M0-1/2/3）。
- 执行报告：`docs/audits/2026-11-07-m0b-execution.html`。

## 2026-11-07 远端合并与 push（D-M0-2 执行）

用户授权「push 与远端合并」后执行：

1. `git fetch origin`：远端仍在 `3613d96`，本地领先 15 个提交。
2. `git merge origin/main` → 干净合并 `5b44806`（远端提交只改 `web/deploy/chart/virgo/values-prod.yaml`，与本地零文件交集，预期零冲突兑现）。
3. `make check-quick`：合并后首次以 `merge-base(HEAD, origin/main)=3613d96` 为 diff 基准，暴露 `docs/workspace-project-knowledge-spec.html` EOF 多一空行（`93d7965` 提交时即存在，此前 check-quick 的基准未覆盖该文件）→ `9022267` 修复 → **verify-quick 绿（25s）**。
4. 决策文档 D-M0-2 标记为已执行。
5. `git push origin main`：见下方结果行。

### 已知边界 / 未完成

- D-M0-1（`f5f3ed3` 折叠）按决策保留未折叠历史，已随本次 push 进入远端；如需可二分历史需在远端做强制操作，不建议。
- D-M0-3（CSP 收窄）仍挂起到发布前。

## 2026-11-11 Android APK 构建打通（移动端可行性验证）

背景：用户提出「快速保存链接 + 备注 + 多端同步」需求，移动端是其中一端；本次按决策③ P1 路线先验证 APK 产出链路（DESKTOP-MVP 未扩范围）。

1. `apps/desktop/src-tauri/src/lib.rs` 桌面专属 API 用 `#[cfg(desktop)]` 隔离（4 处）：global-shortcut 插件导入与注册（移动端为空壳 crate）、setup 内快捷键注册（移动端置说明性 `shortcut_status`）、`unminimize()` 调用、`show_capture_window`。语义不变：桌面路径逐字节等价。
2. `pnpm tauri android init` 生成 `src-tauri/gen/android`；Gradle 仓库全部换成阿里云镜像（`settings.gradle`、`build.gradle.kts`、`buildSrc/build.gradle.kts`、新建 `buildSrc/settings.gradle.kts`）——原报错为 `plugins.gradle.org` 的 `kotlin-build-statistics:2.3.21` TLS 握手被断（国内网络），镜像后配置阶段通过。
3. 验证实际执行结果：
   - `cargo check --target aarch64-linux-android`：通过（1m05s）；
   - `cargo check`（桌面目标）：通过，无回归；
   - `./gradlew help`：通过（镜像源解析 kotlin-dsl 插件成功）；
   - `pnpm tauri android build --apk --target aarch64`：**产出 `app-universal-release-unsigned.apk`**（Gradle 9.6.1 + AGP 9.3.1，警告均为 AGP 9 过时 API 提示，不影响产物）。

### 已知边界 / 未完成

- 未真机安装运行验收；release APK 未签名（装机先走 `--debug` 包或自行配 keystore）。
- 移动端 Rust host 仍直读本地路径：Android 沙盒无 `~/.todo`，数据通道待链接保存需求的 sync-server（服务端 API）落地，这正是决策③「移动端只能是同步副本消费者」的印证。
- `gen/android` 依赖本机 SDK/NDK 路径（`local.properties` 已被生成 .gitignore 忽略）；JNI 符号链接每次构建自动重建。

## 2026-11-11 Android 真机验收（启动修复后）

1. 首次真机启动闪退：logcat 实锤 `lib.rs:648` panic —— `runtime_capture_store().expect()` 在 Android 沙盒触发（`dirs::home_dir()` 返回 `None`）。
2. 修复：`runtime_capture_store` 移动端回退到可写私有目录（`$HOME`，兜底 `TMPDIR`/应用缓存目录）；`tauri.android.conf.json` 只保留 main 窗口（capture 速记窗是桌面快捷键专属，此前 Android 把它当主窗口显示了）。ai/reading/workspace/preferences 原本就走 `Option` 降级，logcat 可见优雅降级日志。
3. 真机（vivo V2425A，USB）实测：安装 → 启动无 panic（`desktop_status startup_ms=92`，shortcut_status 如实报移动端说明）→ 截屏确认主界面完整渲染（底部导航、onboarding、顶栏）。
4. 门禁插曲：verify-quick 的 `git diff --check <merge-base> HEAD` 三次报 `buildSrc/build.gradle.kts:24 blank line at EOF`——0f6bace 把带 EOF 空行的生成文件提交了；552f47a 修复后区间 diff 干净。另：AGENTS.md 的 `todo contract check` 实为 `cargo run -p todo-cli -- contract check --root .`（全局安装的 todo 二进制太旧没有该子命令）。

### 已知边界 / 未完成

- 移动端本地 inbox 落在应用缓存目录（TMPDIR 兜底），系统清缓存即丢——真数据通道待 sync-server（决策③：移动端是副本消费者）。
- reading/workspace 沙盒里不可用，阅读视图在移动端为空属预期。
- release 签名、图标（`pnpm icon` 的 android 删除段）待发布前处理。

## 2026-11-11 sync-server B1（crates/sync-server MVP）

规格：`docs/sync-server-spec.md`。任务：5uhqjl（B1）、yfj0ol（B2 部署）、u9lj4a（C 层）。

1. 新 crate `crates/sync-server`（bin `virgo-sync`）：axum 0.8 + `ReadingStore` 复用（root 可指定，解析/备注/进度零复制）。API：`POST /links`（收藏优先，stub 毫秒级返回 + 后台 refetch + SSE ping）、`GET /articles`（全量对账模型）、detail/context/progress/read/delete/refetch、`GET /stream`（SSE change 事件）、`GET /images` 静态、`GET /healthz`（免鉴权）。鉴权 Bearer token（env 注入，缺失拒启），blocking 调用走 spawn_blocking。
2. 单测 7 个全绿（鉴权 401/健康检查豁免/保存-列表-备注-删除全流程/非法 URL 422/未知 id 404/SSE 广播）。
3. 真实进程冒烟（127.0.0.1:18099）：healthz ok；无 token 401；保存 201；备注持久化验证；SSE 收到 `event: change`；后台解析实测 `example.com` → title 'Example Domain'、word_count 25（fetch→readability→落库全链路通）。
4. X 链接冒烟失败定位：测试用推文 ID 为编造（fxtwitter 对不存在推文正确返回 404），且沙盒网络不可达 `cdn.syndication.twimg.com`；解析代码为桌面端已验证原逻辑未改动，待 B2 部署海外服务器后真实推文验证。
5. `make check-quick` 绿（34s）。

### 已知边界 / 未完成

- 全量对账模型：个人库 >5k 条时需换 cursor 增量（触发条件见规格 §3）。
- token 比较非常数时间；离线写入队列未做（规格 §3/§6）。
- B2 部署（镜像/helm/Secret）待用户给部署窗口。

## 2026-11-11 sync-server B2（todo-sync 部署与真机测试）

1. Dockerfile 两处修复：src-tauri 需整目录 COPY（manifest 声明 lib path，只拷清单解析失败）；runtime 用户 `sync` 与 Debian 自带系统账号冲突改名 `virgo`。镜像 `todo-sync-api:715a8ca` 已推 TCR（构建上下文仓库根 + `.dockerignore`）。
2. 部署踩坑与结论：
   - `virgo-tcr` imagePullSecret 是 namespace 级，已复制到 `todo`；
   - 按 **OCI index digest**（buildx 默认产物）拉取在 k3 containerd 报 NotFound，按 **平台 manifest digest**（`9913426b…`）或 tag 正常——镜像 tag 钉平台 manifest digest；
   - openebs-lvm RWO 卷在 k3 有 kubelet 残留挂载（verifyMount），删 pod 等周期清理后恢复；
   - PVC 绑定 k3 节点亲和，nodeSelector 绕不开（chart 已加 `api.nodeSelector` 通道备用）。
3. 部署成功（helm revision 4，pod Running on k3）。端到端实测（集群内 Service 路径）：healthz 200；无 token 401；`POST /links` 201（stub + 备注「部署验证」）；8s 后 GitHub 链接解析完成（title 'GitHub - rust-lang/rust…'，wc=236）；真实推文 `x.com/jack/status/20` 解析成功（title 'just setting up my twttr'，wc=9，fxtwitter 200 可达）。
4. `make check-quick` 绿。

### 已知边界 / 未完成

- **外网 `https://todo-sync.apikv.com/healthz` 返回 Pangolin 的 401**（响应体 'Unauthorized'、content-type text/plain，非本服务格式）——Pangolin 资源默认开了认证，需用户在 Pangolin 控制台对该资源关闭认证（纯 API 服务，客户端只带 Bearer）。集群内路径已全部验证通过。
- `cdn.syndication.twimg.com` 集群内 SSL 握手失败（exit 35），fxtwitter 主路径可用、兜底路径不可用。
- ArgoCD Application 注册待路由全通后补（当前 helm bootstrap revision 4 手工管理）。

## 2026-11-11 sync-server 外网链路打通（503 定位与修复）

1. 用户关闭 Pangolin 资源认证后 401 变 503；逐层定位（集群内经网关 IP 直打）发现 **503 来自 Cilium 网关本身**（对照 virgo 200），与 Pangolin 无关——外网链路是 client→Pangolin(TLS)→cilium-gateway→Service。
2. 根因：`networkpolicy.yaml` 沿用 sponsor-api 图的 k8s NetworkPolicy `namespaceSelector: io.cilium/k8s=default`，但 default ns 没有该标签（该图从未上线验证过），Cilium Gateway 的流量身份是 **ingress entity**，规则什么都放不进来 → no healthy upstream。正确模式照 virgo 图改写为 `CiliumNetworkPolicy`（fromEntities: ingress/host/remote-node；egress DNS + toCIDRSet 全网段除内网——CNP 语法是 toCIDRSet 而非 ipBlock/except）。
3. 修复后全绿实测（外网 https://todo-sync.apikv.com）：healthz `ok`；无 token 401；带 token 保存 201；列表返回已解析文章（新增 axum 仓库链接 wc=581）；CNP egress 下 fxtwitter 仍 200。

## 2026-11-11 sync-web C1（网页端小前端 MVP + 服务器静态托管）

1. `apps/sync-web`（React 19 + Vite 8，pnpm workspace 成员）：Token 配置（localStorage）、快速保存（URL+备注，收藏优先语义）、列表（搜索标题/链接/摘要/站点 + 全部/未读/已读筛选）、阅读详情（正文渲染/备注编辑失焦保存/标记已读/重新解析/删除/打开原文）、SSE 订阅（fetch 流解析——EventSource 无法带 Authorization 头，断线 3s 重连）。构建产物 228KB JS（gzip 72KB）。
2. sync-server 增加 `VIRGO_SYNC_WEB_DIR` 静态托管：API 路由继续走 token 门禁，静态资源与 SPA fallback 免鉴权（页面本身不含数据）。坑：`ServeDir::not_found_service` 对 `/anything` 不生效（404 直通），改用 `ServeDir::fallback(ServeFile(index))` 后 SPA fallback 正常。
3. 单测 8 个全绿（新增：静态页免鉴权 + SPA fallback + API 仍 401）；本地真实进程冒烟：`/` 出 HTML、assets 200、API 401。`make check-quick` 绿。
4. 镜像 Dockerfile 增加 node:26-alpine 阶段（pnpm 过滤安装 + 构建），产物入 `/app/web` 并默认启用 `VIRGO_SYNC_WEB_DIR`。

## 2026-11-11 sync-web C1 部署验收（外网全通）

1. 镜像重建（Node 26 无 corepack，Dockerfile 改 `npm i -g pnpm@12.15.0`）。
2. 部署插曲两件：① digest 拉取再次 NotFound（TCR 行为不稳定，此前同方式成功过）——**降级为按 tag 钉版本**，digest 钉版待 CI 阶段重验；② `virgo-tcr` imagePullSecret 在 todo ns 被回收——根因：virgo 的该 Secret 由 ESO 管理（ownerRef 指向 ExternalSecret），手工复制把 ownerRef 一起带走，指向 todo ns 不存在的 ExternalSecret 被 GC 清理。正确做法：照 virgo 建 ExternalSecret `virgo-tcr`（ClusterSecretStore openbao），Synced True。
3. 外网最终验收全绿：healthz `ok`；`/` 返回 Virgo Sync 页面；SPA fallback `/anything` 200；API 无 token 401；带 token 保存 201；tauri 仓库文章解析 521 词（首次瞬时失败，`refetch` 恢复——失败→重解路径如设计工作）。

### 已知边界 / 未完成

- 镜像版本钉 tag 不钉 digest（TCR digest 解析在 k3 上不稳定），CI 化时重验。
- C2（桌面双向对账）未开始：dj9w2g。

## 2026-11-11 desktop-sync C2（桌面阅读库双向对账）

1. `apps/desktop/src-tauri/src/sync.rs`：`sync::run(store, base, token)`——URL 为唯一键的全量对账。上行：本地有/服务器无 → `POST /links`（stub+context，服务器后台解析）；下行：服务器有/本地无 → `GET detail` → `add_failed`+`update_context`+本地 `refetch`（每轮预算 10，超出留 stub 下轮续）；重试：本地 wc=0 的 stub 在预算内继续 `refetch`。已有条目的备注/进度互不覆盖（v1 冲突策略：随创建走，之后各自独立）。
2. Tauri 命令 `reading_sync_now`（spawn_blocking）；前端 ReadingView 加「同步」按钮 + 配置面板（base/token 存 localStorage，键与 sync-web 一致）；浏览器 mock 构建下按钮不渲染（E2E 不受影响）。
3. 集成测试 `tests/sync.rs`：起真实 `virgo-sync` 子进程（按 workspace target 定位，缺失时兜底构建）做双向往返——上行/下行/备注随行/二次幂等全部断言通过。
4. `make check-quick` 绿。

## 2026-11-11 Android 分享接收（D 层 v1）

1. 新增 `ShareReceiverActivity`：注册 ACTION_SEND text/plain；从分享文本提取第一个 http(s) 链接，直接 `POST {base}/links`（不进 WebView 主界面）；token 存 SharedPreferences（首次分享出极简表单填一次，默认服务器 todo-sync.apikv.com）；成功/失败 Toast 并退出。
2. `--debug --target aarch64` APK 构建通过（含新 activity）。真机验收待设备连接（本轮手机未连接）——验收步骤：安装 → 模拟 `am start -a android.intent.action.SEND --es android.intent.extra.TEXT "<url>" -n com.sumery.virgo/.ShareReceiverActivity` → 首次填 token → 服务器列表出现该 URL。

## 2026-11-11 Android 分享接收真机验收（51swhk，通过）

1. 设备：vivo V2425A（序列号 `10AEB72BCN000EJ`，Android 17）。覆盖安装 04:17 构建的 universal debug APK；`aapt2 dump xmltree` 确认清单含 `com.sumery.virgo.ShareReceiverActivity` 且 `exported=true`。
2. 首次分享：`am start -n com.sumery.virgo/.ShareReceiverActivity -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT "<url>"` 后出现极简表单（服务器默认 `https://todo-sync.apikv.com` + Token 输入 + 保存按钮），首次配置路径成立。
3. 填 token 的坑：`adb shell input text` 会把 hex 打进 vivo 中文输入法的候选流程，实际落成中文字符；改用 `run-as` 写入 `shared_prefs/virgo-sync.xml`（键 `base`/`token`，与表单同源）绕过 IME。
4. 验收结果：分享 `https://example.com/virgo-android-acceptance-20261111` 后 Activity 自动关闭回桌面，`ShareReceiver` 无 W/E 日志；`GET /articles` 条目数 4 → 5，新增记录的 url/title 与预期一致（stub 先回、后台解析），证明真机 → 公网 → 服务器写入链路通。
5. 去重路径顺带验证：`https://github.com/rust-lang/rust` 已在库中，分享后未新增重复条目。
6. 遗留：首次表单需手工输入 64 位 hex token，体验差；后续可考虑粘贴框或二维码导入，不在本卡范围。

## 2026-11-11 移动端底部导航 M1（c947n8）

1. 新增 `MobileTabBar`：窄屏（≤719px）专用底栏，4 个可自定义视图（目标 / 阅读 / 随记 / 总览）+ 最右固定「我的」；断点内 `.sidebar { display: none }`，桌面断点外组件默认 `display: none`，侧栏结构与行为不变。
2. 「我的」打开现有 SettingsDialog，并新增「更多视图」分区（仅窄屏可见）：列出未入栏的 5 个视图，保证任何视图可达。该分区属于 M4 的「完整入口」，但 M1 若不提前落地，工作空间 / 象限 / AI / 扫描与历史 / 规范 会在移动端变为不可达。
3. 测试：`mobile.spec` 重写为断言 5 个槽位与顺序、按钮高度 ≥44px、底栏贴底、`.sidebar` 隐藏、经「我的」进入工作空间；`ai.spec` 的 640px 场景改走「我的」→ AI。identity 8 项通过；全量 E2E 154 通过（16 skipped，1 项 AI 窄窗用例修复后通过）。
4. `make check-quick` 绿。

## 2026-11-11 移动端底部导航 M2（c947n8）

1. 偏好（localStorage `todo.app-settings.v1`）新增 device-local 字段 `mobileTabBar: { order, version: 1 }`，默认 `['goal','reading','capture','overview']`，与 M1 观感一致；不进 sync-server（决策③：移动端是副本消费者）。
2. 规范化：未知 id 静默丢弃、重复去重、最多 6 项；不足 2 项回退默认 4 项，不弹恢复提示。首次订阅时 `repairStoredSettings` 把规范化结果回写存储（幂等，只跑一次）。
3. 视图 id 的唯一事实源移到 `lib/views.ts`（`MAIN_VIEW_IDS` / `isMainView`），`Sidebar` 重新导出 `MainView`，偏好层不再依赖 React 组件。
4. 底栏列数改由 `--mobile-tab-count` 驱动；「更多视图」列表随偏好变化，只列未入栏视图。
5. E2E 新增 2 条：脏数据（未知 id / 重复 / 超 6 项）渲染 6 项并回写；仅 1 项时回退默认 4 项。移动端 7 项通过，全量 157 passed（16 skipped），`make check-quick` 绿。

## 2026-11-11 移动端底部导航 M3（c947n8）

1. 编辑入口两处：底栏非固定项长按 400ms（长按后的 click 被抑制，不会误切视图），或「我的」→ 设置 → 底部导航栏。
2. 编辑器 `MobileTabBarEditor`：上半区当前栏预览（长按 300ms 拖动重排、− 移除），下半区未入栏视图池（＋ 加入）；每次操作即写偏好，无保存按钮。
3. 拖拽走 Pointer Events（Android WebView 的 HTML5 DnD 不可用）：拖动开始时快照槽位坐标做命中判定，避免 chip 换位后命中漂移导致来回抖动；换位用 FLIP（Web Animations API）补间；拖动期间 `body.is-tab-dragging` 锁定滚动与选择。
4. 数量约束：2~6；到下限时 − 禁用并提示「至少保留 2 个视图」，到上限时 ＋ 禁用并提示「最多 6 个视图，其余收纳在『我的』」。
5. 长按入口打开设置时自动滚到「底部导航栏」分区（`initialSection`）。
6. E2E 新增 3 条：长按开编辑器且不切视图；增删到 6 / 2 的 clamp 与按钮禁用；拖拽换位后偏好落盘。移动端 10 项通过，全量 160 passed（16 skipped），`make check-quick` 绿。

## 2026-11-11 移动端底部导航 M4（c947n8，真机部分待补）

1. 「更多视图」分区已在 M1 提前落地，M2 起随偏好动态过滤，只列未入栏视图。
2. 角标：`MobileTabBar` 接收与侧栏一致的计数（阅读 / 目标 / 随记 / 象限 / AI），只有对应视图入栏时才渲染；「我的」固定槽永不显示角标。
3. E2E 新增：AI 入栏后出现数字角标、移除后角标随视图一起消失。移动端 11 项通过，全量 161 passed（16 skipped）。
4. `make check-quick` 绿；`pnpm tauri android build --apk --debug --target aarch64` 构建通过（486MB）。
5. 真机项见下一条记录。设备在首次构建后断开，重连后补测完成。

## 2026-11-11 移动端底部导航 M4 真机验收（c947n8，通过）

1. 设备：vivo V2425A（序列号 `10AEB72BCN000EJ`，Android 17）。覆盖安装 universal debug APK 后通过 `adb forward tcp:9222 localabstract:webview_devtools_remote_<pid>` 接 CDP，用 Playwright `connectOverCDP` 驱动真实 WebView（含 `Input.dispatchTouchEvent` 触摸事件），截图用 `adb exec-out screencap`。
2. 默认五槽：目标 / 阅读 / 随记 / 总览 / 我的，`grid-template-columns` 为 `45px ×4 56px`；角标在无计数时不渲染。
3. 加到上限：编辑器逐项「＋」到 6 个视图后底栏 7 槽（`45px ×6 56px`），视图池 3 个按钮全部禁用，提示「最多 6 个视图，其余收纳在『我的』」；「更多视图」同步只剩 AI / 扫描与历史 / 规范。
4. 首次真机截图发现并修复：6 槽时 10.5px 标签在 45px 列宽内折成两行（「工作空间」），把底栏撑高。改为标签 `white-space: nowrap` + 省略号，并按 `data-count` 把 5 / 6 槽字号降到 10 / 9px；重建安装后 6 槽标签单行、底栏高度与 4 槽一致。
5. 减到下限：逐项「−」到 2 个视图后底栏 3 槽（`141px ×2 56px`），两个移除按钮禁用，提示「至少保留 2 个视图」，池中 7 个视图可加入。
6. 触摸拖拽：CDP `touchStart` → 450ms → 8 次 `touchMove` → `touchEnd`，把「目标」从第 1 槽拖到第 4 槽。拖动期间 `body.is-tab-dragging` 为真，`window.scrollY` 与 `.settings-body.scrollTop` 全程 0（Android WebView 内拖拽不带动页面滚动），松手后偏好落盘为 `["reading","overview","workspaces","goal"]`，底栏顺序与之一致。
7. 长按入口：底栏「目标」按住 600ms 后设置打开并停在「底部导航栏」分区，当前视图未被切换（仍是 AI）。
8. 全部 9 个视图可达：「我的」→「更多视图」列出未入栏的 5 个视图，点 AI 后设置关闭、AI 视图渲染。
9. 观察（不阻塞）：AI 视图在未选项目时顶部显示红色「AI 会话存储不可用：无法确定主目录」，是既有行为，与本次改动无关。
10. 收尾：验收后把设备偏好复位为默认 4 视图，便于人工复看。

## 2026-11-11 todo-sync 纳入 ArgoCD + 桌面自动对账（通过）

### ArgoCD（集群实测）

1. 新增 `deploy/argocd/application-todo-sync.yaml`（Application `todo-sync-prod`，project `virgo`，路径 `apps/sync-server/deploy/chart/todo-sync`，目标 `todo` ns），`virgo` AppProject 放开 `todo` 命名空间与 PersistentVolumeClaim / NetworkPolicy 两类资源。
2. `values-prod.yaml` 的 `api.image.tag` 先钉到当时在跑的 `6cd8c5c@sha256:6e6566…`，避免纳管瞬间换镜像。
3. `make sync-argo-apply` 后：`Synced Healthy`，纳管 7 个资源（Deployment / Service / PVC / 2×HTTPRoute / CiliumNetworkPolicy），PVC `todo-sync-data` 保留、数据未动。
4. 纳管的首次同步触发了一次 rev 7→8 滚动（chart 渲染与 helm 手工部署的注解有差），镜像 digest 不变；`kubectl rollout status` 通过，单副本先杀后起（RWO）。
5. 服务实测：`/healthz` 200；`Authorization: Bearer` 后 `/articles` 200；`/stream` 200 长连接；无 token 的 `/stream` 401。

### 桌面自动对账

6. 新增 `apps/desktop/src-tauri/src/sync_watch.rs`：常驻线程保持 `/stream`，连上先全量对账（补推离线期间写入），之后每个 `data:` 事件触发一次；1s 内事件合并；断线 5s→10s→20s→40s→60s 退避。命令 `reading_sync_watch_start/stop/status`，事件 `reading://link` `reading://sync-start` `reading://synced` `reading://sync-error`。
7. 前端 `lib/readingSync.ts` + `ReadingView`：有配置时 App 启动即拉起常驻连接，面板显示「自动同步已连接 / 离线，Ns 后重试」，保留「立即对账」与「断开自动同步」。
8. 单元测试：`backoff_doubles_until_the_cap`、`only_sse_data_lines_trigger_a_sync` 通过；`cargo test -p todo-desktop` 全绿。
9. 门禁：`make check-quick` 绿（rust fmt+clippy+test / web build+静态站）。
10. 未在本次自动化的部分：桌面 GUI 内实际观察到「服务器变更 → 列表自动刷新」需要 App 运行，留作人工验收第 3 条。

## 2026-11-11 移动端阅读库默认目录 + 阅读视图窄屏布局（通过）

1. **默认目录**：Android 沙箱没有 `HOME`，`dirs::home_dir()` 返回 None，阅读视图此前直接报「阅读库不可用：无法确定用户主目录」。`runtime_reading_store()` 现在在移动端回退到应用私有 `files/.todo/reading`（`TMPDIR` 指向 cache，优先用其同级的 `files/`，避免被系统清缓存清掉）。
2. **保存失败的第二个根因**：reqwest 0.13 的 `rustls` 特性固定使用 rustls-platform-verifier，Android 端缺配套 Kotlin 组件，首次 HTTPS 请求会在后台线程 panic（界面显示「抓取任务中断：task N panicked … event loop thread panicked」）。新增 `todo_core::http_client_builder()`：Android 用随包 webpki 公共根证书，桌面继续走系统根证书；reading / llm / sync / sync-watch 四处客户端统一改走它。
3. **真机复测**（V2425A，360×800 视口，覆盖安装 debug APK）：打开阅读视图不再报错；不选项目、不选目录直接粘贴 `https://example.com` 保存成功，列表出现「Example Domain」，计数 `1 篇文章`，底栏阅读角标同步为 1。
4. **错误提示布局**：原来借用了 `.ai-notice`（三栏网格：图标 / 文本 / 操作），单段文字被挤进 18px 首列，出现一字一行的竖排。改用 `.reading-notice` 单行样式，窄屏左右留 18px。
5. **同步面板溢出**：≤760px 时三个动作按钮改成等宽一行（`repeat(3, minmax(0,1fr))`），不再把最右侧「同步」挤出屏幕；同步面板从「钉在按钮右侧」改为挂到输入框下方（`left:6px; width:min(340px, 100vw-36px)`）。实测面板 x=24.9、右缘 348.8（视口 360），左右均无溢出，且不再遮挡「同步」按钮。
6. 门禁：`make check-quick` 绿；`playwright test e2e/reading.spec.ts e2e/mobile.spec.ts` 20 passed。

## 2026-11-11 阅读：秒回入列 + 后台解析状态 + 剪贴板导入（通过）

1. 添加改走 `reading_quick_add`：链接以 `pending` 入列（标题先取域名），正文由后台线程抓取（并发上限 3），完成后经 `reading://parsed` 回传 `ok` / `failed`；失败保留链接并给「重试解析」，App 重启后由 `reading_resume_pending` 续跑，`pending` 不会永久卡住。
2. 前端：点「添加」后输入框立即清空、按钮恢复可用，可以连续添加；卡片显示「解析中…（呼吸点）」或「解析失败」，「解析中/失败」的行不能进阅读器；批量导入改为一次入队后关闭面板，不再逐条等待。
3. 真机（V2425A，360×800）：三连加每次输入框都立即清空；新链接 5 秒内保持 `pending`（GitHub 页面较重），最终抓取超时转 `failed`，卡片状态与「重试解析」正确；失败的示例链接同样留在列表里。
4. 剪贴板：新增 `reading_clipboard_text`（`tauri-plugin-clipboard-manager`，Rust 侧读取，Android 前台可读）。进入阅读视图时若有 http(s) 链接：1 条提示「剪贴板里有链接 example.com，要导入吗？」，多条提示「剪贴板里有 2 条链接，要全部导入吗？」，提供「导入 / 批量导入」与「忽略」。
5. 去重：按整段剪贴板文本算指纹写入 localStorage；实测导入后切到目标再回阅读，提示不再出现，新复制一段才会再问。
6. 门禁：`make check-quick` 绿；reading + mobile E2E 20 passed。

## 2026-11-11 阅读：多链接粘贴与无正文文章（通过）

1. **现象**：用户把三条微信链接一次性粘进单行输入框后点「添加」，三条里只有一条成功，另两条一直「解析失败」且重试无效。
2. **根因**：`<input type="text">` 会把多行粘贴里的换行折成空格，`normalizeInputUrl` 用 `new URL()` 把空格编码进路径，落库成 `…/Lc1qmdP9PdjkH-YIVYM98g%20https://` 这样的畸形地址；微信对它的响应是「参数错误」壳，所以怎么重试都不会成功。设备数据库里能直接看到这条 URL。
3. **修复**：单链接输入框先跑 `extractBatchUrls`——命中 ≥2 条就逐条入队（等价批量导入），不再拼成一条；`normalizeInputUrl` 与 Rust `normalize_url` 都拒绝含空格或路径里再出现 scheme 的值，避免脏链接进库。
4. **无正文文章**：微信视频类文章（如「办税小知识…」）只有 `og:title` / `og:description`，Readability 与 `#js_content` 兜底都拿不到正文，之前直接判失败。现在只要有 `og:title` 就按「仅链接」收藏：标题/摘要取 meta，正文位置放一句说明，状态为 `ok`；没有 `og:title` 的 404 页仍然判失败。
5. **微信请求头**：`mp.weixin.qq.com` 的正文请求改用微信内置浏览器 UA + `Referer: https://mp.weixin.qq.com/`，降低「参数错误」壳出现的概率（本次设备上的真实失败是上面的畸形 URL，不是风控）。
6. **失败原因可查**：新增 `parse_error` 列并显示在卡片上（过长省略，title 里有全文），`mark_failed` 同时把原因落库，logcat 也有 `reading parse failed: <id>: <reason>`。
7. **真机复测**（V2425A）：三条微信链接现在都是 `ok`（马斯克/南宁日报/办税小知识）；一次粘贴三条会拆成三条入列、输入框清空；用户库里的失败测试链接已清理。
8. 门禁：`make check-quick` 绿；`playwright test e2e/reading.spec.ts` 10 passed（新增「多链接一次粘贴」用例）。

## 2026-11-11 同步 v2：复用服务器正文 + 解析退避 + 进度/取消（通过）

1. **现象**：一次无变更的同步在手机上要 60.5–66.9s；PC 显示 23 条、移动端显示 16 条。前者是同步把「解析」也带上了：每轮对 `word_count == 0` 的失败条目重新抓整页（单请求 30s 超时、图片最多 60 张、串行）；后者是后台对账拉到的新条目没有刷新列表，不是上传不完整。
2. **下行改造（A）**：`sync.rs` 不再调用 `store.refetch`。对「本地没有」或「本地空壳且服务器已有正文」的条目，`GET /articles/{id}` 取回服务器已解析的 `content_html`，由 `ReadingStore::save_pulled` 直接落库；图片从 `GET /images/<id>/<file>` 以 6 路并发复制到本地，失败的引用保留为服务器绝对 URL（在线可看，不会出现碎图）。服务器 id 作为本地 id，图片目录与正文引用天然一致。
3. **退避改造（B）**：新增 `parse_attempts` / `parse_retry_at`。失败后 1 分钟、5 分钟各重试一次，第 3 次失败即终态；`reading_resume_pending` 只补跑到期的行（每次最多 3 条），同步路径完全不触发解析。手动「重试解析」把计数清零。
4. **进度与取消（C）**：`run_with_progress` 在阶段切换与每篇下行前回调，经 `reading://sync-progress` 显示「正在取 3/5：标题」；面板忙时出现「取消」，`reading_sync_cancel` 在当前这一篇结束后停下并保留已完成条目。同步加进程内单实例闸门，SSE 与手动对账不会并发。
5. **实测**（真实服务器 `todo-sync.apikv.com`，空目录，23 条 / 79 张图）：首次下行 `11.7s`；紧接着无变更再跑 `168ms`，`pulled=0 pushed=0 errors=[]`。旧实现同一场景空转 60–67s。
6. **单测**：`pulled_articles_reuse_the_server_body_without_refetching`、`a_bodyless_pull_is_filled_in_when_the_server_finishes`、`failed_parses_back_off_and_stop_after_the_cap`、`pulled_images_are_copied_from_the_sync_server`、`pulled_images_fall_back_to_the_server_url_when_the_copy_fails`、`a_second_sync_is_skipped_while_one_is_running` 全绿；`cargo test -p todo-core --lib reading` 32 passed。
7. **门禁**：`cargo check -p todo-desktop`、`tsc --noEmit` 通过。

## 2026-11-12 同步 v2 优化：下行详情 4 路并发（通过）

1. **背景**：交接文档（docs/handoff-2026-11-11-sync-v2.md §9.3）列出的可选优化——冷同步 11.7s 的大头是逐篇串行等详情请求的网络往返。
2. **改动**：`sync.rs` 下行循环改为 `MAX_PULL_WORKERS = 4` 的 worker 池（`AtomicUsize` 取号 + `thread::scope`，与 todo-core 图片复制池同一模式）；`run_with_progress` 增加 `F: Sync` 约束，进度回调可能从多个 worker 触发，`done` 为已完成数。取消语义不变：worker 每篇前检查 `CANCEL`，停止时置 `report.cancelled`。入库由 SQLite WAL + busy_timeout(5s) 兜底串行化，无需应用层写锁。
3. **实测**（真实服务器，23 条 / 79 张图）：首次下行 11.7s → **9.15s**（`pulled=23 pushed=0 errors=[]`）；无变更热同步秒级内（本轮复测 1.88s，受网络波动影响，热路径代码未变）。提升幅度有限的原因：图片复制仍在 `save_pulled` 内逐篇 6 路执行，且 23 篇基数小。
4. **单测**：新增 `concurrent_pull_fetches_each_detail_exactly_once`（本地 mock HTTP 服务器，6 篇并发下拉，断言每篇详情拉且只拉一次、第二轮零请求、落库 6 行均带正文）；`cargo test -p todo-desktop --lib` 16 passed。
5. **门禁**：`cargo fmt` / `cargo clippy --all-targets` 干净。


## 2026-11-21 Android 打包体积排查（通过）

1. **现象**：M1 收件箱批次的 debug APK 达 218M（上次 113M）。逐层拆解（unzip + Python 解析 local headers）：**无 node_modules / 无 sourcemap / 无前端垃圾**——Tauri 2 mobile 把 dist 嵌入 .so。
2. **构成**：`libtodo_desktop_lib.so` 105.3MiB（Rust debug 全量 DWARF 符号 + 嵌入前端，Stored 不压缩）+ debug 多 dex（9.8M + 3.9M，未 minify）+ **~105.4MiB 纯零填充**（gradle debug 打包管线对巨型 Stored so 的异常填充，内嵌上一次构建的 dex 残影）——填充随 so 增大等比膨胀，是 113M→218M 翻倍的直接原因。release .so 仅 17.3MiB（stripped）。
3. **解法**：release unsigned APK（19.8M）用 debug keystore 签名后真机可装：`apksigner sign --ks ~/.android/debug.keystore --ks-pass pass:android --ks-key-alias androiddebugkey --out app-universal-release-signed.apk`，verify 通过。产物 `.../apk/universal/release/app-universal-release-signed.apk`（19M）。
4. **环境备注**：构建必须显式导出 `.zshrc` 的 ANDROID_HOME（$HOME/android/sdk）/ NDK_HOME（ndk/30.0.16138531）/ JAVA_HOME（Studio JBR）；`rustup target add aarch64-linux-android` 本机曾缺失已补。
## 2026-11-12 同步测试脏数据清理（通过）

1. **背景**：删除无墓碑（交接文档 §8.1），全量对账只做有无对比——持有行会把行推回服务器，无行会从服务器拉回。所以顺序必须是：停所有同步源 → 删设备本地 → 删服务器。
2. **执行顺序**：① PC 端 `tauri dev` 停止（用户确认已退，实际进程残留，已 kill；SSE 对账活跃时会把服务器删掉的行推回去）；② 手机 `adb shell pm clear com.sumery.virgo` 清数据（手机立即退出持有方）；③ 服务器 `DELETE /articles/{id}` ×9 全部 204（交接文档 §9.1 清单 8 条 + `x.com/jack/status/20` 经用户确认一并删）；④ PC 本地 sqlite 删对应 9 行 + `images/<id>` 目录；⑤ 重新构建 debug APK（含同步 v2 + 详情并发）并 `adb install -r` 装回手机（vivo 需手机屏幕确认 USB 安装，首次被拒、用户确认后成功）。
3. **复验**：`GET /articles` 剩 14 条且无脏数据残留；PC 本地 14 行（0 空壳 / 0 失败）；服务器与 PC 的 URL 集合 diff 为空。手机装好后未打开，首次打开将拉到同一 14 条。
4. **构建备注**：`pnpm tauri android build` 需要 `.zshrc` 里的 `ANDROID_HOME=$HOME/android/sdk`、`NDK_HOME`（ndk/30.0.16138531）与 `JAVA_HOME`（Android Studio JBR）；裸跑会报 "Skipping Android Studio command line tools installation" 且管道会让 exit code 假绿。
5. **待办**：用户打开手机 App 首次同步（应拉 14 条）并复验进度/取消/热同步（TODO 0x16fl）；重启 `tauri dev` 后 PC 同步应零变更。

## 2026-11-12 同步 v2 三端闭环复验（通过）

1. 用户执行人工步骤后取证：手机（新 debug APK，已 pm clear）首次同步拉 14 条并显示进度；PC 重启 `tauri dev` 后热同步零变更。
2. 三端一致性：服务器 14 条、PC 14 行（0 空壳 / 0 失败）、手机 14 行，三端 URL 集合 diff 为空（`adb exec-out run-as com.sumery.virgo cat files/.todo/reading/reading.sqlite` 提取手机库比对）。
3. 手机 3 条 `failed` 与服务器 3 条 `word_count=0` 的文章一一对应（`learnharness.git`、`diagram-design`、微信 `XDF7S4hJPJMM3Y37wVtRig`），错误信息「服务器还没有解析出正文」，即 `save_pulled` 第 4 分支按设计转本机退避解析，非同步缺陷；PC 本地对这 3 条已有真实正文。
4. TODO 0x16fl 关闭；「取消」按钮本轮未单独重复验证（v2 验收已覆盖）。收尾记录见 docs/handoff-2026-11-12-sync-closeout.md。

## 2026-11-12 CI rust-check 修复（通过）

1. **根因**：`cargo clippy --workspace` 编译 Tauri 2 桌面端时，ubuntu-latest 缺 GTK/WebKit 系统库，`glib-sys` pkg-config 找不到 `glib-2.0`（exit 101），连续多日失败；fmt 之后的 test/contract check 从未在 CI 真正执行过。
2. **修复**：`.github/workflows/rust-check.yml` 在 cargo 步骤前安装 Tauri 2 Linux 依赖（libglib2.0/libgtk-3/libwebkit2gtk-4.1/libsoup-3.0/libjavascriptcoregtk-4.1/librsvg2/libayatana-appindicator3-dev），并对 apt 加 3 次重试 + 300s 超时（首次安装步曾因 runner DNS 抖动挂起 1h14m）。
3. **复验**：run 43064834592 中 Install deps/fmt/clippy 首次全绿；test 步暴露 `session::tests::interrupt_unblocks_new_session` 撞名——`session.rs` 的 id 取毫秒时间戳，CI 上同一毫秒内两次 `begin_active` 生成相同 `file_name`。已在测试的两次 begin 之间加 2ms sleep（不动 id 生成逻辑，避免牵连 registry/spec）。本地 `cargo test -p todo-core --lib session::tests` 13 通过，`cargo fmt --check` 绿。
4. **遗留**：run 43064834592 的 test 步仅此一个失败；修复推送后需确认 CI 全绿（含首次执行的 test/contract check 步）。
5. **补充（run 43067304273）**：test 步再暴露 `desktop_git_scaling::snapshot_skips_the_history_read_when_no_task_needs_an_introduction` 竞态——该测试的 fixture `git` 调用在拿 `path_lock` 之前执行，而 `GitSpy::record` 会临时改进程全局 `PATH` 指向 shim 目录并在结束时删除，CI 并行下撞上悬空 shim（`/bin/sh: cannot open /tmp/.../bin/git`）。修复：fixture 段包进持锁块（install 前释放，避免重入死锁）。本地该测试文件 5 连跑全绿，fmt 绿。

## 2026-11-12 支付宝切生产（通过，3nd6da）

1. **前置核实（文档过期三处）**：TODO 笔记说「切网关」，实际集群里 sponsor-api 从未部署过——是首次 bootstrap；values-prod 注释提到的 `make sponsor-image-push` 目标不存在；CI 回写镜像 tag 未实现（仍是手工）。OpenBao `k8s/hosting/virgo` 里也没有支付宝凭据（10-30 笔记「用户完成」与现实不符，只有 tcr-dockerconfigjson）。
2. **凭据入库**：用户提供 .env（appId 2021 开头正式应用 ✓、PID 2088 开头 16 位 ✓）；应用私钥为 PKCS#8，按 alipay-sdk v4 默认 PKCS#1 转换（node crypto），并校验「私钥推导公钥 == 应用公钥」配对一致后，经 port-forward + ESO token 只读检查 + 用户 root token 写入合并（保留 tcr-dockerconfigjson）。
3. **镜像与部署**：`make sponsor-image`（注意 `| tail` 管道会吞 exit code 且 docker tag 不允许带 digest——回写 tag 用 `<sha>@sha256:<digest>` 但构建 tag 必须是裸 sha）；helm 直装（绕过 sponsor-k8s-deploy 的镜像重建依赖）+ `sponsor-argo-apply`（ArgoCD sponsor-api-prod Synced Healthy）。
4. **公网入口排查**：Pod 内健康但公网 404 → Pangolin 无该域名路由（用户面板补配，同 virgo 模式）；补配后 503 connection timeout → 根因是 sponsor 图用 k8s NetworkPolicy 的 namespaceSelector 匹配不到 Cilium Gateway 的 ingress entity（todo-sync 图注释早有案底但 sponsor 未修），改写为 CiliumNetworkPolicy `fromEntities: ingress/host/remote-node`（commit f78d5f3）后公网 `healthz 200, sandbox:false`。
5. **¥1 真实支付**：`POST /api/sponsor/pay {amount:1}` → 生产收银台（app_id 2021007114640024）→ 用户支付成功回跳 thanks 页 → 异步通知验签通过、金额比对一致（amount_cents=100）、trade_no=2026111222001483611407952865 回填、订单 paid（SPN20261111181946ac7f91a4a6）。退款无 API 实现（产品决策），测试款由商家平台手动退。
6. **官网切换**：site.mjs `sponsor.api` 指向 `https://sponsor-api.apikv.com`（commit 1509092），Deploy site 工作流三端发布（CF Pages / EdgeOne / k8s 镜像 + ArgoCD）。
7. **遗留**：.env（原始 PKCS#8 凭据）在仓库根目录被 gitignore 覆盖，建议上线稳定后删除；`make sponsor-k8s-deploy` 的 digest-tag 与镜像依赖问题未修（bootstrap 后日常走 Git 回写，不受影响）。

## 2026-11-12 onboarding 首次运行引导（自动门禁通过，人工验收待办）

1. **背景**：按 2026-11-12 拍板结论（`DECISIONS.md` 决策⑤、`docs/onboarding-spec.md` §7）实施：默认不打扰、无开机向导；设置里放「引导向导」按钮；首个价值证明主推 `todo scan`；对账揭示延迟到首条 finding；完成 3 个任务后一次性提示 agent 接入。
2. **CLI（已完成并人工验收）**：`todo init` 成功后的人类可读输出追加「下一步」（`todo scan` 排第二位），空清单 `todo list` 打印同一段提示；`--json` envelope 不变；重复 init 的错误文案改为指向 `todo init --adopt`（接管现有清单并补齐稳定 ID，会先建还原点）。
3. **桌面端**：新增 `create_todo_md` 命令与 `chooseAndCreateProject`（目录对话框标题明示将写入 TODO.md，已存在则报错引导 `--adopt`；模板与 CLI 逐字一致，本轮用脚本比对确认字节相同）；`useDesktop.createProject` 照 `chooseProject` 的 contextSequence / snapshotEpoch / withBusy 三件套实现，失败留在 no-project 态由 banner 说明；`EmptyState` 增加「还没有 TODO.md？」展开说明与显式创建按钮；`GoalView` 无任务空态的主行动改为「扫描这个仓库」，今日筛选空文案改为提示加截止日期。
4. **向导与一次性提示**：新增 `OnboardingWizard`（5 步：本地优先 / 项目 / 扫描 / agent 接入 / 对账；「第 n 步，共 5 步」、上一步 / 下一步 / 跳过，默认不启用、无持久化，只从设置打开）；`SettingsDialog` 顶部加「首次使用？」入口；`ContractView` 在 findings ≥1 且已完成 ≥1 任务时显示一次「只报告，不改写」说明；`CommandBar` 下方在完成 ≥3 任务时显示一次 agent 接入提示（只展示 `todo hooks install`，不展示 `todo hooks preview` 输出）。两个一次性旗标存 localStorage（`todo.onboarding.reconcile-revealed.v1`、`todo.onboarding.agent-hint.v1`），不写入用户仓库。
5. **顺带修正**：WIP 里 `project-empty__guide`、`view-empty__actions` 缺样式，已补齐；`.view-empty > p:last-child` 改为 `:last-of-type`，避免新的动作区把空态段落挤出样式命中。
6. **门禁（自动）**：`cargo check -p todo-desktop` 绿；`pnpm --filter @todo/desktop exec tsc --noEmit` 绿；`make check-quick` 绿（rust fmt + clippy + workspace test + contract check，web desktop build + 静态站点，245s）。未覆盖人工交互。
7. **待人工验收**（需用户执行 `pnpm --filter @todo/desktop tauri dev`，改过 Rust 需重启）：设置 →「打开引导向导」走完 5 步；空状态显式创建 TODO.md 后在目标目录确认只新增该文件；完成第 3 个任务出现 agent 提示且关闭后重启不再出现；`contract` 视图首次揭示说明只出现一次。规格 §6 的「≤3 命令 / ≤2 点击 / 零非预期写盘」尚未实测。
8. **已知偏差**：规格 §6 要求「老用户（已有配置）升级后看不到任何新增引导界面」，而 agent 提示的触发条件是「已完成 ≥3 个任务」——升级用户若已满足该条件会看到一次提示。当前按交接文档实现，未加「本次安装后新完成」的时间窗；如需严格满足该条，应在人工验收时定夺是否补充时间窗判定。

## 2026-11-13 阅读样式保留 + 另存为 HTML/Markdown（自动门禁通过，真机验收待办）

任务：wst7k4（微信内联样式保留）、sv2md9（另存为，任务2）。

1. **根因定位**：微信文章视觉设计全靠 `#js_content` 内联 `style`；`extract()` 未关闭 readabilityrs 默认 `clean_styles`（post_processor.rs 正则删光 style 属性），且 `sanitize_html()` ammonia 默认白名单不放行 style，两层剥除导致卡片/装饰标题塌缩。
2. **样式修复**：`extract()` 对微信 URL 设 `.clean_styles(false)`（非微信站点保留默认剥除）；`sanitize_html()` `add_generic_attributes(["style"])` + `attribute_filter` 声明级过滤（`url(`/`expression(`/`javascript:`/`@import`/`-moz-binding`/`position:fixed` 整条丢弃）。存量文章需点「重新解析」重生。
3. **另存为实现**：`ReadingStore::export_article(id, format, dir)`——文件名取标题（非法字符/控制符过滤、限长 80、重名 `-2` 序号）；图片：本地 `images/<file>` 从 image_dir 复制、远程兜底 URL 用 `download_image` 尽力下载，均进 `img/` 并重写引用；HTML 导出为带头部的独立文档（保留内联样式），Markdown 优先用已存 `markdown` 列、缺失时 `htmd::convert(content_html)`。命令 `reading_export_article`（blocking pool）已在 lib.rs 注册；前端 `reading.exportArticle` + ReadingContextPanel 两个按钮 + `@tauri-apps/plugin-dialog` 目录选择。
4. **门禁（自动）**：`cargo test -p todo-core reading` 40 通过（新增 8：样式保留×3、导出×4、文件名净化×1）；`pnpm --filter @todo/desktop` tsc 绿；reading e2e 10 通过；`make check-quick` 绿（126s）。
5. **待人工验收**：`pnpm --filter @todo/desktop tauri dev` 打开一篇微信公众号文章 → 确认卡片边框/装饰标题/二维码卡片样式保留；点「另存为 HTML / Markdown」选目录 → 检查产物（标题.html + img/）并在浏览器打开验证。

## 2026-11-13 修复：微信正文被 opacity:0 包裹层隐藏（回归，通过）

1. **现象**：样式修复后对微信文章点「重新解析」，正文全空白（仅作者行可见，页面滚动条正常）。根因是 `clean_styles(false)` 后保留了内联样式，而微信正文包在 `<div style="opacity: 0">` 的 JS 淡入层里——浏览器里由脚本淡入，抓取时 JS 不执行，整层不可见。
2. **修复**：`prepare_html` 的隐藏样式兜底从只剥 `visibility:hidden` 扩展到 `opacity:0`（含 `0.0…`），边界字符只匹配不吞掉，`opacity: 0.5` 等半透明装饰不受影响。
3. **验证**：新增单测（opacity:0 剥除、0.5 保留）；41 个 reading 测试通过；用真实文章 URL（rfea0fb5x1zvo 同链接）走完整管线：word_count 9162、正文段落/二维码卡片在位、无 `opacity: 0` 残留；dev watcher 已自动重编译重启 app。
4. **待用户操作**：对该文章再点一次「重新解析」即可恢复正文。

## 2026-11-13 修复：微信正文图片整块丢失（readability 选根不稳，改取 js_content 容器，通过）

1. **定位**（临时 #[ignore] debug 测试逐阶段计数，已删）：raw 27 imgs → prepare_html 27（data-src 提升正常）→ readability 输出 0。readabilityrs 的候选评分把微信 section 重嵌套、图片占比高的块整体判为杂质；上一轮的作者卡错根问题同源。
2. **修复**：微信页优先直接取固定容器 `#js_content`（`wechat_content_fallback` 重写为 `<div` 嵌套配对扫描，原非贪婪正则会截断在第一个 `</div>`），跳过 readability 的根节点选择；fallback 缺失（视频/图片消息页）仍退回原链路。走容器时 text 用 `html_to_text` 统计、markdown 置 None（另存为导出时由 htmd 现转）。
3. **验证**：两篇真实微信文章全管线——prompt 文 18/18 张正文图下载本地化、800行文 17/17，正文/二维码卡片在位、无 opacity:0 残留；42 个 reading 测试通过；`make check-quick` 绿（84s）。
4. **已知差异**：文章头部「公众号资料卡」（头像/1181篇原创）在 js_content 之外、由 JS 动态填充，阅读器按正文边界裁掉，与 Safari 阅读模式行为一致，不做保留。
5. **待用户操作**：对受影响文章点「重新解析」。

## 2026-11-13 合成公众号资料卡（无链接样式，通过）

1. **取证**：服务端 HTML 里 `js_profile_card` 是空容器，卡片由 JS 从页面变量渲染（`var nickname = htmlDecode("腾讯云开发者")`、`var hd_head_img = "http://wx.qlogo.cn/..."`），抓取时不可得；curl 抓取被风控间歇拦截，reqwest + 微信 UA 可稳定获取。
2. **实现**：`wechat_profile_card` 用上述变量合成纯展示卡（头像圆形 48px + 账号名 + 「公众号」标签，全部内联样式、**无 `<a>` 标签**，不受阅读器链接样式影响），微信 fallback 路径下插在正文最前；头像经既有 `localize_images` 下载本地化。
3. **验证**：真实文章全管线 img 19/19（18 正文 + 1 头像）本地化、卡片在顶部、无链接标签；43 个 reading 测试通过；`make check-quick` 绿（86s）。
4. **已知差异**：「1181篇原创内容」计数由 JS 从服务器接口取，不在静态页里，卡片不含该行。
5. **待用户操作**：重新解析后生效。

## 2026-11-13 资料卡改为原地渲染 mp-common-profile 组件（按原版样式，通过）

1. **取证**：正文里内嵌 `<mp-common-profile>` 自定义组件（真实 DOM、在 js_content 内、位置与原文一致），昵称/头像/简介/原创数/认证状态全在 data-* 属性里，由 JS 渲染成卡片；此前 ammonia 把未知组件剥掉导致卡片缺失。页面顶部 `js_profile_card` 是 JS 填充的空容器，上一版用 `var nickname`/`var hd_head_img` 变量合成的顶部卡与原版位置/内容不符，已移除。
2. **实现**：`prepare_html` 里把 `<mp-common-profile ...></mp-common-profile>` 原地转换成纯展示卡：头像 40px 圆形（margin 写全 `0 12px 0 0`，避开阅读器图片居中规则挪位）+ 昵称 + 蓝色认证徽标（data-verify_status≠0）+ 简介（data-signature）+「N 篇原创内容」（data-origin_num）+ 分隔线与「公众号」标签；全部内联样式、无 `<a>` 标签，链接样式不作用其上。数据残缺的组件直接丢弃。
3. **验证**：真实文章全管线 20/20 张图本地化（含头像 images/1.png）、卡片在原文位置渲染完整；43 个 reading 测试通过；`make check-quick` 绿（83s，修复 clippy 对 then 闭包的两处告警）。
4. **已知差异**：简介行原文有「…交…」省略与右箭头（UI 交互元素）未仿制；原创数取自抓取时快照（原版实时显示 1181，静态页属性为 1049）。
5. **待用户操作**：重新解析后生效。

## 2026-11-13 作者头 + 列表卡主次作者间隔（通过）

1. **作者头（阅读视图顶部）**：原版文章顶部的「原创 | 作者 | 公众号 | 发布时间」行来自页面变量（`var author` / `var nickname` / `var createTime` / `copyright_stat`），微信 `js_content` 不含它。新增 `wechat_article_header` 合成纯展示行（原创橙标、作者深灰、公众号与时间浅灰，无 `<a>`，阅读数/地区为 JS 实时数据不显示），微信 fallback 路径插在正文最前。
2. **列表卡主次作者间隔**：微信 og:description 是「原创 作者 公众号」连排，与下方 byline 行重复；卡片摘要渲染时正则补间隔符 →「原创 徐泓镔 · 腾讯云开发者」（`displayExcerpt`，非该模式的摘要不受影响）。
3. **验证**：44 个 reading 测试通过（新增作者头合成测试：原创标/作者/公众号/时间/无链接、非原创无标、无变量不生成）；tsc 绿；reading e2e 10 条通过；contract check ok。
4. **待用户操作**：重新解析后作者头生效；列表卡摘要间隔即时生效。

## 2026-11-13 修复：主次作者混淆（site_name 被 byline 覆盖）+ 顶栏作者放大（通过）

1. **根因**：extract() 旧逻辑对微信把 byline（作者名 徐泓镔）直接当 site_name，公众号名（腾讯云开发者）整条丢失，顶栏/列表只剩一个人。
2. **修复**：微信 fallback 路径改用页面变量——`var author` → byline（主作者）、`var nickname` → site_name（次作者），抽出 `wechat_page_var` / `wechat_nickname` 共用辅助（作者头复用）。
3. **顶栏**：reader__meta 重排——主作者（byline）放最前、字号 11→14px 加深（.reader__author），公众号名次之，阅读进度仍为小字。
4. **验证**：真实文章 byline=徐泓镔 site=腾讯云开发者，正文头含原创标/作者/时间；45 个 reading 测试、tsc、reading e2e 10 条全绿。
5. **待用户操作**：重新解析生效（顶栏样式即时生效）。

## 2026-11-13 旧数据自动修复：微信 site_name 找回公众号名（通过）

1. **问题**：顶栏/列表仍只显示主作者——存量行的 site_name 是旧解析写进去的作者名（=byline），显示层修复只对新解析生效。
2. **实现**：`connect()` 挂一次性规范化 `normalize_wechat_site_names`：对微信文章且 site_name == byline 的行，从摘要（og:description「原创 作者 公众号」连排）认出公众号名并 UPDATE 回写；认不出或已正确的行不动（重复执行空转）。
3. **验证**：46 个 reading 测试通过（新增旧行修复测试：旧行纠正/正确行不动/认不出保持原样）；真实库 rjqcboc29qui3 行已被自动修复为 byline=徐泓镔 site_name=腾讯云开发者；`make check-quick` 绿（92s）。
4. **待用户操作**：无需重新解析，重进文章/列表即显示两个作者。

## 2026-11-14 现代 Web 特性优化：IME 回车防护 + 站点 stagger 动画现代化（通过）

1. **来源**：按 modern-web-guidance 技能流程对 `apps/desktop/src`、`web/src` 跑 legacy-scan（3+1 条确定性发现）并补充目录检索，逐条对照 keepWhen/dropWhen 核实。
2. **IME 防护（desktop）**：知识搜索框（ProjectDetailPanel）与会话目标输入的 Enter 监听加 `isComposing || keyCode === 229` 防护——WebKit bug 165004 会把确认回车的 compositionend 乱序送达，单靠 isComposing 在 Safari 引擎（macOS WKWebView 即 Tauri 运行时）漏判；ConfirmCompleteDialog 的 window 级 Enter 同样加防护。Cmd/Ctrl+Enter 路径按指南无需处理；TaskCard 的 Enter/F2 是文章级快捷键（非文本输入提交），按指南 dropWhen 判误报不改。
3. **站点 stagger（web）**：hero 入场 3 条 :nth-child 延迟规则收敛为 `calc((sibling-index() - 1) * 0.06s)` 单条（@supports 双向包裹，不支持的引擎回退原延迟）；顺带修正第 5 个子元素（.fine）此前延迟为 0 的次序问题。
4. **验证**：`tsc -b` 绿；desktop vite build 绿（既有 dynamic-import 警告与本次无关）；e2e chromium+mobile 162 通过 / 0 失败（含知识搜索、开发会话 begin、确认完成门路径）；legacy-scan 复跑 web/src 0 条、desktop 余 1 条即上述误报；`make check-quick` 绿（53s）；`todo lint` no issues。
5. **分支**：`modern-web-optimization`（已合入 main；提交 945ae8b / e1c29d5，rebase 前为 a55de99 / 7d454c4），任务 `mg31je`。

## 2026-11-15 剪贴板读取开关 + 明示告知（通过）

1. **问题**：应用只在进入阅读视图时读取一次剪贴板识别 http(s) 链接，但设置页没有任何告知，也没有关闭入口；用户无法拒绝这一行为。
2. **设置项**：`AppSettings` 新增 `clipboardImport`（默认开，`todo.app-settings.v1` 内持久化，旧存档缺少该键时按默认值补齐）。
3. **告知**：设置页新增「剪贴板」分组，说明读取时机（进入阅读视图时一次）、范围（只识别 http(s) 链接，其他文字不保存不上传）与关闭后果（自动发现并导入复制链接失效，需手动粘贴）；阅读视图标题旁常驻一行同样提示。
4. **关闭后行为**：`ReadingView` 的读取 effect 以设置项为门闩，关闭时直接清空提示且不调用 `reading_clipboard_text` / `navigator.clipboard.readText()`；重新打开开关后立即恢复读取。手动粘贴、批量导入、「从浏览器保存」不受影响。
5. **验证**：`tsc -b` 绿；`playwright test` 全量 165 passed / 16 skipped；新增 3 条 reading e2e——开启时提示链接且「忽略」后不再打扰、存档关闭时读取次数为 0、在设置页关闭开关后再进阅读无提示且读取次数为 0。

## 2026-11-15 阅读「标记与笔记」卡片动作区排版（通过）

1. **问题**：截图里的两处失配。编辑态底栏用 `margin-left: auto` 把「删除标记」推到卡片最右端，与「保存 / 取消」之间留出一整块空白；同行的「保存」是 30px 实心按钮，「取消」走 `.text-action` 是 32px 轮廓按钮，两者高度与内边距不一致。阅读态把「添加笔记」用 `justify-self: start` 单独放一行，底栏里只有一段 11.5px 的「删除」落在右端，新增笔记入口与卡片工具分处两行。
2. **实现**：两种状态共用一条底栏 `.reader-note__bar`（时间在左，`.reader-note__actions` 贴右），危险动作「删除标记 / 删除」作为动作组第一项，与确认动作分开但不再被单独甩到卡片另一端；「保存 / 取消」共用一套 28px 高、`0 11px` 内边距、12px 字号（实心 / 轮廓两种外观）；「编辑 / 删除」是卡片工具，悬停或键盘焦点内淡入，触摸设备（`hover: none`）与 ≤1000px 布局常显。
3. **顺带修正**：页头原写「标记与笔记 N」而阅读列表卡片写「N 条笔记」，两处指的其实是同一份标注数组；框选一次未写笔记就会让两处数字对不上，页头改为「N 条标记 · M 条笔记」，列表卡片按 `annotation_count` 的本义改称「N 处标记」。
4. **验证**：`tsc -b` 绿；`pnpm build`（desktop）绿；`playwright test --project=chromium` 154 passed / 16 skipped，`--project=mobile` 11 passed；reading.spec 更新两条断言（列表卡片「1 处标记」、页头「1 条标记 · 1 条笔记」）；`todo contract check` ok。窄屏（1000px 以下）笔记区被 40% 高度约束截断属于既有布局，本次未改动。

## 2026-11-15 阅读窄列「标记与笔记」改为贴底抽屉（通过）

1. **问题**：≤1000px 时 `.reader__columns` 改为单列两行，`.reader-notes` 在 auto 行里按 `max-height: 40%` 取高，百分比相对不确定高度的行解析后只量到 73px（10/900/760/390 四个宽度实测一致）；卡内容需要 103px、列表 `scrollH 131 / clientH 28`，结果只剩标题、第一张卡被裁成细边，且外层没有滚动容器，下面的卡都读不到。
2. **实现**：窄列不再上下叠。`.reader__columns` 只保留一行，正文独占高度；`.reader-notes` 改为 `position: absolute` 的贴底抽屉（`max-height: 72%`、上圆角、`--shadow-dialog`、`z-index: 3`），收起时 `translateY` 移出并 `visibility: hidden`，打开时淡入 scrim（`--scrim`，`z-index: 2`）并 0.28s 弹入；`.reader-sheet-scrim` 显式 `display: block`（基础层曾写成 `display: none` 覆盖掉窄列规则，导致打开时没有遮罩）。
3. **交互**：右下角常驻药丸开关（`highlighter` 图标 + 「标记与笔记」+ 琥珀计数，`aria-expanded` / `aria-controls`），标题右侧新增只在窄列渲染的关闭按钮；Escape 收起抽屉并跳过 `textarea`（编辑中的草稿不被取消）；点中正文标记时抽屉若开着就不回滚正文，避免把它挤到视野外。是否渲染抽屉外壳由 `matchMedia('(max-width: 1000px)')` 决定，宽列仍是常驻右栏、不出现开关。
4. **验证**：`tsc -b` 绿；desktop `vite build` 绿；`playwright --project=chromium` 155 passed / 16 skipped（新增 `narrow widths fold the notes into a bottom sheet`：开关可见、抽屉收起时 `toBeHidden`、正文高度 >600px、打开后笔记卡完整落在抽屉内、Escape 与关闭按钮都能收起），`--project=mobile` 11 passed；1000 / 760 / 390 三个宽度浅色截图与 390 深色截图确认外观。
5. **遗留**：抽屉不能拖拽调整高度；抽屉打开时正文被 scrim 遮住，暂不支持边读边写。

## 2026-11-19 v0.1.0 未签名先行上线（决策⑦，通过）

1. **决策**：用户拍板不等 Developer ID 签名与公证，以 ad-hoc 构建直接公开分发（`DECISIONS.md` 决策⑦）；发布路径固化在 `docs/macos-release.md`「未签名公开分发」。
2. **产物**：`make package-macos` 路径新增 `RELEASE_QUALIFIER` 显式开关后，以 `RELEASE_QUALIFIER= SIGN_AND_NOTARIZE=0` 产出公开命名产物——`Sumery-Virgo-0.1.0-aarch64-apple-darwin.app.zip`（9.1M）、`todo-0.1.0-aarch64-apple-darwin.tar.gz`（4.9M）、`SHA256SUMS`；app 包内 ad-hoc 深签名 `codesign --verify --deep --strict` 通过。产物入 `web/public/downloads/` 随仓库提交（CI 从仓库构建，不进 Git 会让 CI 部署丢 `/downloads/`，已实测确认后回滚 .gitignore）。
3. **站点改版（zh/en 同构）**：状态条「尚未发布…」→「已发布 v0.1.0…需手动放行」；hero 主按钮改「下载 macOS 版」直链产物；第 6 屏改「下载 Sumery Virgo」，写明未签名状态、两种 Gatekeeper 放行方式（系统设置「仍要打开」/ `xattr -cr "/Applications/Sumery Virgo.app"`）、平台表含 macOS 与 CLI 下载行；`build.mjs` 双语 shape 校验通过。
4. **依赖修复**：`cargo update` 对齐 Rust 侧 tauri 2.12.7 / plugin-dialog 2.8.4 / plugin-global-shortcut 2.4.1——此前 tauri build 因 NPM 与 crate 主次版本失配直接失败（任务 `e9zhyn` 的遗留回归）。
5. **测试修复**：`watch.rs::reading_target_without_a_write_does_not_reload` 加沉降排空（FSEvents 延迟重放建立期写入污染 250ms 静默断言）；同族失败游走问题另立任务 `onfv6x`。
6. **部署链**：本地 `make pages-deploy` / `pages-deploy-eo` 直接发布 CF + EO；k8s 端 helm 直连被 ArgoCD 所有权拦（ExternalSecret `virgo-tcr` ownership metadata，符合 GitOps 约定），改走 CI：push main → `deploy.yml` 三 job 全绿（44361246385，镜像 `f771581@sha256:7fffd4f0…`）→ bot 回写 `values-prod.yaml`（294bc52）→ GitLab 镜像 → ArgoCD `virgo-prod` Synced → `deploy/virgo` rollout 成功。
7. **线上验证**：virgo.apikv.com / virgo-overseas.pages.dev / virgo-pages.apikv.com 三端——zh/en 状态条已翻转、hero 主按钮与平台表链接指向 `/downloads/` 产物、两个下载 URL 均 200、SHA256SUMS 内容正确；浏览器实测生产域（状态条 / hero / 导航「下载」/ 表行 / SHA256SUMS 链接）。端到端：从 CF Pages 真实下载 app.zip，SHA256 `e78673f6…` 与 SHA256SUMS 一致，ditto 解压 + ad-hoc 签名验证通过，`spctl --assess` 如预期 `rejected`（与站点放行说明相符）。
8. **门禁**：`verify-quick` 绿（27–32s 多次）；期间暴露 watch 测试簇红/绿漂移（见任务 `onfv6x`）。任务 `d3l8hn` 关闭，回开条件立项 `b1gxqf`。

## 2026-11-19 阅读另存为补正文右键入口 + 导出结果可见性（sv2md9 收尾，通过）

1. **背景**：sv2md9（另存为 HTML / Markdown）2026-11-13 落地时入口只有阅读上下文面板的两个按钮，且导出结果渲染在面板展开体内部——面板收起时点了「另存为」看不到任何反馈。本轮补正文右键入口与结果可见性，并把 2026-11-13 遗留的人工验收一并推进。
2. **右键菜单**：新增 `ReaderContextMenu`（portal 到 body，复用任务右键菜单 `.task-context-menu` 样式骨架，Icon 新增 `save`），`.reader-paper` 上 `onContextMenu` 弹出「另存为 HTML / 另存为 Markdown」；首项自动聚焦、Escape/Tab 关闭、点击外部关闭、方向键循环移动焦点、边界内定位；导出进行中（目录对话框开着）不再叠加弹出。
3. **导出逻辑去重**：目录选择 + `reading.export_article` 提为共享 hook `useArticleExport`（结果经 `onNotice` 上报），面板按钮与右键菜单共用；浏览器端（非 Tauri）明确提示「请使用桌面端」。`ReadingContextPanel` 状态行移出展开体——面板收起时导出结果同样可见；`ReaderView` 用 `reader-resume` 同款胶囊显示结果（错误态换危险色 `reader-resume--error`，6 秒自动收起、可手动关闭）。
4. **门禁**：tsc 绿；desktop `vite build` 绿；reading e2e 15 passed（chromium；新增「正文右键提供另存为 HTML / Markdown，Escape 可关，浏览器版提示用桌面端」——菜单两项可见、Escape 关闭、浏览器端点击 HTML 项出现桌面端指引并可关闭）；`cargo test -p todo-core reading` 46 通过 3 ignored；`make check-quick` 绿（60s，fmt+clippy+workspace test+contract check+desktop build+静态站点）。
5. **待真机验收**（2026-11-13 遗留 + 本轮新增）：`pnpm --filter @todo/desktop tauri dev` 打开微信文章——①确认卡片边框/装饰标题/作者头样式保留（`wst7k4` 项）；②正文右键 → 另存为 HTML / Markdown → 选目录 → 检查产物「标题.html/.md + img/」并用浏览器打开核对图片引用；③面板收起状态下点按钮，结果提示应出现在面板下方。

## 2026-11-19 阅读右键另存为第二轮：列表卡片入口 + 菜单呼吸感（用户反馈，通过）

1. **列表卡片右键**：`ReadingCard` 新增 `onExportMenu`，右键任意文章卡（含解析中/失败）直接弹「另存为 HTML / Markdown」菜单，不必先进文章；菜单记录文章 id 与弹出位置，导出逻辑复用 `useArticleExport`。结果提示用列表已有的 `reading-notice`（新增 `--ok` 成功变体，accent 色）。
2. **菜单呼吸感**：`.reader-context-menu` 在任务菜单骨架上放宽——容器 `padding 6→9px`、项间 `gap 3px`、项高 `30→36px`、内边距 `5px 9px→8px 11px`、圆角 `6→8px`，并去掉首项的 `margin-top: 4px`（那是任务菜单标题占位用的）；hover/focus 加 0.14s 背景色过渡，入场换成 `reader-menu-in`（上浮 5px + 0.97 缩放 + 淡入，0.18s ease-out）；`prefers-reduced-motion` 由既有全局规则兜底。
3. **验证**：tsc 绿；desktop vite build 绿；reading e2e 16 passed（新增「列表卡片右键同样弹出另存为菜单，不必先进文章」：菜单可见、Markdown 项触发提示、再次右键换 HTML 项）；Playwright 截图确认菜单外观（项距舒展、圆角、边缘回弹正常）。
4. **待真机验收**：桌面 dev 已热更新——列表卡右键 + 阅读页正文右键各导出一次，检查产物。

## 2026-11-19 阅读另存为第三轮：导出结果「打开」按钮（用户反馈，通过）

1. **需求**：导出成功的提示条只有路径文字，用户要能一键打开刚存的文件核对（提示条右端加按钮）。
2. **Rust 受限打开**：新命令 `open_exported_file(path)`——只放行扩展名为 `.html/.md` 的已存在普通文件（路径来自渲染层，防止借系统默认处理器启动任意载荷）；Windows 走 `explorer` 而非 `cmd start`（保存目录是用户选的，cmd 会解释目录名里的 shell 元字符，explorer 直接传参无此问题；explorer 成功时也可能退非零码，只校验 spawn）；macOS `open` / Linux `xdg-open` 与 `open_web_url` 同模式。已在 `lib.rs` 注册。
3. **前端**：`ExportNotice` 增加 `path`（导出成功时携带），`openExportedFile` 辅助打开失败降级为错误提示；阅读页胶囊与列表通知条（`reading-notice--actions` 弹性布局，按钮贴右，消息占满可折行）在 `path` 存在时显示「打开」按钮；带按钮的成功提示自动收起从 6s 延长到 12s。
4. **验证**：`cargo test -p todo-desktop` 全绿；clippy `-D warnings` 绿；tsc / vite build 绿；reading e2e 16 passed（浏览器端导出不会成功、无 path，按钮只在桌面端出现）；`make check-quick` 绿（32s）。tauri dev 检测到 lib.rs 变更自动重编译重启。
5. **待真机验收**：列表卡或正文右键导出一次 → 提示条点「打开」→ 系统默认应用打开产物。

## 2026-11-19 阅读另存为第四轮：包裹目录 + 可定制命名 + 「打开目录」（用户设计确认后实现，通过）

1. **设计**：交互式设计稿 `docs/design/export-folder-design.html`（现状 vs 新方案目录树、可实时预览的命名规则、提示条与设置卡 mockup、实现落点表）经用户确认；设计稿选项钮按反馈改为空心圆环选中。
2. **包裹目录**：`export_article` 在所选目录下为文章建「包裹目录」，正文文件与 `img/` 收在同处；同名目录复用（同一篇文章两种格式共享目录与 img/，图片不重复下载；不同文章撞名也复用，目录内文件按 -2 序号排——比设计稿草稿的「-2 新建目录」更简单可靠，已在设计稿修正）；返回结构新增 `dir`（包裹目录路径）。旧散落导出不迁移。
3. **命名**：`ReadingExportNaming { prefix, suffix }`（`Default` = 产品后缀「 - Sumery Virgo」）；总长 ≤ 80（先截标题留预算，标题保底 8 字符，前后缀各限 40）；前后缀净化——同一套非法字符集，后缀保留前导分隔空格、收尾部空白与点，前缀保留尾随分隔空格、收首部空白。设置三键 `exportNaming: 'product-suffix' | 'plain' | 'custom'` + `exportPrefix/exportSuffix`（localStorage `todo.app-settings.v1`，旧档缺键按产品后缀补默认）；设置存在 webview 端 Rust 读不到，故导出命令加 `prefix/suffix` 参数，前端点击时经 `resolveExportNaming` 解析传入，Rust 再净化（纵深防御）。
4. **打开**：新命令 `open_exported_dir`（只放行已存在目录，macOS open / Windows explorer / Linux xdg-open）；提示条在 path/dir 存在时显示「打开」+「打开目录」两枚按钮（阅读页胶囊与列表通知条同款），打开失败降级为错误提示。
5. **设置 UI**：设置 → 阅读 → 「另存为命名」组（segmented 三档 + custom 展开前后缀输入与实时预览）。
6. **门禁**：`cargo test -p todo-core reading` 51 通过（新增 6：包裹目录/两格式共用/无前后缀/自定义前后缀/前后缀净化与预算/长标题预算）；todo-desktop 测试全绿；clippy `-D warnings` 绿；tsc / vite build 绿；reading e2e 16 passed；`make check-quick` 绿（56s）；contract check ok。
7. **待真机验收**：桌面 dev 已热更新——右键导出 → 目录应为「标题 - Sumery Virgo/」（内含同名文件 + img/）；设置切「仅标题」或自定义后再导出；提示条「打开」「打开目录」各点一次。

## 2026-11-22 移动端 UI 三处修复：浮标贴栏、矮视口侧栏、系统栏随主题（wovpo9，通过）

1. **问题**（用户真机截图，01:13）：①阅读页右下角「标记与笔记」浮标悬在 tab 栏上方 16px，不贴栏；②横屏矮窗口（约 768×345）左侧栏滚不到底，「规范」「设置」与状态灯落在屏幕外；③Android 系统三键导航栏是浅灰不透明条 + 深色图标，压在深色主题 app 上（横屏时出现在左缘）。
2. **浮标**：`.reader-notes-toggle` 的包含块其实是 `.reader`（`view-in` 动画 `fill: both` 永久保留 `translateY(0)` transform，使它成为绝对定位包含块），`.reader` 底 = 工作区底 = tab 栏顶。新增 `@media (max-width: 719px) { .reader-notes-toggle { bottom: 8px } }`，且必须放在既有 1000px 块之后才能赢同权重级联。
3. **矮视口**：根因是 `.app-shell` 强撑 `min-height: 520/560px`，外壳高过视口——页面整体溢出、底部内容出屏，且在侧栏上拖动时滚动被侧栏自己的滚动容器吃掉，永远到不了页面底部。新增 `@media (min-width: 720px) and (min-height: 320px) and (max-height: 559px) { .app-shell { min-height: 0 } }`，外壳收进视口后侧栏自身滚动即可达底；侧栏补 `padding-bottom: calc(14px + env(safe-area-inset-bottom))` 防横屏底部手势条压住「设置」。下限 320px 是回归教训：首版没有下限，e2e 的 986×180 极端小窗用例（`task-menu-layout` very short desktop window）里工作区被 overflow hidden 裁掉、按钮只有页面滚动才够得着，点击超时——比 320 矮的窗口放任外壳溢出、保留页面滚动兜底。
4. **系统栏**：根因链 = 续七移除 `enableEdgeToEdge()` 后，targetSdk 37 在 API 35+ 仍被强制 edge-to-edge（像素实测：状态栏区域 = app 背景 #0F0D22、tab 栏含 ~46px safe-area 内边距——WebView 拿到 inset），但导航栏对比度 scrim 回到默认开启 + 图标明暗走主题默认 → 浅灰条压在深色内容上。`MainActivity.applySystemBarTheme()`：状态栏/导航栏透明、API≥29 `isNavigationBarContrastEnforced = false`（灰底根因）、API≥30 `setDecorFitsSystemWindows(false)`、按 `uiMode` 切 `APPEARANCE_LIGHT_STATUS/NAVIGATION_BARS`（深色主题=亮图标、浅色=暗图标）；`onConfigurationChanged` 补切（manifest 已声明 uiMode 不重建）；API<30 只对齐图标明暗，不强铺 edge-to-edge。系统栏区域透出 app 背景，深浅主题自动同色，无需硬编码色值。**真机首版即崩（vivo V2425A / Android 17）：onCreate 阶段 wry 还没 setContentView，DecorView 为 null，`getInsetsController()` 直接抛 NPE（PhoneWindow.getInsetsController 解引用 null decor）——已把应用时机挪到 `onResume`（onConfigurationChanged 保留），并以 `peekDecorView() == null` 兜底，重打后正常。**
5. **验证**：mock 模式浏览器实测——360×800 打开文章后浮标底 727 / tab 栏顶 735，gap=8px；768×345 外壳高=视口高、页面零溢出、侧栏 scrollTop 顶到上限 252 后「设置」完整可见（底 329 ≤ 345）；768×620 回归 `min-height: 560px`、360×800 回归正常。`compileArmDebugKotlin` BUILD SUCCESSFUL。`make check-quick` 绿（31s）；e2e 全量 180 passed（首版无下限时 179 passed + 1 failed，加 320px 下限后全绿）。
6. **真机验收（vivo V2425A / Android 17 / 1260×2800 @560dpi，DPR 3.5）**：①竖屏深色——状态栏与底部三键区均为 app 背景 `#0F0D21`，三键浅色图标（用户截图里的 `#CFCFD5` 浅灰条消失）；②横屏（锁 user_rotation 1）——左/右缘系统栏同为深色，侧栏滑动可达底，「规范」「设置」「全局速记」完整可见（原截图到「扫描与历史」即被裁）；③阅读页浮标——浮标底边 y2252 / tab 栏顶 hairline y2280，gap 28 物理px ÷ 3.5 = **8 CSS px**，与修复值一致；④浅色主题（`cmd uimode night no`）——双系统栏切为 `#F7F7FA` 浅色 + 深色图标，切换过程无崩溃（`onConfigurationChanged` 路径实测）。验收后已恢复设备深色模式与自动旋转。构建链备注：本机 shell 无 `.zshrc` 环境，需显式 `ANDROID_HOME=~/android/sdk NDK_HOME=~/android/sdk/ndk/30.0.16138531`，tauri CLI 才能找到环境；apksigner 36.0.0 用 `--key-pass`（`--ks-key-pass` 已移除）。

## 2026-11-22 已读文章右缘进度竖轨常驻黄条（zwmsdd，通过）

1. **问题**（真机截图对比）：同一篇微信文章，已读态右缘有一条整高的琥珀竖条（续六④加的阅读进度竖轨：填充 span 高度 = shownPercent，已读时恒为 100%），未读态（0%）则完全不可见——已读后这条 100% 竖轨只剩噪音。
2. **修复**：`ReaderView` 竖轨改条件渲染 `{state !== 'read' && <div className="reader-progress-rail">…</div>}`——已读不渲染（meta「已读」与「标为未读」按钮已表达状态），未读行为不变（0% 不可见、有进度按比例显示）。
3. **附带确认（未改动）**：竖轨锚在滚动内容顶部（`.reader-pane` 滚动容器内的绝对定位元素随内容滚动），续读跳转后轨道在视口外——恢复位置时只有回到文章顶部才能看到，属既有行为。
4. **验证**：浏览器 mock——未读 42% 轨道在（高 42%）、标为已读轨道从 DOM 移除、标为未读恢复；vivo V2425A 真机——同一篇文章标为已读后右缘黄段消失（仅剩「已回到上次读到的位置」胶囊的 amber 边框扫到 10px，非竖轨）；e2e 全量 180 passed。

## 2026-11-22 进度竖轨 sticky 化：滚动时钉在视口内（q7vk3m，通过）

1. **问题**（zwmsdd 附带发现，用户确认要修）：续六④的阅读进度竖轨是 `.reader-pane`（滚动容器）内的绝对定位元素，包含块 = 整个滚动内容，续读滚动后轨道随之滚出视口——恢复位置或读到中部时右缘看不到进度指示。
2. **方案取舍**：CSS sticky 不可行——sticky 必须在流内，轨道插在 ReadingContextPanel 与正文之间会把 `.reader-paper` 整体推下去（垂直方向没有可靠的负 margin 可抵消流内占位：百分比 margin 按宽度解析）。改为把竖轨从 pane 移出，挂到不滚动的 `.reader__columns`（`position: relative` 已具备，高度与 pane 同行等高）。
3. **定位与层级**：宽屏 `right: calc(clamp(260px, 30%, 380px) + 3px)`——与 grid 第二列（笔记栏宽）同一 clamp 公式，百分比参照相同（columns 无 padding），逐像素同步，轨道恒贴正文右缘；窄屏（≤1000px 单列 + 贴底抽屉）回 `right: 3px`，z-index 5→1 压到 scrim(2)/抽屉(3) 之下，抽屉打开时轨道被遮罩压暗而非浮在抽屉上。已读不渲染（zwmsdd）与未读 0% 不可见行为不变。
4. **验证**：新增 e2e「进度竖轨钉在视口内，滚动正文时不随内容滚出」——滚到中部后单次测量不变式：rail.y = pane.y+16、rail 高 = pane 高−32、rail 右缘 = pane 右−3（±2px）。首版 before/after 双测量被 `.reader` 的 view-in 入场动画（0.24s translateY, fill both）污染（差 2.16px 假阳，1 flaky），改为等 `getAnimations({subtree:true})` finished 后单次测量。reading.spec 28 passed 连跑 3 次；e2e 全量 181 passed（+1）。浏览器 mock 截图：宽屏（1280×800）滚到底 rail y=146.39（pane 顶 130.39+16）、高 637.61（pane 高 669.61−32）；窄屏（900×800）rail 右缘 897 = 视口−3、抽屉打开被 scrim 压暗。
5. **真机验收（vivo V2425A / Android 17，通过）**：release 包未暴露 WebView DevTools socket（`/proc/net/unix` 无 devtools 条目），按既定诊断路径换 debug 包装机 + `adb forward tcp:9222 localabstract:webview_devtools_remote_<pid>` + Playwright connectOverCDP 实测。360×800 竖屏 16 项断言全 PASS：打开（restore 后）、滚动中部（scrollTop 4267）、滚动底部（8167，距底 80px 止步避开自动已读）三档 railY = paneY+16 = 300.2 / railH = paneH−32 = 334.9 / railRight = vw−3 = 357 **全程不变**（旧实现滚动中部时 railY 会随内容上移 4267px 滚出视口），fill 随进度 13.4 → 180.9 → 334.9（4% → 54% → 100%）；标为已读竖轨从 DOM 移除、标回未读恢复且仍钉住；截图确认竖轨不遮挡「标记与笔记」浮标与 tab 栏。验收后已恢复 release-signed 包（同一 debug keystore 签名，数据保留），被测文章回到未读态。

## 2026-11-22 阅读/移动端五项 UI 改动：删竖轨、tab 栏 Apple 风格、贴导航栏、隐藏浏览器按钮、resume 横幅重设计（b7n4rp，通过）

1. **背景**（四张真机截图，用户逐项确认）：①右缘进度竖轨不要了（推翻 q7vk3m 的 sticky 化决策）；②tab 栏与 Android 三键导航栏之间的空色带删除，栏贴合导航栏；③tab 栏改健康 App 式悬浮圆角（≈5px 边距），设置里可切换、Apple 风格默认；④「在浏览器打开」是 PC 功能，移动端隐藏；⑤resume 提示横幅与文章重叠读不清，重新设计。
2. **竖轨删除**：ReaderView 条件渲染块、style.css 的 `.reader-progress-rail` 宽屏规则（clamp 公式）与 ≤1000px 覆盖全拆；reading.spec 的视口锚定测试替换为「阅读页不再渲染右缘进度竖轨」（打开文章 + 标为已读两态都断言 count 0）。顶部横向进度条保留。
3. **tab 栏双样式**：`appSettings.ts` 增 `MobileTabStyle = 'apple' | 'classic'` + `MOBILE_TAB_STYLES`（默认 apple，normalize 只收两值）；`MobileTabBar` 渲染 `data-tab-style`。CSS 拆为共享布局 + 两形态：classic 满宽贴底，`margin-bottom: env(safe-area-inset-bottom)` 把面板抬出 inset 区——edge-to-edge 下三键区由系统绘制，面板不再铺出空色带（红圈根因），inset=0 环境照旧贴窗底；apple 悬浮圆角 22px、四周缝 `max(5px, inset)`、`shadow-menu`、按钮圆角 17px。设置 → 底部导航栏新增「导航栏样式」segmented（MobileTabBarEditor，样式说明随选中项切换）。
4. **浏览器按钮**：「在浏览器打开」加 `.reader__open`，≤719px 媒体查询 `display: none`（与 tab 栏断点一致；720–760px 侧栏布局保留）。
5. **resume 横幅重设计**：根因 = 旧版 `fit-content` 居中胶囊 + 半透明 `accent-wash` 底，正文从两侧与底下透出；改为通栏不透明面板条：`margin-inline` 负出血与窗格 padding 同步（基础 -28px / ≤760px -18px），`border-bottom: hairline` + `shadow-card`，文字 accent-deep。**关键坑：Chromium 的 sticky 钉住基准含 padding-top**（实测 `top: 0` 时钉在 paneTop + padding-top，且 margin-top 不影响钉住位置、只影响阈值）——`top` 取窗格 padding-top 负值（-20px / -14px）后钉住偏移归零，顶部不漏滚过的正文（滚动 +200 后 bannerTop−paneTop=0 实测）。`reader-resume--error`（另存为失败提示）复用同款横条只换危险色。
6. **验证**：tsc + vite build 绿；e2e 全量 **184 passed**（基线 181 +3：竖轨不渲染、移动端按钮隐藏、「apple 默认悬浮缝 ≥4px / 切 classic 满宽贴底 + localStorage 落盘」两例；resume 测试补 backgroundColor alpha=1 不透底断言）；mock 截图：桌面宽、移动 apple/classic、钉住态。实测 apple 样式 bar x=5/width=380/圆角 22px。
7. **待真机验收**（用户决定跳过，debug APK 已构建）：vivo 上看 classic 栏面板止于三键区上缘、apple 栏悬浮于 inset 区上方；横幅在真机 DPR 3.5 下齐顶。
8. **真机验收**（vivo V2425A，debug 包 CDP，inset-top=inset-bottom=42px 实测）：首跑 15 项检查 13 PASS——阅读页五项全绿（竖轨 `.reader-progress-rail` count 0、浏览器按钮 count 0、横幅通栏宽=窗格宽、backgroundColor alpha=1、钉住偏移 0）；2 FAIL 同根因：classic/apple 面板底距屏底均 84px（应为 42px）。**新根因**：≤719px 块覆盖了 `.app-shell` 的 `height: 100dvh` 但漏覆盖 base 的 `max-height: calc(100dvh - env(safe-area-inset-top))`——续八转 edge-to-edge（透明状态栏）后布局视口已是全屏，该 42px 减法多余，外壳被钳到 758px、底部多一条背景空带（这也是用户红圈空带的完整构成）。修复 `max-height: 100dvh` 后重装复测：apple 悬浮（x=5、宽 350、圆角 22px、底缝=42=inset）、classic 满宽面板底=三键区上缘（gap=42）全绿；设置切换落盘并还原 apple。验收后重打 release 包恢复设备。

## 2026-11-25 图片代理 Pro 客户端接入：loopback 登录、设备密钥、设置页登录态（v9auth，部分待真人登录）

1. **服务端 loopback 回跳**（`deploy/virgo-auth/cmd/virgo-auth/main.go`）：`/auth/login?client=loopback&port=N&state=S` 把「回跳目标」存进 10 分钟 `HttpOnly; Secure; SameSite=Lax` cookie（`virgo_login_client=loopback|N|S`），`/auth/callback` 于登录成功后 302 到 `http://127.0.0.1:N/auth?ticket=…&state=…`。校验：端口 1024–65535、state 只允许 `[A-Za-z0-9_-]` ≤64、回跳主机固定 `127.0.0.1`（`clientCallbackURL` 再做一次端口校验）。`client=desktop` 继续走 `CLIENT_SCHEME`（`virgo://auth`），`client` 缺省/未知回 JSON。
2. **Go 单测**（新增 `cmd/virgo-auth/main_test.go`，12 例）：`parseLoginClient` 表驱动（web/desktop/loopback 正常、端口 80/70000/缺失/非数字、state 含 `|`/过长/为空）、cookie 编解码往返（含手工改坏的值不得解析成 loopback）、`clientCallbackURL`（loopback 主机与 state 回送、端口 0/22/1023/65536 拒绝、desktop scheme 前缀、未配置 scheme 回 JSON、web 回 JSON）。`go test ./...` → `ok virgo-auth/cmd/virgo-auth`。
3. **部署与公网实测**：镜像 `ccr.ccs.tencentyun.com/sumery/virgo-auth:202611250948-loopback`（node4 docker build + push，digest `sha256:a1e97719…`），`helm upgrade -n virgo` revision 5，rollout 成功，Pod 1/1 Running，日志「绑定表落 PostgreSQL」。公网：`GET /auth/login?client=loopback&port=53001&state=abc_123` → 302 到 Casdoor，`set-cookie: virgo_login_client=loopback|53001|abc_123; Path=/; Max-Age=600; HttpOnly; Secure; SameSite=Lax`；`port=80` → 400 `{"error":"bad_client","message":"loopback 端口不合法（须在 1024–65535）"}`；`client=desktop` → 302 且 cookie=`desktop`。
4. **Rust 客户端**（新增 `apps/desktop/src-tauri/src/auth.rs`，~1300 行含测试）：P-256 `SigningKey`（`p256` 0.14）+ 32 字节随机标量；SPKI 公钥与 ASN.1 DER 签名；设备证明原文 `sub\nPOST\n/v1/refresh\nts\nnonce`；activate/refresh/unbind 用 `reqwest::blocking`；loopback 监听（`TcpListener` 非阻塞轮询 300s、`state` 比对、静态 HTML 回复不回显票据）；后台刷新线程（启动即补、每 10 分钟检查，`TOKEN_MARGIN_SECS=300`）。令牌只在内存，`proxy_config()` 供 `reading_*` 使用；显式 `imageProxyBase/Token` 参数优先（测试/排障）。
5. **密钥存储**：macOS 走 `/usr/bin/security`（`add-generic-password -U` / `find-generic-password -w` / `delete-generic-password`，进程身份固定，未签名构建重建不弹授权框——`macos_keychain_store_round_trips` ignored 测试实测通过；已知代价：`-w` 把 base64 私钥放进 argv 几毫秒，同一用户可 `ps` 看到，读入时同样，未来换 Security framework 再消）；Android 由 Kotlin `KeystorePlugin`（`gen/android/app/src/main/java/com/sumery/virgo/KeystorePlugin.kt`）用 Keystore 里不可导出的 AES-256-GCM 密钥把 PKCS#8 加密成 `iv.密文` 落盘；Windows/Linux 暂为 0600 文件（单测断言 mode 0600）。
6. **Rust ↔ Go 交叉验证**：`go_compat_vector` 打印 Rust 的 SPKI 公钥与 DER 签名，Go 侧 `x509.ParsePKIXPublicKey` + `sha256` + `ecdsa.VerifyASN1` 返回 `verify: true`；服务端受控 E2E（用 k8s Secret 的 `state-secret` 自签合法票据、跳过 Casdoor）`VIRGO_TEST_TICKET=… cargo test -p todo-desktop --lib live_activate_refresh_unbind -- --ignored`：激活 200 → `proxy_config()` 有令牌 → 设备证明刷新 200 → 解绑 200 且本机私钥被删；Pro 令牌 `https://virgo-img.apikv.com/img?url=pbs.twimg.com/media/HW0lFRKbsAA9c9z.jpg` → 200 / 140459 B / 1.69s（`file` 认作 JPEG 1200×480）。测试期间在 `virgo_auth` 产生的 `e2e-rust*` 绑定/解绑/nonce 行已用 `psql` 清零（三表各 0 行）。
7. **前端**：`appSettings.ts` 删 `imageProxyBase/imageProxyToken`（旧档的这两个键在 normalize 时被丢弃）；`reading.ts` 不再回调传代理参数；新增 `lib/auth.ts`（`auth_status/auth_start_login/auth_refresh/auth_unbind` + `auth://changed` 订阅 + 浏览器 mock）与 `hooks/useAuth.ts`；`SettingsDialog` 的图片代理组改为登录态（未登录 CTA、登录中「等待浏览器登录…」、已登录账号/设备/订阅/绑定时间/令牌剩余、刷新、二次确认解绑 + 24h 冷却提示），样式 `.settings-auth*`。
8. **Android**：`tauri-plugin-deep-link` 2.6.3 + `tauri.conf.json > plugins.deep-link`（desktop `schemes:["virgo"]`、mobile `scheme:["virgo"]`）；`setup` 里 `app.deep_link().on_open_url(...)` → `auth::handle_deep_link`；Android 打开浏览器用 `tauri-plugin-opener`（桌面端仍走 `open`/`cmd start`/`xdg-open`，`open_web_url` 在 Android 上没有可执行文件）。插件按行把 intent-filter 插到**每个** `</activity>`（本应用有 `ShareReceiverActivity`，会误吞 `virgo://` 登录回跳），`gen/android/app/build.gradle.kts` 加 `pre*Build` 钩子把非 MainActivity 的那段自动生成块删掉；`aapt2 dump xmltree … AndroidManifest.xml | grep -c 'scheme="virgo"'` = **1**（修复前为 2）。APK `app-universal-release-signed.apk` 20.4 MB，`classes.dex` 含 `KeystorePlugin` 与 `OpenerPlugin`，`cargo check --target aarch64-linux-android` 绿。
9. **上线前收紧**：node4 `/srv/virgo-imgproxy/tokens.json` 备份后改为 `{"tokens": []}`（移除 `devtoken`，热加载无需重启）；同一 URL 用 `Authorization: Bearer devtoken` → 401 `unknown token`，Pro 令牌 → 200。`virgo_auth` 与 imgproxy 之外无临时资源残留；`kubectl get pods -A | grep Terminating` 为空。
10. **门禁**：`go test ./...` 绿（device/token/cmd 全 `ok`）；`cargo test -p todo-desktop --lib` 30 passed + 3 ignored（其中 1 个为真实网络 E2E）；`cargo clippy --workspace --all-targets -- -D warnings` 绿；`tsc -b`/`vite build` 绿；Playwright 全量 **187 passed / 16 skipped**（新增 `e2e/auth.spec.ts` 2 例：登录态替换手填字段且 localStorage 无令牌键、二次确认解绑回到未登录）；`./scripts/e2e-web.sh` **15 passed**（顺带修了 3 例窄屏用例：640px 下入口已从侧栏「象限」改为「我的 → 设置 → 更多视图」，是 A′ 底部栏改版遗留的陈旧路径）；`cargo run -p todo-cli -- contract check` → `contract ok`；**首轮** `cargo test --workspace` 出现 1 例失败（`tests/sync.rs::sync_roundtrip_between_local_store_and_server`，固定端口 18127 的 `virgo-sync` 子进程首次起服竞态），单独重跑与整轮重跑均绿，属既有 flake（`TODO.md` `onfv6x` 同族，未在本段改动）；桌面二进制 `target/debug/todo-desktop` 冷启动 25s 无 panic（print `tauri-debug app_*_dir`，无 `auth.json` 属未登录预期）。
11. **未覆盖（下次验）**：①Casdoor 应用 `redirectUris` 是否已注册 `https://virgo-auth.apikv.com/auth/callback`——需要 admin token 读 `get-application`，真人登录才能最终确认（Casdoor 在 authorize 阶段不校验）；②Android 真机（无设备连接）：装 signed APK、完成登录、`virgo://auth` 回跳、Keystore 密文落盘 `files/.todo/device.key.enc`、X 长文图片落盘；③imgproxy 不校验设备证明，12 小时内令牌可拷到别处使用（`TODO.md` `f8tokn`）；④Windows/Linux 私钥保护（`TODO.md` `k9dpae`）。

## 2026-11-26 图片代理 Pro 真人登录：Casdoor 角色判定修复 + Android 真机全链路（v9auth / q7andr）

1. **Casdoor 复核**（admin token 读 `admin/virgo-todo`）：`clientId=9e0cec1ddffbd6777d7f`（与 k8s secret 一致）、`redirectUris` 已含 `https://virgo-auth.apikv.com/auth/callback`（另有旧入口 `http://localhost:9000/callback`，建议删）、`grantTypes` 含 `authorization_code`、`cert=virgo-todo`。`GET /api/get-groups?owner=lens` 只有 `beta-free`/`beta-pro`，没有 `virgo-pro` 组；用户 `admin_01` 的 `groups=[]`、`roles=["admin","customer","virgo_pro"]`，userinfo 返回 `groups: null` + `roles: [...]`。
2. **Pro 判定 bug 与修复**（`deploy/virgo-auth`）：原 `isPro` 只遍历 `p.Groups`，`lens/virgo_pro` 配置在 `PRO_ROLE` 里但 roles 从未被读取，导致有 `virgo_pro` 角色的真人账号登录后 403 `not_pro`。修复：`oidc.Profile` 增 `Roles []string`；`isPro` 遍历 `append(Groups, Roles...)`；新增 `proClaimMatches`（大小写不敏感，允许一边 `owner/name` 全名、一边短名，两个全名必须同 owner）。新增 `TestProClaimMatches`（8 例）与 `TestIsProReadsGroupsAndRoles`（4 例），`go test ./...` 全绿。镜像 `ccr.ccs.tencentyun.com/sumery/virgo-auth:20261125121503`（digest `sha256:3ee60044…`），helm revision 7，新 Pod 12:20:01Z 起。
3. **Android release 包三处真机 bug**（只有 R8 + 真机才暴露）：
   - **R8 改名插件方法**：`classes.dex` 里 `KeystorePlugin` 的 `seal`/`unseal` 被裁成 `a`/`d`，Rust 报 `No command seal found for plugin com.sumery.virgo.KeystorePlugin`，激活失败。`gen/android/app/proguard-rules.pro` 增 `-keep class com.sumery.virgo.KeystorePlugin { *; }`、两个 InvokeArg 参数类、`-keepattributes RuntimeVisibleAnnotations`；重建后 dexdump 可见 `seal`/`unseal` 原名。
   - **Android HTTPS panic**：`reqwest` 默认 `rustls-platform-verifier`，本包未附 JVM 组件，首个请求即 `panicked ... Expect rustls-platform-verifier to be initialized`（logcat `RustStdoutStderr` 可见），激活线程挂掉。`auth.rs` 改用 `todo_core::tls::http_client_builder()`（Android 用随包 webpki 根证书）；为此 `crates/todo-core/src/lib.rs` 的 `tls` 改为 `pub mod`。同时把后台错误接进界面：`useAuth` 把 Rust `status.error` 提到 `auth.error`（激活失败发生在后台线程，原来界面只显示「未登录」，看不到原因）。
   - **重启后私钥读不出**：`AuthState::new` 在 `.manage()` 阶段就 `store.load()`，而 Android Keystore 插件在 Tauri `setup` 里才登记，构造期 `unseal` 必失败 → 重启后「设备私钥不在本机」。改为惰性：`load_key()` 首次用到才读；`sign()` 只 load 绝不生成（避免换钥毁绑定）；`public_key()` 才生成。
4. **真机实测**（vivo V2425A / Android 17，signed release APK，`pm install -r` 成功）：
   - 受控票据（k8s `state-secret` 自签、`am start -a VIEW -d virgo://auth?ticket=…`）：激活 200，`device_bindings` 出现 `android-verify-1795607571`/`Android`；设置页显示账号/设备/Pro 有效/绑定时间/「已启用 · 令牌剩余约 12 小时」；点「刷新令牌」后 `proof_nonces` 新增行；force-stop 重启后账号恢复、启动自动 refresh 成功（新 nonce `9IKGm0FS…`），无「私钥不在本机」；两步确认解绑 → 绑定删除、`device_unbinds` 一行、界面回未登录。测试行（`android-*`）随后从三表清零。
   - 真人登录：非 Pro 账号 → 403 `not_pro`，界面「这个账号不是 Pro 订阅」，不写绑定行；`admin_01` 在服务端修好后再登录 → 激活 200，`device_bindings` 写入 `ca8ceec3-3345-48ce-b2db-40afe710eb69`/`Android`（05:15:26Z），设置页「Pro 有效 · 令牌剩余约 12 小时」，点刷新后 `proof_nonces` 新增一行（05:16:08Z）。
5. **未完成 / 阻塞**：`https://virgo-img.apikv.com` 当前无响应——TLS 握手与 HTTP/2 流正常，但 Pangolin 不再转发到 node4（curl 无响应直到超时）；node4 本机 `127.0.0.1:8765/healthz` 返回 `{"ok":true}`，imgproxy service active，newt websocket 已连（siteId 16，重启/关 ping 重连均无效），故判断是 Pangolin 侧 resource→site 关联或站点状态，需要控制台/DB 权限才能修（已记入 README 待办与 TODO）。因此「手机阅读一篇 X 长文确认图片落盘」未验（同时手机上的 25 篇阅读库没有 X 文章）。imgproxy 仍只验令牌不验设备证明（`f8tokn`）、Windows/Linux 私钥保护（`k9dpae`）。

## 2026-11-26 设备证明落地（f8tokn）+ Casdoor 对象 + 图片域根因（v4imgd）

1. **f8tokn（imgproxy 校验设备证明）**：
   - 服务端 `deploy/virgo-auth`：`token.Claims` 增 `dpk`（设备 P-256 公钥，SPKI base64），`Issue` 多一个 `devicePub` 参数，activate / refresh 都把请求里的公钥写进令牌；`go test ./...` 全绿（token 包测试同步更新）。
   - `deploy/imgproxy`：新增 `verify_device_proof(claims, method, path, headers)`——带 `dpk` 的令牌必须附 `X-Virgo-Ts` / `X-Virgo-Nonce` / `X-Virgo-Sig`，签 `GET\n{path}\n{ts}\n{nonce}`，`cryptography` ECDSA-P256 验签，±300s 时间窗，nonce 一次性（TTL 表，4096 条上限），缺头/过期/重放/签名错/公钥坏分别返回原因；无 `dpk` 老令牌路径不变。
   - 客户端：`crates/todo-core::reading` 的 `ImageProxyConfig` 增 `pro` / `proof`、`ProxyProof`、`ProofSigner`、`proxy_headers`、`request_target`；Pro 令牌改发 `X-Virgo-Token`——**旧实现发 `Authorization: Bearer`，而 imgproxy 只从 `X-Virgo-Token`/`?vgt=` 读，Pro 取图必然 401**，本次一并修正；证明头按请求逐签。`apps/desktop/src-tauri/src/auth.rs::proxy_config` 用设备私钥签 `GET\n{path}\n{ts}\n{nonce}`（拿不到私钥就不带证明，imgproxy 会拒）。
   - **实测**（node4 上用新代码起 18765 端口，真实令牌 + node4 生成的 P-256 测试键）：有效证明 → 200 / 12302 B JPEG；同一 nonce 重放 → 401「设备证明重复使用」；篡改 DER 签名 → 401「设备证明签名不对」；无 `dpk` 令牌 200；无令牌 401。
   - 测试：`deploy/imgproxy/tests/test_device_proof.py` 7 例全过（node4 上跑，Mac 无 `cryptography`）、`todo-core` 新增 2 例（`request_target_keeps_path_and_query_without_host`、`proxy_headers_follow_token_kind`）全过、Go token 测试全过。
   - **未部署**：远端 imgproxy/virgo-auth 仍是旧版。上线顺序必须先发客户端（旧令牌无 `dpk`，多发的证明头会被旧代理忽略），再上线带 `dpk` 的服务端与新 imgproxy；客户端需重打 APK/桌面包。

2. **Casdoor 对象（用 admin token 补齐）**：
   - 新建 `lens/virgo-pro` 组（Physical）、`lens/virgo-todo` 定价页的 schema 校验通过；`lens/virgo_pro` 角色（display「Virgo Pro」）与 `lens/virgo-pro` 套餐（1 个月 / 29 CNY / role=virgo_pro）确认存在；定价页 plans=[virgo-pro]、application=virgo-todo。
   - `admin/virgo-todo` 应用：`redirectUris` 收敛为唯一 `https://virgo-auth.apikv.com/auth/callback`（旧 `http://localhost:9000/callback` 已删），`cert=virgo-todo`。
   - `casdoor-setup.sh` 修三个坑：默认 `REDIRECT_URI` 原误写成 `virgo-img.apikv.com`；脚本会回填 localhost 入口；Casdoor 的「用户名,令牌」`Authorization` 在 role/group 端点返回 `Unauthorized operation`，改 `Bearer` 后全通，并补建组步骤、`update-application` 带 `?id=`。

3. **v4imgd 根因（图片域回源中断）**：不是 Pangolin 配置错——resource 92 存在（`virgo-img.apikv.com` → site node4 `127.0.0.1:8765`，enabled/approved），Traefik 也把请求转给 `100.89.128.32:59023`（access.log `OriginStatus 499`、`Duration 9.95s`）。断在数据面：node4 向 node3:51820 发 WireGuard handshake initiate，node3 tcpdump 能看到 init 与回包，**node4 eth0 收不到任何入站 UDP**；node3 → node4 公网 IP 171.105.167.193 的 ICMP 100% 丢包；node4 本机 ufw/iptables/nft 均放行。结论：node4 云侧 NAT/安全组未放行入站 UDP（51820/21820）。需用户在云控制台放行（或加 UDP 端口映射）；恢复判据 `https://virgo-img.apikv.com/healthz` = 200。

## 2026-11-26 k9dpae：Windows / Linux 私钥保护改用系统凭据库（本轮）

1. **实现**：`apps/desktop/src-tauri/src/auth.rs` 的 `SecretStore` 新增 `#[cfg(any(windows, linux))] DesktopKeyring { service, account, fallback }`：
   - 读：`keyring::Entry::get_secret()`；`NoEntry` → `Ok(None)`；其他错误（无 DBus / 无 keyring 守护 / Credential Manager 不可用）回退读 `fallback` 文件。
   - 写：`set_secret(base64(pkcs8))`，成功后删回退文件；失败则 `write_private_file(fallback, ...)`（mode 0600，Unix）。
   - 清：`delete_credential()` + 删回退文件，幂等。
   - 依赖：`[target.'cfg(any(target_os = "windows", target_os = "linux"))'.dependencies] keyring = { version = "3", features = ["windows-native", "sync-secret-service", "crypto-rust"] }`。
2. **验证**：macOS 主机无法整包交叉检查（aws-lc-sys 需要 `windows.h`，Linux target 因网络拿不到 `rust-std`；node4 无 Rust 工具链）。用最小 crate 复刻同一段 keyring 调用，`cargo check --target x86_64-pc-windows-msvc` 通过（keyring 3.6.3 + windows-sys 0.60.2），即 Windows 侧的 API 用法可编译；Linux 走同一 API 面，但未在该目标编译。
3. **未实测**：Windows / Linux 运行时路径（登录 → 重启 → 刷新 → 解绑、无 DBus 时回退 0600 文件）；macOS 与 Android 分支 cfg 关闭，行为不变，`make check-quick` 绿（124s）。
4. **v4imgd 复查（仍未恢复）**：23:30 在 node4 抓包仍是只有 `10.4.0.5:* → 193.112.22.183:51820` 的 WG initiate、没有入站 UDP 回包；`https://virgo-img.apikv.com/healthz` 仍 `000`。等用户在 node4 云控制台放行入站 UDP 51820/21820（或加端口映射）。
5. **本轮第二阶段（2026-11-27 00:00 前后）**：新版 imgproxy **已部署到 node4**（旧文件备份 `/root/imgproxy.py.bak-20261126`，`systemctl restart virgo-imgproxy` 后 `{"ok":true}`）。生产端口实测：`dpk` 令牌 + 有效证明 → 200 / 12302 B JPEG；`dpk` 令牌不带证明 → 401「缺少设备证明」；无 `dpk` 旧令牌 → 200（向后兼容）；同一 nonce 重放 → 401。另做跨实现验签：Rust `proof_signer` 生成的 P-256 DER 签名（`apps/desktop` 单测 `print_proof_for_cross_check`，`--ignored`）交给 node4 的 `cryptography` 验证通过，说明客户端签名与 imgproxy 验签的消息格式/编码一致。`virgo-auth` 的 `dpk` 签发**尚未部署**（按「先客户端、后服务端」顺序，等客户端发版后一起上）。仍缺：真机上「登录 → 阅读含图文章 → 图片落盘」端到端（被 v4imgd 卡住）。
6. **本轮第三阶段（2026-11-27 00:0x）**：`virgo-auth` 新版上线——镜像 `ccr.ccs.tencentyun.com/sumery/virgo-auth:20261126234900`（digest `sha256:76d04b98ee4bc631859be27b57a8f52b6b65b34aef924b59a11c69620eff1a20`），`helm upgrade` revision 8，Pod `virgo-auth-7c49ffd499-ktqnq` READY，`/auth/login`（web 与 loopback）均 302。用 k8s `virgo-auth-env/state-secret` 自签票据激活一台测试设备：`/v1/activate` 200，令牌 payload 里 `dpk` 存在且与请求的 SPKI 公钥逐字节一致；再用该令牌 + P-256 证明请求 node4 新版 imgproxy（127.0.0.1:8765）→ **200 / 12302 B JPEG**。测试绑定与 nonce 已从 PG 清零（现存 1 条真实 `admin_01` 绑定 + 1 条 nonce）。Android 新 APK 已构建并签名（`apps/desktop/src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-signed.apk`，20.4 MB，debug keystore），但 adb 当前无设备，未安装/未实测。
## 2026-11-27 v4imgd 修复：node3-local newt + 反向 SSH 隧道（公网 200 实测）

1. **根因**：node4 在 NAT 后面，只映射了 SSH（公网 `170.106.184.3:34126` → node4:22），没有 UDP DNAT。node4 的 newt 与 gerbil 的 WireGuard（UDP 51820/21820）只有出站 initiate，回包永远到不了 node4；node3 侧 tcpdump 能看到 init 与回包。node3 自己到 `pbs.twimg.com` 返回 000，所以 imgproxy 不能落在 node3。
2. **修复**：用户把 Pangolin resource 92 的 target 从 site node4（16）改到 `node3-local`（15，127.0.0.1:8765，internalPort 47041，authToken）。我补了 node4 → node3 的反向 SSH 隧道（node4 主动连 node3 映射端口 34125；systemd `virgo-img-tunnel`，`ssh -N -R 127.0.0.1:8765:127.0.0.1:8765`，Restart=always），把 node4 的 imgproxy 暴露到 node3 的 127.0.0.1:8765。
3. **过程失误与回滚**：我一度把 target 改成 site 1（`name=node1, type=local`），Traefik 生成 `http://127.0.0.1:8765` 后全站 502（Traefik 在容器网络里，127.0.0.1 是它自己的 loopback）。改前备份了整库（`/root/pangolin-db-before-virgo-img-target-*.sqlite`）与 target 行（`/root/virgo-img-target-backup.json`），已恢复为用户的 site 15 配置。
4. **公网实测**：`https://virgo-img.apikv.com/healthz` 200（连测 3 次）；无令牌取图 401 `unknown token`；受控票据激活（`/v1/activate` 200，令牌带 `dpk`）+ P-256 证明从公网取图 → 200 / 12302 B JPEG。测试绑定与 nonce 已清零。
5. **旁路修复**：node4 磁盘曾被 `/tmp/newt-dbg2.log`（我的 DEBUG 实例）写到 32G 占满（100%），另有 2 个多余 newt 进程；已杀掉并清理，磁盘回到 21%，只保留 systemd 的 newt。
## 2026-11-27 q7andr 网络排查（真机 vivo V2425A / Android 17，`10AEB72BCN000EJ`）

1. 手机浏览器实测：`https://virgo-img.apikv.com/healthz` → 渲染 `{"ok": true}`（200，图片代理从手机可达）；
   `https://x.com/…` 停在「正在努力加载」，`https://api.fxtwitter.com/i/status/1`、`https://cdn.syndication.twimg.com/tweet-result?id=1&token=x`、`https://pbs.twimg.com/profile_images/…jpg` 全部「网页打不开，请检查网络」。
   结论：正文接口与图片 CDN 在这张网络上都被挡，只有 virgo-img 可达；X 长文导入在这一网络下不可行。
2. 新 APK 安装后登录态保持（账号 `ca8ceec3-…`、Android、Pro 有效、绑定 2026/11/26 13:15），「刷新令牌」成功并新增 `proof_nonces` 行（`16:15:08Z`，nonce `ef4JtKpV…`）。
3. 重装后应用丢了项目目录（首屏为「选择项目目录」引导），收件箱的「打开文件 / 批量导入」点击无反应（应用处于只读态）；已把一篇合成 HTML（含真实 `pbs.twimg.com` 图片地址）推到 `/sdcard/Download/x-article-test.html` 备用。待用户在应用内重新选择项目目录后，可用该文件验证「导入 → 图片经 Pro 代理落盘 → 飞行模式仍可见」；真正的 X 长文验收还需手机切到可访问 X 正文接口的网络。
## 2026-11-27 q7andr 应用侧排查（同一台真机）

1. 重装新 APK 后应用进入无项目态（首屏「选择项目目录」引导）。在「目标」空态与「收件箱」工具行上点「选择项目」「打开文件」「批量导入」，界面均无反应（`mCurrentFocus` 始终是 MainActivity，没有 SAF picker）；同一屏的底部导航与「开始阅读」可正常响应，说明 WebView 的点击链路正常，是这几个 CTA 被应用状态禁用或处理函数抛错。
2. `App.tsx` 的只读判定是 `serverReadOnly = transportCapabilities()?.writable === false`（来自同步服务端下发的设备能力）。当前这台手机极可能被同步服务标记为**不可写设备**，于是「新增/导入/选择项目」全被禁用。待确认：把该设备在同步端改成可写角色，或在应用里找到角色开关。
3. 手机没有安装任何 VPN/代理类应用（`pm list packages` 只有系统 `vpnservice`/`vpndialogs`），因此 `x.com`、`api.fxtwitter.com`、`cdn.syndication.twimg.com` 都不可达；`pbs.twimg.com` 同样不可达，只有 `virgo-img.apikv.com` 可达。
4. 已准备 `/sdcard/Download/x-article-test.html`（合成文章 + 真实 twimg 图片地址）与 `/sdcard/Documents/VirgoSmoke/TODO.md`（烟雾测试项目），等设备可写、项目可选后即可验证「导入 → Pro 代理取图落盘 → 飞行模式仍可见」。
## 2026-11-27 真机二轮：Android 目录/文件选择缺口（q7andr / a2pick）

1. **修好一个真 bug**：`todo-core` 的 `WorkspaceStore::global()` 依赖 `dirs::home_dir()`，Android 沙箱里为 `None`，界面报「工作空间注册表不可用：无法确定用户主目录」。在 `apps/desktop/src-tauri/src/lib.rs::run()` 启动时（`#[cfg(mobile)]`）把 `TODO_WORKSPACE_STORE` 指到 `mobile_data_dir()/.todo/workspace`；重装 APK 后工作空间页正常显示「默认工作空间 / 添加项目」，不再报错。
2. **目录选择缺失**：用键盘焦点 + Enter 触发「添加项目」，应用内联报错 `Folder picker is not implemented on mobile`——Tauri dialog 插件在移动端不实现目录选择，项目根目录无法选。
3. **文件选择 URI 不兼容**：键盘触发「打开文件」后系统文件选择器能打开（`DocumentsUI`），选中 `/sdcard/Download/x-article-test.html` 后返回 `content://com.android.providers.downloads.document/…`；应用的 Rust 侧按路径 `File::open`，报 `I/O error for content://…: No such file or directory (os error 2)`。
4. **图片代理在手机上可用**：手机浏览器打开 `https://virgo-img.apikv.com/img?url=pbs.twimg.com%2Fprofile_images%2F1683325380441128960%2FyRsRRjGO.jpg&vgt=<服务端 Ed25519 令牌>`（令牌无 `dpk`，走旧静态令牌路径），页面直接渲染出 400×400 的 X 图标 —— 手机网络 → virgo-img → node3 隧道 → node4 imgproxy → twimg 整条链路在真机上成立。
5. 手机没有 VPN/代理类应用；`x.com`、`api.fxtwitter.com`、`cdn.syndication.twimg.com` 都不可达，X 长文正文抓取在这张网络下无法进行。
## 2026-11-27 a2pick 文件部分：Android content:// 导入桥（实现，待真机验证）

1. Kotlin 插件 `apps/desktop/src-tauri/gen/android/app/src/main/java/com/sumery/virgo/UriPlugin.kt`：`@Command read(uri)` 用 `ContentResolver.openInputStream` 读出字节，`OpenableColumns.DISPLAY_NAME` 拿显示名，返回 `{data: base64, name}`；注册名 `virgo-uri`，proguard 保留 `UriPlugin`/`ReadUriArgs`。
2. Rust `apps/desktop/src-tauri/src/uri.rs`：`materialize(path)` 在 Android 上把 `content://` 读成字节、写入 `TMPDIR`/应用私有目录（文件名清洗，默认 `import.html`），返回 `ImportSource { path, temporary }`；上限 64 MB。`reading_import_file` 先 `materialize` 再 `import_local_file`，成功后删除临时文件；非 Android 直接原样返回路径。
3. 构建：`tauri android build --target aarch64` 成功，APK 已签名（20.4 MB，08:32）。**未安装**：adb 设备在构建完成后掉线（`adb devices` 空），等待重连。
4. 待真机验收：安装后走「收件箱 → 打开文件 → Downloads/x-article-test.html」，预期不再报 `I/O error for content://…`，文章进入收件箱；再确认图片经 `virgo-img` 代理落到本地（飞行模式下仍可见）。
## 2026-11-27 a2pick 文件桥真机验证（vivo V2425A / Android 17，`10AEB72BCN000EJ`）

1. 新 APK（08:46:32 安装，`lastUpdateTime` 已确认）走「收件箱 → 打开文件」（键盘焦点 + Enter 拉起 `DocumentsUI`，在「下载」里选 `x-article-test.html`）→ 导入成功，收件箱 25 → 26，标题「X 长文（本地导入测试）」，正文完整；`I/O error for content://…` 不再出现。
2. 第二份更长、含 `<img src="https://pbs.twimg.com/…">` 的 HTML（`x-article-test2.html`，1938 字节）同样导入成功，收件箱 26 → 27，标题「X 长文（代理取图验收 B）」；但正文里没有图片，node4 imgproxy 当日计数为空 —— readability 提取把 `<img>` 丢掉了，`localize_images` 根本没有拿到图片地址，代理没有被调用。
3. 尝试用局域网页面强制走「抓取 → 提取 → 本地化图片」：Mac 上起 `python3 -m http.server 8123`（`192.168.3.220`），手机同网段可达（浏览器能打开页面），但应用在收件箱粘贴链接后直接拒绝：**`不能抓取本机或内网地址`**（SSRF 防护）。
4. 结论：`a2pick` 的文件一半在真机上成立；图片经代理落盘还差一个「公网可达、正文里带 twimg 图片」的文章或真 X 长文。X 正文接口在这张网络上仍不可达，需要 VPN 或换网络。
## 2026-11-27 Mac 端真实验收：X 长文经 virgo-img 取图落盘

两个默认忽略、用环境变量开启的真实网络测试（`crates/todo-core/src/reading.rs`）：

1. `virgo_proxy_localizes_x_image_end_to_end`（`VIRGO_PROXY_TOKEN`）：构造一篇带真实 `pbs.twimg.com` 图片的正文，直连 X 图床失败后回退 virgo-img，落盘 `images/<id>/1.jpg` = **12302 字节**；node4 imgproxy 计数出现 `pro:mac-e2e`。
2. `x_status_article_localizes_images_through_proxy`（`VIRGO_PROXY_TOKEN` + `VIRGO_ARTICLE_URL`）：用真 X 长文 `https://x.com/NASA/status/2051361508181856362`（NASA「Artemis II」四图贴）走 `store.add` → fxtwitter 取正文、图片回退 virgo-img：

```
title=Start your week with some new photos from Artemis II! images=4 bytes=3223439
file=…/images/<id>/1.jpg size=843848
file=…/images/<id>/2.jpg size=1136676
file=…/images/<id>/3.jpg size=399067
file=…/images/<id>/cover.jpg size=843848
```

   正文 `content_html` 已引用 `images/…` 本地文件；node4 imgproxy 当日计数 `pro:mac-e2e: requests=4, bytes=6962208`。整条链（X 正文 → 图片地址 → 直连失败 → virgo-img 回退 → 本地落盘）在 Mac 上成立，且本机直连 `pbs.twimg.com` 是 000，回退路径确凿。

说明：这两个测试用 dpk-less 的 Pro 令牌（`plan=pro`、`hosts=pbs.twimg.com,abs.twimg.com`），服务端只校验令牌签名，因此不依赖设备证明；设备证明那一半由 `f8tokn` 的 imgproxy 测试覆盖。
## 2026-11-27 Windows 登录失败修复：cmd 把回跳 URL 的 `&` 当命令分隔符

1. **现象**：Windows 测试机上点登录，服务端返回 `bad_client` / `loopback 端口不合法（须在 1024–65535）`。
2. **根因**：桌面端登录用 loopback 回跳（`/auth/login?client=loopback&port=<p>&state=<s>`）。Windows 上打开浏览器走 `cmd /C start "" <url>`，`cmd` 会重新解析命令行，未加引号的 `&` 被当成命令分隔符，浏览器实际只打开到 `?client=loopback`，`port` 与 `state` 丢失；服务端 `strconv.Atoi("")` 失败 → `bad_client`。
3. **修复**：`apps/desktop/src-tauri/src/lib.rs::open_web_url` 的 Windows 分支改用 `CommandExt::raw_arg` 把整条命令行原样交给 `cmd`，并给 URL 加引号、把 `"` 转义成 `%22`；抽出 `windows_start_command_line()` 便于断言。新增单测 `windows_start_command_line_keeps_query_ampersands`（`&port=50123&state=abc` 保持完整、引号被转义）。
4. 重新构建 Windows 产物：`Sumery Virgo_0.1.1_x64-setup.exe`（7,162,076 字节，SHA-256 `245a258bbf3547d9f80f6b5da920256d3e2eaebea084f98773a7365b6aa27fc8`）、`virgo-msix-kit.zip`（9,948,901 字节，SHA-256 `a819e7a81ce42b619e2160af5b37874fda199570e17edd886406f73c256fd1b1`）。
## 2026-11-27 Windows 验收（用户实测）

用户在新构建的 Windows 包上完成验收：NSIS 安装包可安装启动，登录（loopback 回跳）不再报 `bad_client: loopback 端口不合法`，Pro 状态与令牌刷新正常，X 文章经 `virgo-img` 取图可用。产物为 `dist/windows/Sumery Virgo_0.1.1_x64-setup.exe`（7,162,076 字节，SHA-256 `245a258bbf3547d9f80f6b5da920256d3e2eaebea084f98773a7365b6aa27fc8`）；MSIX 套件（`virgo-msix-kit.zip`）未在本次验收范围内。
## 2026-11-27 单设备绑定改为「新设备自动挤掉旧设备」（已上线）

1. 代码：`deploy/virgo-auth/internal/device` 的 `Memory.Activate` 与 `PG.Activate` 不再返回 `ErrAlreadyBound`；同账号出现不同公钥时直接覆盖绑定（`bound_at` 重置为当前时间），同一公钥重复激活保持幂等并保留原 `bound_at`。文档注释与 `virgo-auth/README.md` 同步。
2. 单测：`device_test.go` 改为断言「B 激活后绑定变成 B、A 的证明返回 `ErrBadProof`、B 重复激活幂等、再切回 A 同样直接生效」；`go test ./...` 全绿。
3. 部署：镜像 `ccr.ccs.tencentyun.com/sumery/virgo-auth:20261127101745`（digest `sha256:b7bcd8c033f5ad86732ea5d25eb35b057ec2dc82a294b3572dccf8f9ef6255fa`），`helm upgrade` 到 revision 9，`values-prod.yaml` tag 已更新。
4. 生产实测（控制票据，sub `evict-1795746024`）：activate A → 200；activate B → 200；**A 的 refresh → 401 `bad_proof`**；B 的 refresh → 200；PG 只剩一行绑定，`device_name=evict-B`，公钥为 B。测试绑定与 nonce 已删除。
5. 已知边界：令牌是无状态的 Ed25519，被挤掉设备手里的 Pro 令牌在到期前仍可继续取图（最短 12 小时）；重新登录即可抢回绑定。
## 2026-11-27 阅读正文链接：裸链接识别与点击菜单

1. 新增 `apps/desktop/src/lib/links.ts`：
   - `trimUrlTrailing` 去掉 URL 末尾句读（`.,;:!?`、中文标点、括号），URL 自带成对括号时保留结尾 `)`；
   - `splitLinks` 按 RFC 3986 ASCII 字符集切分（`https?://[A-Za-z0-9\-._~:/?#[\]@!$&'()*+,;=%]+`），中文正文里紧接着的「。」或汉字不会被吞进链接；
   - `linkifyBareUrls` 用 TreeWalker 把正文文本节点里的裸 URL 包成 `<a rel="noopener noreferrer">`，跳过已有链接、代码块与文本域。
2. `ReaderView`：正文 `innerHTML` 注入后先 `linkifyBareUrls(body)` 再建标注器；点击 `a[href]` 时对 http(s) 统一 `preventDefault` 并弹出菜单 `.reader-link-menu`（「在浏览器打开」调 `desktop.openExternal`，「复制链接」调 `navigator.clipboard`，复制后 700 ms 自动收起）；Esc、点击菜单外与滚动外均收起。微信内链不再弹 `window.confirm`，与普通外链同一套菜单。
3. 验证：`node --test src/lib/links.test.ts` 7 项通过（裸链接三段切分、中英文句读剔除、括号配对、多链接、非 http 前缀不识别）；`tsc -b` 绿；`make check-quick` 绿（27s）。Playwright：mock 文章（`src/lib/reading.ts` 的 `MOCK_BODY`）尾部追加一条裸链接，新增用例断言裸链接被包成 `<a>`、点击弹出 `.reader-link-menu` 且含两项、Esc 关闭；`reading.spec.ts` 31 passed、`mobile.spec.ts` 14 passed（首次并行跑 mobile 有一条 flake，单跑与二次全量均通过）。
## 2026-11-27 v0.1.2 官网发布（链接菜单三处接入 + Android/Windows 下载）

1. 链接菜单抽成共享 hook `apps/desktop/src/lib/linkMenu.tsx`，阅读页、工作空间文档预览（`ProjectDetailPanel`，内容渲染后 `linkifyBareUrls` + `onClick` 弹菜单）、任务正文（`TaskCard`，命中外链时不再打开编辑器）三处复用；`task-body-markdown.spec.ts` 增加点击外链弹菜单断言。
2. 版本 0.1.1 → 0.1.2（`apps/desktop/package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`，`Cargo.lock` 同步）。
3. 产物（`web/public/dl/releases/0.1.2/`，SHA256SUMS 同目录）：
   - `Sumery-Virgo-0.1.2-aarch64-apple-darwin.app.zip` 9,828,045 B
   - `todo-0.1.2-aarch64-apple-darwin.tar.gz` 5,141,253 B
   - `virgo-0.1.2-arm64-v8a.apk` 20,438,341 B（`versionName=0.1.2`，debug 签名）
   - `Sumery-Virgo-0.1.2-x64-setup.exe` 7,163,086 B（cargo-xwin 交叉编译，未签名）
4. 站点：`web/src/content.zh.mjs` / `content.en.mjs` 更新到 0.1.2，新增 `dl.apk` / `dl.win`、hero「下载 Android 版」按钮与下载表两行平台状态。Cloudflare Pages（`d1a2979b.virgo-overseas.pages.dev`）与 EdgeOne Pages（deployment `dpwjilehuut9`）已手动部署成功；k8s 由 `helm upgrade` 与 ArgoCD 冲突（该 Deployment 归 ArgoCD 管），改由推 GitHub main 触发 `.github/workflows/deploy.yml` 回写 values-prod、ArgoCD 同步。
   实测 EdgeOne 下载（`https://virgo-pages.apikv.com`）：APK 200 / 20,438,341 B，Windows exe 200 / 7,163,086 B，macOS app.zip 200 / 9,828,045 B，SHA256SUMS 200 / 410 B；`/zh/` 与 `/en/` 页面均为 v0.1.2 且含「下载 Android 版 / Download for Android」。
5. 待办：真机烟收（下载 APK → 登录 → 打开文章点链接看菜单 → 在浏览器打开 / 复制链接）。

## 2026-11-27 Android 目录选择与下载目录导出（决策⑧，代码完成，待真机）

1. **方案**：`DECISIONS.md` 决策⑧。项目目录走 SAF `ACTION_OPEN_DOCUMENT_TREE` → 递归复制到 `files/projects/<目录名>/` → Rust 按真实路径打开副本；编辑不回写原目录。导出不再调 Tauri 目录框：Kotlin 原生二选一「下载目录（推荐）/ 选择其他目录…」；Android 10+ 下载目录用 `MediaStore.Downloads` 写 `Download/Virgo/<包裹目录>/`，无存储权限；其他目录用 SAF 树写文件。全程不申请 `MANAGE_EXTERNAL_STORAGE`。
2. **Kotlin**（`apps/desktop/src-tauri/gen/android/app/src/main/java/com/sumery/virgo/UriPlugin.kt`）：新增 `pickProjectDirectory` / `chooseExportTarget` / `publishDownload` / `publishTree` / `openDocument`；复制上限 200 MB / 4,000 文件 / 深度 24，跳过 `.git`、`node_modules`、`target`、`build`、`dist` 等生成目录；创建项目时先在所选目录写 TODO.md（已有则拒绝），再复制。proguard 为新增 Args 类加 keep；R8 后 `classes.dex` 仍含五个命令名。
3. **Rust**：`uri.rs` 增 `ImportedProject` / `ExportTarget` / `PublishedExport` 与五个 `run_mobile_plugin_async` 调用；`lib.rs` 增 `android_pick_project_dir` / `android_open_project_dir` / `android_create_project`；`reading.rs` 增 `reading_export_article_mobile`（暂存应用目录 → 导出包裹 → 发布到下载/SAF → 清暂存）与 `reading_open_exported_mobile`；非 Android 目标给出明确拒绝。
4. **前端**：新增 `lib/platform.ts::isAndroidRuntime()`；`workspace.pickDirectory`、`desktop.chooseAndOpenProject/chooseAndCreateProject` 在 Android 走新命令；`reading.exportArticleMobile` + `openSavedUri`；`useArticleExport` Android 分支不再弹 Tauri 目录框；Android 卡片工具行新增「另存为」按钮（触屏无右键）；提示条在 Android 隐藏「打开目录 / 复制路径」；工作空间与空状态标注「手机内副本，不回写原目录」。
5. **验证（本机，实际命令）**：`pnpm --filter @todo/desktop typecheck` 绿；`pnpm --filter @todo/desktop build` 绿（JS 650.60 kB / CSS 166.52 kB）；`cargo check -p todo-desktop` 绿；`cargo check -p todo-desktop --target aarch64-linux-android` 绿；`cargo clippy -p todo-desktop --all-targets -- -D warnings` 绿；`cargo clippy -p todo-desktop --target aarch64-linux-android --lib -- -D warnings` 绿（`--all-targets` 在 Android 目标仍有既有的 test cfg 报错，与本轮无关）；`cargo test -p todo-desktop` 绿（13 + 2 + 1 passed）；`make check-quick` 绿（67s，含 contract check）；`./scripts/build-android.sh --apk` release 构建绿；`apksigner verify` 通过（v2/v3）。产物 `dist/virgo-0.1.2-arm64-release-signed.apk`（20,561,221 B，SHA-256 `5a57481f9d5f9594f240bc44cba5f6165e14461bf19e933920283bd5f9d47462`，debug keystore）；站点静态包 `web/public/dl/releases/0.1.2/virgo-0.1.2-arm64-v8a.apk` 已替换为同一份文件并更新 `SHA256SUMS`（三端部署未执行）。
6. **未验（本机无 Android 真机连接，`adb devices` 空）**：安装 APK；SAF 选 `Download/virgo-demo` 后副本导入与原目录不变；创建 TODO.md 真正写回所选目录；导出到 `Download/Virgo/` 与 SAF 目录；重启后副本仍可打开；`content://` 打开 HTML 时相对 `img/` 是否可见。测试步骤见 `docs/android-manual-test.md` 第 4–7 节。
7. **已知限制**：Android 项目根是应用私有副本；Android 11+ SAF 不能选内部存储根、Download 根与 `Android/data`；Android 8–9 的下载目录分支不可用，需选「其他目录」；应用内「打开」走 `content://`，HTML 相对图片可能不解析，完整包裹请用文件管理器打开。

## 2026-11-28 微信文章内链：书本图标 + 解析确认弹窗（代码完成，待真机）

1. **需求**：微信正文里 `a` 链接的展示从全局「▣」方块改为书本图标（仿微信客户端对文章内链的渲染），点击内链先解析出「公众号名 + 标题」弹确认窗（参考微信客户端「即将打开公众号 "TonyBai" 的内容《…》」形态），替代直接进通用外链菜单。测试文章 `https://mp.weixin.qq.com/s/tVBSHQExFKvS3QDoM5kCSw`。
2. **前端**：`links.ts` 新增 `isWechatArticleHref` / `wechatArticleHrefUrl`（相对内链补域名）/ `markWechatArticleLinks`（打 `data-wx-article` 标）；`style.css` 删「▣」规则，`a[data-wx-article]::before` 用 SVG mask（Icon book 路径）+ currentColor 书本图标；`ReaderView.handleArticleLink` 内链分支进确认弹窗（读原始 href 属性，防相对链接被 WebView 解析成应用 origin）；新组件 `WechatLinkDialog.tsx`：resolve 中/成功（公众号名+《标题》+作者·时间）/失败三态，按钮 取消 / 存入收件箱（`model.add` 走 quickAdd）/ 允许（`desktop.openExternal`），Escape/遮罩关闭，成功停留 1.4s 自动关，`resolvedCache` 会话缓存（失败不缓存）。
3. **后端**：`todo-core` 新增 `WechatLinkMeta`、`is_wechat_content_link`（`/s`、`/s/`、`/s?`、`/mp/profile_ext`）、`normalize_wechat_link`（只认文章形态相对路径，`/static` 不误判）、`resolve_wechat_link`（复用 `fetch_page` 微信请求头 + `prepare_html`，从 og:title/`window.msg_title`/`<title>` 取标题，`var nickname`/`cgiDataNew.nick_name` 取公众号，`var author`/cgi 取作者，`createTime`/`window.ct` 取时间），不落库不下载图片；`src-tauri` 新增 `reading_resolve_wechat_link`（spawn_blocking）并注册。
4. **风控识别**：实测本机网络出口下 `/s?__biz=...` 长链一律返回 17.7KB `secitptpage/verify.html` 安全验证页（TCaptcha；短链 `/s/xxx` 全页正常，UA/referer/参数变体均无效，属环境级风控）。新增 `is_wechat_verify_shell`（标记 `secitptpage/verify.html` / `cap_appid`，普通文章页 0 命中），resolve 与 `extract` 两条链路都报「微信返回了安全验证页…」可操作错误，弹窗降级仍可存入/打开；ingest 侧不再是误导性的「没有找到可阅读的正文」。
5. **验证（实际命令）**：`cargo test -p todo-core --lib` 212 passed（新增 5 例：内容链接形态、相对链接归一化、新版/旧版页面元数据、验证页识别不误伤）；`cargo clippy -p todo-core -p todo-desktop --all-targets` 0 警告、fmt 干净；`node --test src/lib/links.test.ts` 9 passed（+2）；`npm run typecheck` 绿；`make check-quick` 106s 全绿。真实文章探针（resolve-bin）：短链 → `TonyBai / 白明的赞赏账户 / 2026-11-27 18:00 / 标题全对`；长链 → 「微信返回了安全验证页」错误路径确认。
6. **未验（待真机/桌面烟收）**：桌面应用里点开测试文章确认书本图标渲染与弹窗视觉；「存入收件箱」端到端（列表出现新行、后台解析事件刷新）；Android 真机同链路。

## 2026-11-28 Android 微信链接退化（决策⑨）+ 分享双入口（代码完成，待真机）

1. **真机反馈**（`2vdyfy` 验收）：①「在浏览器打开」按钮无效；②微信文章后台解析失败。决策⑨（DECISIONS.md）：微信风控不对抗——不伪造会话上下文、不做验证码代解，Android 上微信内容链接默认退化到系统浏览器打开。
2. **浏览器打开修复**：根因 `open_web_url` 非 macOS/Windows 分支落 `xdg-open`（Android 无此命令）。`open_external` 改走 `crate::auth::open_browser`（Android → `tauri-plugin-opener` 的 `open_url` ACTION_VIEW Intent，与 auth 登录回跳同一套；桌面保持 `open`/`cmd start`/`xdg-open`）。`parse_web_url` 只放行 http/https 的限制保留。影响面：阅读页头部按钮、链接菜单、微信内链弹窗「允许」、另存为提示条等所有 `desktop.openExternal` 调用点。
3. **Android 内链降级**：`ReaderView.handleArticleLink` 里 `isAndroidRuntime()` 时微信内链直接 `openExternal`（跳过 resolve 与确认弹窗）；桌面（macOS/Windows）保留书本图标 + 「即将打开公众号」确认弹窗。
4. **分享双入口**：AndroidManifest 把 `ACTION_SEND text/plain` 过滤器从 `.ShareReceiverActivity` 挪到两个 activity-alias——`.ShareSave`（label「保存到 Virgo」，行为不变：提取链接 POST todo-sync）与 `.ShareOpen`（label「在 Virgo 打开」）。`ShareReceiverActivity` 按 `intent.component.className` 区分模式（`endsWith("ShareOpen")`）；OPEN 模式用 `Uri.buildUpon().appendQueryParameter` 组 `virgo://reading/open?url=…`，显式 Intent（`setClassName` → MainActivity，singleTask）拉起主界面后立即 finish。
5. **深链路由**：`lib.rs` 的 `deep_link().on_open_url` 先试 `reading::handle_share_open`（host=reading、path=/open、query url 参数；`add_pending` 同链去重 → pending 则 `spawn_parse` → 广播 `reading://share-open` 事件），未命中继续走 `auth::handle_deep_link`。冷启动兜底：`PENDING_SHARE_OPEN` 静态槽 + `reading_take_share_open` 命令，App.tsx 挂载先取槽再挂监听（Tauri 事件不缓存），命中即 `setActiveView('reading')` + `openArticle(id)` + `refresh()`。
6. **验证（实际命令）**：`cargo fmt --all` 干净；`cargo clippy -p todo-core -p todo-desktop --all-targets` 0 警告；`npm run typecheck` 绿；`./scripts/build-android.sh --apk` 构建签名通过（需用户 shell 的 ANDROID_HOME/NDK_HOME 环境，见文末备注）。**未验（无真机连接）**：安装 APK 后①「在浏览器打开」（文章页按钮、链接菜单、内链弹窗路径已裁剪为直开）；②微信「其他应用打开」面板出现「保存到 Virgo / 在 Virgo 打开」两个条目；③「在 Virgo 打开」冷启动与热启动都直达阅读页；④保存路径回归。测试方法：微信内任意文章 → 右上菜单 → 更多打开方式/分享 → 找到 Virgo 两个入口分别验证。

## 2026-11-28 分享/同步账号化 + 解析完成刷新当前阅读页（代码完成，virgo-auth 待部署，真机待验收）

1. **图一（在 Virgo 打开）**：文章已入列且解析成功，但当前阅读页空白、点「重新解析」也不渲染，返回列表重进才正常。根因：解析完成走 `replaceSummary`（列表摘要，无 `content_html`），打开中的 `open` detail 不更新。修复：`useReading` 的 `reading://parsed` 监听里，status=ok 且 id===open.id 时重新 `reading.get(id)` 更新 `open`——正文当场出现，无需返回重进。
2. **图二（保存到 Virgo 弹 token 表单）**：手工 token 同步链路整条退役。Kotlin `ShareReceiverActivity` 删除 SharedPreferences（`virgo-sync` prefs）/服务器+Token 极简表单/`HttpURLConnection` 直连 POST（约 90 行），两个分享入口统一转深链：save → `virgo://reading/save?url=…`（toast「已保存到 Virgo」）、open → `virgo://reading/open?url=…`。Rust `handle_share_open` 增 `/save` 分支：同一条本地管线（`add_pending` 同链去重 + `spawn_parse`），save 不弹阅读页、不占冷启动槽，列表由 `reading://parsed` 事件刷新；`share_deep_link` 纯函数解析动作+目标，单测覆盖 open/save/非 reading 宿主/缺参。
3. **同步绑定账号**：virgo-auth（Go）在 `/v1/activate` 与 `/v1/refresh` 响应里随令牌下发 `syncToken`/`syncBase`（env `VIRGO_SYNC_TOKEN`/`VIRGO_SYNC_BASE`，token 未配置则两个字段都省略）；`tokenResponse` 组装函数 + 单测（下发/省略/extra 字段保留三态）。Helm chart 加 `VIRGO_SYNC_TOKEN`（Secret `sync-token`，optional）与 `VIRGO_SYNC_BASE`（`config.syncBase`），values 与 values-prod 同步更新，`helm template` 验证过。Rust `Session` 增 `sync_token`/`sync_base`（激活/刷新响应解析入库，`clear_account` 清空）；新命令 `auth_sync_credentials` 返回 `{base, token}`（登录态 + 新鲜令牌 + 服务端下发三者齐备，单测覆盖四态：未登录/未下发/齐备/将过期）。前端：App.tsx 启动与 `auth://changed` 时取凭据 → `startSyncWatcher`（`base|token` 键变化才重启连接，刷新同值不打断）；`SyncControl` 删除服务器/Token 表单与「断开自动同步」按钮，面板改账号状态说明（未登录提示登录即自动同步），`writeSyncConfig`/`clearSyncConfig` 删除，`readSyncConfig` 保留为旧配置只读兜底（存量桌面用户升级后仍能对账）。
4. **部署项（未执行，需 k8s 操作）**：virgo-auth 重建镜像推送 + ArgoCD 滚动 + Secret 加 `sync-token` 键（值 = todo-sync 服务器的 `VIRGO_SYNC_TOKEN`）。未部署时客户端 `auth_sync_credentials` 返回 None，自动同步退回旧 localStorage 配置——不会崩，只是拿不到账号级凭据。
5. **验证（实际命令）**：`go build ./... && go vet ./... && go test ./...` 绿（virgo-auth）；`helm template` ok；`cargo fmt` 干净、`cargo clippy -p todo-desktop --all-targets` 0 警告；`cargo test -p todo-desktop --lib` 33 passed（+2：share_deep_link、sync_credentials 四态）；`npm run typecheck` 绿；`make check-quick` 43s 绿；`./scripts/build-android.sh --apk` 重建签名通过。
6. **未验（无真机）**：安装 APK 后①微信分享 → 「保存到 Virgo」不再弹表单、直接 toast 并入列（打开 app 可见，登录后自动推服务器）；②「在 Virgo 打开」→ 直达阅读页，解析完成后正文当场渲染（不返回重进）；③登录态下收件箱自动同步（依赖 virgo-auth 部署完成 + 账号登录）；④旧 token 用户升级后 localStorage 兜底仍自动同步。

## 2026-11-28 todo-sync 账号级鉴权落地：共享 token 退役 + 按 sub 分库（代码完成，部署三步走）

1. **拍板**：决策⑩——一步到位，无过渡期，不考虑应用版本兼容（未发布）。凭据模型：virgo-auth 账号令牌（Ed25519，12h TTL）即同步凭据；sync-server 同源公钥验签取 `sub`，数据按账号分库；共享 `VIRGO_SYNC_TOKEN` 从所有代码与部署面删除。
2. **服务端**（`crates/sync-server`）：新增 `token.rs`（验签 + 单测四态：有效/过期/篡改/外钥/坏形状）；`authorize` 中间件验签 → `AuthSub` 注入扩展；`SyncState` 单 `ReadingStore` 改 per-sub 惰性 `HashMap`（目录 `library/<base64url(sub)>/`，sub 含 `/`、`|` 经编码保安全）；SSE broadcast `Sender<()>→Sender<String>`（payload=sub）且订阅按账号过滤；`/images` 移入鉴权层（原裸挂 ServeDir 无鉴权），按 sub 解析目录 + 路径段白名单（`..` 400）；`main.rs` 改 `SYNC_TOKEN_PUBKEY`（缺失/无效拒启）。测试 13 例全绿（含跨账号隔离、sub 路径安全、图片账号隔离与穿越拒绝）。
3. **客户端**：`auth.rs` Session 删 sync 字段、`sync_credentials` 返回 `{ base: SYNC_BASE, token: session.token }`；前端 App.tsx 无凭据时 `stopSyncWatcher`（解绑即断开）；`readingSync.ts` 删 `readSyncConfig`/`SYNC_CONFIG_KEY`；SyncControl 提示文案更新。d5v5n3 的 syncToken 下发桥接退役：Go `tokenResponse` 删 sync 分支（单测改为「字段必须消失」）、chart 删 `VIRGO_SYNC_*`、`Session` 删 sync 解析。
4. **运维面**：`make sync-secret` 改为从 virgo-auth Pod 派生公钥（`kubectl exec deploy/virgo-auth -- tail -c 32 /etc/virgo-auth/token.ed25519 | base64`，实测输出 44 字节 b64）；todo-sync chart `VIRGO_SYNC_TOKEN` secret 键换 `SYNC_TOKEN_PUBKEY`（values/values-prod 同步）；数据布局变更与迁移说明写入 values 注释与 `crates/sync-server/deploy/README.md`。virgo-auth 实际命名空间为 `virgo`（Makefile 新增 `AUTH_NAMESPACE ?= virgo`）。
5. **验证（实际命令）**：`cargo test -p sync-server` 13 passed；`cargo test -p todo-desktop --test sync` 集成测试改用真实 Ed25519 签名账号令牌对真实 virgo-sync 进程做全量对账 roundtrip（push/pull/幂等）绿；`go test ./cmd/virgo-auth` 绿；`helm template` 校验过；`make check-quick` 41s 绿；clippy 0 警告；APK 重建签名通过。
6. **部署清单（强制顺序，乱序=401）**：①`make sync-secret`（派生公钥写 `todo/todo-sync-token` Secret 的 `SYNC_TOKEN_PUBKEY` 键）→ ②ArgoCD/helm 部署新 virgo-sync（改 `values-prod.yaml` 的 `api.image.tag`）→ ③安装新 APK（本次 `dist/` 产物）。旧服务端数据（`/data` 根下单库）不自动迁移：桌面端登录后首次对账会把本地全库推到新账号目录，或运维 `mv` 旧库到 `library/<base64url(sub)>/`。**遗留**：sync-web 粘贴 token 流对新服务端 401（`VIRGO_SYNC_WEB_DIR` 能力保留），迁移待 T3；proof 防令牌拷贝列二期。

7. **部署已执行（2026-11-28，本机 + node4）**：①Secret 替换——`todo/todo-sync-token` 删旧 `VIRGO_SYNC_TOKEN` 键、写入 `SYNC_TOKEN_PUBKEY`（从 `virgo` ns 的 virgo-auth Pod `tail -c 32 /etc/virgo-auth/token.ed25519 | base64` 派生，公钥与私钥比对一致）；②镜像——本机 docker daemon 未运行，改走既有 node4 路径：rsync 源码到 `/srv/todo-sync/` → `docker buildx build --platform linux/amd64 --push` → `ccr.ccs.tencentyun.com/sumery/todo-sync-api:a75aec3@sha256:8b1c6c13c6ab7eeb9f9b5c29fff5efaebe25597a7a064e3f16367784de026482`；③values-prod tag 回写 `a75aec3@sha256:8b1c…`（commit `07e0767`）推 GitLab main，ArgoCD 3 分钟内自动同步，`todo/todo-sync` rollout 到新镜像且 ready=1。
8. **线上验证（公网端点 todo-sync.apikv.com）**：`/healthz` 200；无令牌 401、垃圾令牌 401 且文案来自新验签模块（`令牌格式错误：缺少 . 分隔`）；用真实 virgo-auth 私钥签发 sub=selftest 的账号令牌走完整链路——`/links` 201、`/articles` 200、detail 备注随行、`/images` 无令牌 401、`DELETE` 204 清场。**共享 token 退役生效，线上已是账号级鉴权 + 按 sub 分库。**
9. **剩余用户动作**：①手机安装新 APK（`dist/virgo-0.1.2-arm64-release-signed.apk`）；②桌面端重启到新代码（登录态在内存，刷新循环会自动续令牌，watch 随凭据恢复自动重连）；③首次对账：桌面登录后会把本地全库推到新账号目录 `library/<base64url(sub)>/`（旧单库数据不自动迁移）。virgo-auth 本身无需重新部署（deployed 版仍在发 syncToken 字段，无消费者，无害）。

## 2026-11-28 同步体验批次（登录页图标/对账按钮/时间保留/同步图片/日期美化）

1. **登录成功页**：`loopback_page` 的金色圆点换 Virgo 应用图标（`include_bytes!("../icons/128x128.png")` ≈12.7KB → data URI，72px 圆角展示；失败页保持红点）。
2. **同步面板按钮**：立即对账（`.reading-sync__run`，琥珀 wash）与取消（text-action）统一 28px 高、圆角 chip、flex 对齐。
3. **同步时间**：根因三层——push 不带 added_at、决策⑩服务器库新建、stub `added_at=now`。修复：push body 带 `addedAt`；服务器 `SaveLinkInput.addedAt`（serde rename——第一版忘 rename 被 JSON 的 camelCase 打回）；`add_failed_with` 继承、`heal_added_at`（min 语义）；push/pull 过滤器加「added_at 不一致」分支（重推/重拉一次收敛）；`save_pulled` UPDATE 加 `min(local, server)`。历史脏数据自愈链路：桌面真实时间推上 → 服务器 min 修复 → 手机 mismatch 重拉修复。集成测试断言「下行 added_at == 服务器保存值」。
4. **同步图片**：`/images` 收进鉴权（决策⑩）后，`save_pulled` 的图片/封面下载没带 Bearer 的回归——token 贯穿 `localize_remote_images` / `remote_cover_file` / `download_remote_images`（按请求加 `Authorization: Bearer`）。
5. **日期美化**：`relativeTimeWithDate`（≥1 天 → 「29 天前（8月27日）」，跨年带年份；当天以内不变）——文章卡与随记卡 meta 生效。
6. **验证**：todo-core 212 passed、sync-server 13 passed、`--test sync` 集成 roundtrip（含 added_at 断言）绿、tsc 0 错、check-quick 87s 绿、APK 重建签名通过。手工验证：本地 virgo-sync + 真实私钥令牌，stub 继承 addedAt、min 收敛逐项确认。踩过的坑：①serde 字段名——JSON 是 `addedAt`，结构体忘 rename 反序列化成 None；②集成测试用陈旧 virgo-sync 二进制（server_bin 只查存在性）——改为总是 `cargo build -p sync-server`（fresh 时 no-op）；③loopback_page 的 BRAND_ICON_PNG 常量插进了 `#[cfg(not(target_os="android"))]` 门与函数之间，导致函数在 Android 目标脱门编译失败——cfg 归位后双目标过。
7. **部署**：无服务端接口变更（`/links` 只新增可选字段），线上 a75aec3 兼容；无需重新部署。客户端体验修复随下次 APK/桌面构建生效。

## 2026-12-11 知识文档显式编辑（M0–M2，决策⑫）

1. **边界修订**：`knowledge.rs` 的「never rewritten」改为「永不隐式改写」——只有单文件显式保存才写，写入只替换用户改动的文本，不格式化/不移动/不重命名，每次可回滚。决策见 `DECISIONS.md` 决策⑫。
2. **内核**（`crates/todo-core/src/knowledge_edit.rs`）：`knowledge_save` 走「锁 → CAS → 历史 → 二次校验 → 原子替换 → 索引/FTS 同步」；`knowledge_restore` 按快照原始字节写回并先记录当前状态；还原点放 `~/.todo/workspace/knowledge-history/<project_id>/`（100 版保留），锁文件放 `knowledge-locks/`，不污染共享技能目录。结构化错误新增 `KnowledgeNotFound` / `KnowledgeReadOnly` / `KnowledgeTooLarge` / `KnowledgeHistoryVersionNotFound`。
3. **读取契约**：`knowledge_read` 返回 `content` / `base_hash` / `line_ending` / `bom` / `editable` / `read_only_reason`；混合行尾与墓碑文档只读并给出原因，BOM 从编辑器内容剥离、保存时恢复。
4. **桌面**：Tauri 命令 `knowledge_save` / `knowledge_preview` / `knowledge_history` / `knowledge_history_diff` / `knowledge_restore`；`KnowledgeWriteError` 按 `kind` 序列化（conflict / read_only / too_large / invalid_utf8 / locked / not_found / io）。`ProjectDetailPanel` 增加编辑器、脏状态、文档/项目/窗口离开保护、冲突横幅（重新加载 / 复制我的修改，无强制覆盖）、历史列表与 diff、预览；`knowledge.ts` mock 同契约。
5. **验证（实际命令）**：`cargo test -p todo-core --test knowledge_edit` 14 passed（A1–A8 + BOM + 路径逃逸 + 历史按路径隔离 + proptest）；`cargo test -p todo-core --lib knowledge` 11 passed；`cargo test -p todo-core --test desktop` 22 passed；`pnpm e2e` 196 passed / 16 skipped（新增 `knowledge-editing.spec.ts` 5 例全绿）；`make check-quick` 绿（142s，Rust fmt+clippy+workspace test+contract check 与 web 构建并行）。
6. **属性测试捕获的真实缺陷**：无 BOM 文件首字符为 U+FEFF 时，旧实现把它当 BOM 吞掉；`TextFormat::apply` 改为只在文件本身带 BOM 时处理，proptest 回归通过。
7. **未验**：Tauri webview 的 `beforeunload` 关窗拦截需真实桌面手测；混合行尾/符号链接/超限/非 UTF-8 的界面文案仅由 Rust 集成测试与 Playwright mock 覆盖，未在真实项目目录手测。M3/M4 未开工。

## 2026-12-11 知识文档结构化 frontmatter（M3，决策⑫追加）

1. **范围**：只识别 `name` / `description` / `tags` 三个顶层标量键；序列（`[a, b]`）、映射、块标量（`|` / `>`）在表单里只读并给出原因，继续用源码编辑。
2. **内核**（`crates/todo-core/src/knowledge_frontmatter.rs`）：行级扫描记录每个值的字节区间与引号风格；`knowledge_save_frontmatter` 复用「锁 → CAS → 历史 → 二次校验 → 原子替换 → 索引/FTS」管线，写回只替换值区间。引号风格保持（`"..."` / `'...'` / plain），plain 不安全值自动加双引号；空值 + 注释、CRLF、BOM、未知键、键顺序均逐字节保留。历史操作名 `knowledge-frontmatter`。
3. **读取契约**：`knowledge_read` 返回 `frontmatter_present` 与 `frontmatter[]`（`key` / `value` / `value_kind` / `editable` / `read_only_reason`）；阅读投影先剥离 frontmatter，不再把元数据渲染进正文。
4. **桌面**：`ProjectDetailPanel` 新增「文档元数据」表单（标量输入、只读字段提示、保存元数据、`aria-live` 状态）；冲突走既有横幅（重新加载 / 复制我的修改）；元数据脏状态纳入文档/项目/窗口离开保护。`lib/knowledge.ts` mock 同契约（含区间扫描与写回、`knowledge-frontmatter` 历史）。
5. **验证（实际命令）**：`cargo test -p todo-core --lib knowledge_frontmatter` 8 passed（含 proptest 区间保真）；`cargo test -p todo-core --test knowledge_frontmatter` 10 passed；`cargo test -p todo-core` 全绿；`pnpm e2e` 197 passed / 16 skipped（新增 frontmatter 表单 + 冲突例）；`make check-quick` 绿（131s）。
6. **未验**：真实 `SKILL.md` 的 frontmatter 手测；YAML 别名/锚点（`&a` / `*a`）未纳入识别，遇到时按普通标量显示，建议继续用源码编辑。M4（`todo serve` / CLI / 同步写入口）未开工。

## 2026-12-11 知识编辑自验证补强（不变量测试）

1. **并发**：4 个线程同时用同一 `base_hash` 保存同一文档，断言恰好 1 个成功、3 个 `ConcurrentModification`，磁盘等于赢家内容（`concurrent_saves_serialize_on_the_document_lock`）。
2. **索引失败**：用 `BEFORE UPDATE ON knowledge_documents` 触发器强制索引更新失败，断言文件已写、还原点存在、`indexed:false`；移除触发器后 `knowledge_scan` 自愈且搜索命中（`index_failure_writes_the_file_and_reports_unindexed_until_rescan`）。
3. **历史保留与持久化**：连续 103 次保存后历史恰为 100 条、最旧版本为 v4；用同一状态目录重开 `WorkspaceStore` 仍能读到 100 条（`history_keeps_the_newest_versions_and_survives_reopen`）。
4. **边界与删除**：512 KiB 整可编辑、+1 返回 `KnowledgeTooLarge`；读取后删除文件，保存失败且不复活文件、不产生还原点（`size_limit_is_inclusive`、`deleting_the_file_after_read_does_not_resurrect_it`）。
5. **Frontmatter 边界**：父目录符号链接指向项目外时拒绝写回，外部文件逐字节不变；frontmatter 历史 diff 的 removed/added 方向正确；任意 Unicode 文本解析不 panic 且区间均为合法 UTF-8 边界，用当前值编辑恒为 no-op（`parent_directory_symlink_outside_the_root_is_rejected`、`history_diff_reports_the_frontmatter_value_change`、`arbitrary_text_never_panics_and_ranges_are_valid`）。
6. **未知版本**：`knowledge_history_diff` / `knowledge_restore` 对不存在的版本返回 `KnowledgeHistoryVersionNotFound`，不猜测、不写盘。
7. **E2E**：新增元数据脏状态离开保护、历史 diff 行渲染、无 frontmatter 文档不渲染表单；全套 198 passed / 16 skipped。
8. **验证（实际命令）**：`cargo test -p todo-core` 全绿（knowledge_edit 21、knowledge_frontmatter 9+13）；`pnpm e2e` 198 passed / 16 skipped；`make check-quick` 绿（140s）；`todo contract check` ok；`todo lint` no issues。

## 2026-12-11 知识编辑 M4 局部与真实语料自验证

1. **YAML 结构只读**：`&anchor` / `*alias` / `!tag` 识别为 `complex`，表单只读并提示「锚点 / 别名 / 标签请用源码编辑」；写回请求返回 `KnowledgeReadOnly`，源文件逐字节不变（unit `anchors_aliases_and_tags_are_read_only` + mock 同分支）。
2. **本地 CLI**（`crates/todo-cli/src/main.rs`）：新增 `todo knowledge scan|list|search|read|save|history|diff|restore|confirm`。项目选择器接受 ID 或目录；`save` 支持 `--content <file|->` 与 `--frontmatter key=value` 二选一；`restore` 无 `--yes` 只打印 diff；JSON 信封 `{schema, ok, data}`；错误退出码沿用冲突 5 / 锁超时 4。
3. **CLI 集成测试**（`crates/todo-cli/tests/knowledge.rs`，3 例）：scan → list → read → save → 搜索；陈旧 `base_hash` 退出码 5 且磁盘不变；frontmatter 保存、history、diff、restore 预览/`--yes`、confirm；路径选择器与用法错误。
4. **真实语料自验证**（`crates/todo-core/tests/knowledge_real_corpus.rs`，`#[ignore]`）：只读扫描真实 `~/.agents/skills`——672 个 Markdown、79 个 `SKILL.md`、79 个带 frontmatter；对其中一份文档做临时副本的 save/restore，恢复后逐字节等于原文。真实目录未被写入。
5. **验证（实际命令）**：`cargo test -p todo-core -p todo-cli` 全绿（knowledge_edit 21、knowledge_frontmatter 10+13、CLI 3）；`cargo test -p todo-core --test knowledge_real_corpus -- --ignored` 1 passed；`pnpm e2e` 198 passed / 16 skipped；`make check-quick` 绿（140s）；`todo contract check` ok；`todo lint` no issues。
6. **未做**：`todo serve` HTTP 写入口、多端同步（spec M4 剩余，需独立鉴权/冲突模型）；稳定哈希迁移；真实桌面窗口关闭手测。

## 2026-12-18 交接前复核与 Project Intelligence 资料归档

1. **归档（`TODO.md` `q21uqf`，未执行重实施）**：`plan/` 六份 → 三个新位置（`tasks/project-intelligence-reimplementation-brief.md`、`docs/project-intelligence/project-intelligence-q21-q30-technical-audit.md`、`docs/project-intelligence/project-intelligence-v1-v1.1-decision-review.html`）+ 三对重复副本；索引 `docs/project-intelligence/README.md`；交接 `docs/handoff-2026-12-18.md`。
2. **去重**：`cmp` 确认 `decision-review(1)` ≡ `decision-review`、`index(1).html` ≡ `virgo-project-contract-spec/index.html`、`final-agent-execution-plan` ≡ `docs/project-intelligence/` 同名文件；SHA-256 前 12 位：任务书 `7ba60897`、Q21–Q30 `8e0f6c5d`、决策审阅 `c7738b31`、README `97367d76`。
3. **复核（实际命令）**：`./target/debug/todo lint` → `no issues`（rc 0）；`./target/debug/todo contract check` → `contract ok: ./.virgo/project.yaml (guided)`（rc 0）；`./scripts/verify-quick.sh` → rust（fmt+clippy+test+contract）绿、web（desktop+静态站）绿，63s；`pnpm e2e` → 198 passed / 16 skipped（40.4s）；`pnpm --filter @todo/desktop e2e intelligence.spec.ts knowledge-editing.spec.ts` → 10 passed（4.2s）。
4. **复核发现（未核实，留给 Step 0）**：`crates/todo-core/src/intelligence/`（15 个文件）随 `8175f80`（2026-11-28）入库，但 `TODO.md` 无对应条目、`verification-log` 无对应记录；`docs/project-intelligence/project-intelligence-adr.md` ADR-030 写「Deferred（未启动）」，同目录 architecture / data-model / migration-plan / test-plan 状态行写「Phase 1A–1G 已实现」，两者矛盾；工作区已有的 `apps/desktop/e2e/intelligence.spec.ts` 与 `git diff`（ADR 增 ADR-043/D25、migration-plan/test-plan 状态更新）属于 Phase 1G UI e2e 的未入库改动，本轮仅验证其 3 例通过，未判断是否应收口。
5. **依赖升级复核**：工作区 `apps/desktop/package.json` / `Cargo.toml` 已升至 Tauri 2.13.0、vite 8.4.1、Playwright 1.65.2 等（`TODO.md` `e9zhyn` 文本仍写旧版本）；本轮 verify-quick 与 e2e 全绿，未改动该任务条目。
6. **未入库**：`.dsh/`、`.specify/`（spec-kit 1.4.5 本机脚手架，2026-11-29）保持未跟踪，不随本次提交。

## 2026-12-29 Android 构建脚本签名收尾修复（zrbbly）

1. 真实根因复现：macOS 自带 Bash 3.2.57 在 `set -u` 下把 `$signed（` 的 UTF-8 标点误当成变量名的一部分，独立最小复现报 `signed�: unbound variable`（exit 127）。Rust、Gradle、APK 签名与 SHA256 生成均已发生；失败在打印提示，不是 SDK、JDK、Rust 或 Gradle 构建失败。
2. `scripts/build-android.sh` 只把输出行变量改为显式花括号边界并加注释，保持 SDK、ABI、debug keystore、签名规则不变。`/bin/bash -n` 和修复后最小复现均 exit 0。
3. 真跑 `make build-android` exit 0，完整 Tauri 前端生产构建、Rust aarch64、Gradle APK/AAB、apksigner、SHA256 与最后成功提示均完成。原始日志留本机 `.scratch/android-build-2026-12-29/make-build-android.log`。
4. `dist/virgo-0.1.2-arm64-release-signed.apk`（21,192,005 bytes）SHA-256 `16fa7dfa366218ba27b29995efcd5d7d7d47b6efa1382df6573a4077e8fe00dc`，`shasum -a 256 -c` OK、`apksigner verify --verbose` V2/V3 true、签名者 1（本机 debug 证书）。`aapt2 dump badging` → package com.sumery.virgo / versionName 0.1.2 / versionCode 1002 / targetSDK 37 / arm64-v8a；ZIP CRC 检查通过且仅该 ABI。
5. Gradle AAB `apps/desktop/src-tauri/gen/android/app/build/outputs/bundle/universalRelease/app-universal-release.aab`（11,198,516 bytes），SHA-256 `0ecaafabe97c25856929c16aa07dd0da93006077749e88fa10c887e949c859b6`；ZIP CRC 检查通过、仅 arm64-v8a、无 JAR 签名条目（未签名，不能作商店发布包）。保留 Vite chunk/dynamic-import、Rust 两个 dead_code、AGP/Gradle 废弃和 Java native-access 非阻断警告；未改依赖、未绕过签名、未安装真机、未发布、未 commit/push。详细记录见 `.project/reviews/2026-12-29-android-build-signing.md`。

## 2026-12-29 X v2 与串文发布前验证

- 用户 17:56 授权提交推送 X 核心改动、客户端打包；官网新文案/设计另行审核。
- 聚焦 83 项通过、7 项忽略；项目合同检查通过。真实 X 网络和原生桌面完整体验未验收。
- 现有 arm64-v8a APK 内部原生 ELF 与解压后的 Tauri 前端资源确认有 /2/status、/2/thread、reading_expand_thread 和“展开串文”。新旧 APK 签名证书不同，现有用户不能覆盖安装；不替换官网 Android 下载包直至原签名身份或无损迁移明确。

## 2026-12-29 Android 分享后首次阅读正文空白（0.1.2 / versionCode 1003）

- 基线 `9b3f6b8` 加此前 Android intent 收敛（无 task affinity、noHistory）。真实 Android arm64 模拟器上对公开 RFC1149 发起 ACTION_SEND，解析完成时标题/列表摘要已更新、详情正文仍空白；返回列表重新进入即可见正文。浏览器生产构建的同样异步解析剧本稳定失败。
- 根因：ReaderView 的正文 DOM / Recogito 初始化仅依赖 ID；同一文章 pending→ok 更新 HTML 不触发正文初始化。另外首次 GET 尚未返回时解析完成事件可被漏掉，前次导航的延迟 GET 也可能覆写当前详情。
- 修复：正文依赖 ID、HTML 与图片路径；空正文不启动标注器、不写阅读进度；同一阅读目标内更新正文保留阅读状态，清理过期选区。请求以打开目标实例/递增序号为边界，监听先于首次读取/续解析；仅当前可见 pending 详情每两秒从权威数据重新对账，成功或失败终止，重复 pending 不覆盖用户上下文草稿。Android 分享桥先订阅、再串行取 pending slot，修复 StrictMode 异步监听清理。
- 验证：TypeScript、Vite 生产构建、`reading.spec.ts` 全部 31 例及 `reader-share-open.spec.ts` 新增 6 例（冷启动、事件先于首次 GET、旧 GET 乱序、漏事件、解析失败、pending 草稿保留），共 37/37。真实 Android 模拟器 warm ACTION_SEND 到全新 RFC2549，界面显示解析中，12 秒后未离开页面即出现正文。使用的是实际 Rust 网络解析及 Android WebView，分享入口由 ADB 触发，并非安装微信的真实设备。
- `make build-android` 实际成功，APK package `com.sumery.virgo`，versionName 0.1.2、versionCode 1003、ABI arm64-v8a。最终 unsigned SHA256 `b46a7631fbf522d7c30c2d3459f534d7cc1f90b1bae266c12647dbac047f6123`，QA debug-signed SHA256 `e28151d62db5aaa94aa4e2c516c13c6bfeb1cab9e7c0a93f57e1654163330edd`。正式签名、官网发布另由发布流程处理，未将 debug APK 定义为正式发布包。
- 旧版/新版截图与原始日志保存在本机 `~/virgo-reader-acceptance-20261229/`。未验证：用户手机、微信真实文章图片加载和微信内部跳转差异。不得将原生模拟器公开网络文章验收表述为微信真机端到端已通过。
- 正式签名首轮 1003 候选（SHA256 `6d6c109e81831a5adf3572216655fea3fb2718acc4a2078c359b21b570d7577a`）冷/热分享正文均通过，但同签名覆盖安装后收件箱 2→0，立即阻断候选发布。进一步发现 Rust `resolve_mobile_data_dir` 在首次启动时若 files 不存在，会把持久数据写入可被系统清理的 cache。真实 Android 日志证实首次运行中 `/data/user/0/com.sumery.virgo/files` 原本不存在；修复为创建 durable files，禁止 cache 持久化 fallback，并增加真实文件在模拟 cache 清理后仍保留的测试。该历史 cache 数据无自动迁移；旧 debug 签名不能覆盖升级，卸载前须备份/同步重要资料。
- 第二轮验证：移动目录单测 6/6，desktop lib 39 passed / 5 ignored，cargo fmt / diff / todo contract 均通过。重新 `make build-android` 成功，最终 unsigned SHA256 `304b6314265a00b3575e3545beb27e2d7afa153d579bf009f7340fa09ae398ea`；由正式发版流程签名的候选 `virgo-0.1.2-r3-arm64-v8a-durable.apk` SHA256 `45a7a580c469865178c4b1a37718821371e265c60dd0899990fa0c8cc1b431cf`，签名证书 SHA256 `460de9f581b8bb41b2b571d10b53280ac9badd7bff4f5a1e95e461d089a539b5`，v2/v3 均通过。仅此最终候选进入发布评估。
- 最终原生验收：专用 AVD VirgoShareQA_20261229（Android arm64，emulator-5582）全新安装、冷分享 RFC1149、热分享 RFC2549，均无需从阅读页返回再进入。真实网络解析未完成时显示解析状态，完成后自动渲染正文。正式同签名 `adb install -r` 成功，firstInstallTime 保持不变，首次启动进入收件箱 2→2。关闭模拟器 Wi-Fi 和移动数据后，两篇原正文均可打开验证内容已经持久化；验后恢复网络。日志 fresh 首次 files previously existed=false，覆盖安装后三次均 true。原始证据 `~/virgo-reader-acceptance-20261229/durable-official-native-acceptance.log`，`durable-official-*.png`（8 张已实看）。微信真实客户端/用户手机未验收。

## 2026-12-30：Virgo R4 A 图标正式源码集成候选（隔离工作树）

- 经远端查询，基线 `441f2e7b31cc86464f7e6020848a56af5a02fb16`；独立重建、仅移植已批准 R4 A 原稿/派生资产/引用与4张实际官网截图，不包含随记/代理/导出或其他功能改动。未改名称、标识符、签名、目标矩阵或线上制品。
- 品牌原稿 8/8 与 OPC 批准源逐字节一致；47 个输出复生成一致；Android/PWA 安全区验证。纠正旧候选 API 33 monochrome 资源绑定：彩色前景与批准单色 vector 使用不同 drawable，AAPT2 36 编译/链接与 xmltree 检查通过。未安装。
- 新独立 Chromium 12/12 截图：App、中文和英文官网 × 390/1280 × 深浅；主题图标、对应 favicon 声明、页面无溢出、页面错误 0；外网请求阻断，App 合成数据。4 张营销截图由真实产品浏览器合成场景生成。
- 原生 iconutil 解出 11 个 ICNS 尺寸/比例；Windows ICO 7 帧和网站 ICO 3 帧头/PNG 尺寸验证。前端生产构建、网站构建、8/8 品牌身份测试、contract guided 检查通过。未运行长客户端打包或签名；未验证真实 Dock/Launcher/Explorer/NSIS/Linux 菜单，不发布。
- 维护说明：[品牌图标](brand-icons.md)；独立本地证据 `.scratch/icon-integration-evidence/`（不纳入产品补丁）。原工作区保留。

## 2026-12-30 · 阅读网络预算（2ex1nj）

- 源码基线 8575610，独立分支 `fix/article-network-deadline-20261230`。现有单 HTTP 请求 30 秒，X 回退和图片串行可能累加；reqwest 未启用 system-proxy。现在直接路由、配置代理仅超时回退、剩余预算和超时错误/代理重试提示独立。
- 实际验证：定向 Rust 6/6（真实本机慢 origin / HTTP 代理、未配置、不可连接、直接成功、503 不重试、设置保存/非法参数及图片预算耗尽）；todo-desktop `cargo check --offline` 通过；前端 TypeScript/Vite 构建通过；Chromium 设置/Pro 回归 3/3（首次移动入口选择器误用「设置」，修正为真实「我的」后通过），浅/深 1440/768/390 共六个真实浏览器截图，组内横向溢出 ≤1px；`todo contract check` 通过。
- 未验证：真实用户网络代理是否启用、实际公网文章来源、系统 VPN 在各端行为、正式客户端构建/安装；未触碰原阅读库、正式 Android 或 Web 发布。任务保持进行中，待与独立随记版本整合与真机验收。

## 2026-12-30 文章网络按次代理选择（隔离候选）

- 基线 568be66d81：缺省超时10秒、缺省代理回环地址（未自动启用），已设自定义/清空保存语义不变。导入、重试、另存文档使用显式路由；代理模式不得隐式回到直连，未完全下载的图片保留链接并提示。
- 实测 Rust HTTP fixture 11/11（0.47秒），todo-desktop 本地 cargo check、TS typecheck、Vite 构建通过；Chromium 3/3（12.3秒），1440/768/390 × 浅深，36张候选/基线截图。浏览器 mock 只证明界面行为；原生路径由真实本机 HTTP fixture 证明。
- 未触及公网、真实账户、Android设备和正式部署。多工作树合并后需复验。

## 2026-12-30 Android 保存后交接（隔离候选）

r4基线568be66；独立Kotlin生产类 JVM probe 19断言、TS/build、Android synthetic IPC Chromium 3/3、两轮真实 Android ARM64 release 构建、Android17全新断网 emulator 真正 MediaStore/SAF保存两图片，SAF重启后本地测试接收器通过系统 chooser 只读提取 ZIP三项，离线HTML图均16×16，0 HTTP；原生剪贴板真实粘贴相对路径与content URI。删除合成已保存图片后Share拒绝、回到重新保存，未打开chooser；末尾简短错误文案仅最终 Kotlin compile 通过、尚未重构整包。证据和边界 `.project/design/android-export-share-20261230/README.md`；未用真机、真实资料或正式签名/发布。

## 2026-12-31 Android 保存与分享组合验收

- 从最新远端主线隔离移植代理与 Android 文章交接，未纳入随记重写或官网改动。原生 QA APK 构建于产品源码 e168069，Android arm64-v8a、versionName 0.1.2 / versionCode 1003、临时开发证书签名（v2/v3），SHA256 bbeb2d083e73b773f25d95efc1d65a37fb49d53dc9053618cc7ca3922cdc123c。其后合并代理分支已验证的 Clippy 等价收敛：将代理回退选项用 Option 表达；未重新打包该等价重构，QA 包不是发行版。
- Chromium 代理设置和路由测试 3/3、Android 保存/重启/悬挂记录/代理直接保存及 receipt 分享测试 4/4。旧用例因新增「代理另存为 HTML」出现同名子串歧义，修正精确定位并新增显式 IPC route 断言。
- 新 QA APK 真正安装到已有离线 Android 17 专用 emulator（只清空此前合成测试应用，未访问真实设备内容）：点击代理另存为 HTML，MediaStore 保存两张合成 PNG；强停重启后点击已保存→分享→实际 system chooser 选择本地测试接收器，读取只读 FileProvider ZIP。ZIP 完整 1070B（SHA256 264216ae3979de181b4c29b78588013ba9cf3e4f0a2bf5672118ddd10b1549b2），HTML 和两张图片三份 SHA256 与实际 MediaStore 保存在原目录的字节逐项一致，HTML 保留 img/1.png、img/2.png 相对地址。无外部应用发送。
- 已连接的实体设备运行 0.1.3/1005；本 QA 包较旧且签名仅供 QA，不覆盖安装、不回退用户的编辑引擎或数据库。真机本地验证需后续把两项分支合入用户正在开发的新版后签发。

## 2026-12-31 Theo V06-120：SSE 尾沿对账

- 原因：上次同步完成后 1 秒内的末次 SSE 变更被直接忽略；同步锁忙时的跳过亦未保留通知。
- 实现：`sync_watch.rs` 使用单槽变更通知队列与独立的代次绑定对账线程；末次变更保留至下一次允许同步，锁忙则按原 1 秒间隔重试。同步锁、取消规则、数据模型和服务端未改动。
- 验证：源代码中实际调度/线程与 6 项测试经 rustc 单独编译执行，全通过；桌面 crate `cargo test -p todo-desktop --lib sync_watch::tests --offline` 6/6 通过；覆盖静默 SSE 的末次变更、并发通知合并、锁忙重试、代次停止、原退避及 SSE 事件识别。项目合同检查通过。未连接真实服务、未读取或写入用户阅读库、未部署。

## 2026-12-31 Trae 部署渠道退役

- 用户取消接入任务 `ovy2ij`；旧 Makefile 配置、帮助入口、发布目标及脚本已移除。不改变 Cloudflare Pages、EdgeOne Pages、集群或官网代码。
- 实测 `make -n` 对比原 Makefile：15 个现有站点发布目标的命令逐字相同；Trae 目标返回无规则（exit 2），帮助不再列出；项目合同检查通过。
- OPC 产品登记对应的公开 Trae 站仍响应 HTTP 200，官方 CLI 预检缺会话上下文（exit 3），未执行线上删除或部署。

## 2026-12-31 virgo-auth Go 工具链统一

- 按用户统一 Go 版本，将 `deploy/virgo-auth/go.mod` 从 1.25.0 提升至 1.27.5；CI 已从该文件读取版本，无需重复固定。运行镜像只复制静态二进制，Alpine 基础镜像不变。
- 本机实际 Go 1.27.5：`go mod tidy -diff` 无变化、`go mod verify` 通过、三组测试包通过（禁用外部 PostgreSQL DSN）、`go vet ./...`、本机 `go build ./...` 与 Linux amd64 无 CGO 交叉构建均通过。无依赖版本变化、未发布或连接真实服务。

## 2026-12-30 随记独立入口与本机笔迹（候选）

- 基线 8575610，前 V2 功能差异 3-way clean；未合入 441f2e7 发行历史。TS typecheck / Vite build PASS。
- Chromium 1440/768/390×浅深 6/6（合成笔指针，非真实触控笔）；旧 reading/mobile 回归初次48/51，其中3项过时断言/选择器调整后3/3。SQLite 核心 8/8（候选实际编译，临时空feature区分共享target旧5项缓存，特征已恢复，详见证据）。
- 台式/手机/平板均可导航至随记，笔迹原生关闭重开可恢复，CAS/非法容量/不覆盖正文已证。本地浏览器mock只验证UI重挂载，不声称原生包安装。当前连接V2425A Android17 1260×2800为手机，不是平板。未装、卸、发布、使用真实数据或改权限；需合并网络解析补丁后统一签发PC/Android，并由用户真实平板笔验收。


## 2026-12-31 随记 R06.6/R07.1 应用候选

- 基于 origin/main ff2f162，复用已验证的 R5 BlockSuite 原生引擎与独立随记候选，保留现有文章代理保存、分享、同步和主工作区修改，不涉及官网。
- 实际 Chromium 1280/768/390 三端（合成内容）：选择真实原生文字并转换二级标题、复制实际 Markdown、插入手写图片块、真实拖动绘制、返回编辑并直接继续输入、插入 PNG 块、保存后退出重开与重新编辑向量 3/3。原始五种尺寸 320/390/768/1280/1440 × 浅深及旧手写 11/11；四套方案、缩略索引 dock、启停排序默认、320–1440 工具栏无半截按钮 1/1；长画布平移绘制、拖动矩形橡皮、撤销、内层滚动与末笔 1/1。
- 本机 Mac arm64 开发 app 编译、adhoc 严格验签成功；未安装、替换真实应用或读取实际数据。原生安卓 WebView/触控笔压力测试、跨端媒体同步、完整媒体导出和高级工具仍待后续验证/实施。本次非生产发版。
- Android arm64 debug APK 亦实际构建完成；apksigner v2、单 ABI arm64-v8a、ZIP 压缩数据完整性均通过（当前源码 0.1.2/1003，未修改版本号）。未在用户设备安装；已装更高版本或不同签名时不得为测试而卸载用户应用。Rust Rich/legacy ink 各 3/3；原生 Tauri mock IPC + 冷重开、个人随记不走文章同步各 1/1；媒体/方案/笔迹及原文辅助测试共 11/11；typecheck、fmt、合同检查通过。

## 2026-12-31 随记 Android USB 视觉复验

- V2425A / Android 17，真实 WebView 360×800dp、1260×2800 物理像素。使用独立 debug applicationId `com.sumery.virgo.visualqa` 与正式应用并存，临时 Gradle 路径和生成文件已还原；正式包最后更新仍为 2026-12-29。
- 真机发现深色正文 #121212 几乎与 #0f0d22 背景相融；修复 BlockSuite ThemeObserver 在设置主题之后才启动导致的初始浅色状态，实测编辑及阅读正文 #eaeaea，阅读无 contenteditable。统一手写底色、留出系统安全区。
- 手机随记收起项目工具栏和重复标题，紧凑返回/标题/状态/更多，记录模式分段；格式工具按钮 44dp，自适应容量；手写主要工具单行图标，笔宽点和 px 可见，返回编辑固定右侧，笔宽调整和次要工具展开。真机初始工具条 691dp 滚动宽超出 346dp，最终 346/346，画布底部 757dp 未覆盖三键导航区。实际点按新建、文字输入与保存、复制操作、阅读、手指绘制、冷重开笔迹、切换笔/橡皮（3px/24px）及返回编辑已执行。
- 最终 APK debug 构建安装成功；`notes-integrated.spec.ts` 与 `notes-r06-r07.spec.ts` 16/16、TypeScript、contract check 通过。Impeccable doctor 发现设计上下文陈旧；CDP detect 因手机 WebView endpoint 缺 browser-level websocket 不能扫描，已做源码探测及实际屏幕复核。真机为手机，未验证物理平板、压感笔或正式发行签名，未触碰真实文档数据。

### USB 扩展边界验证（同日）

- PR #19 已安装独立 QA 包：实际 360×800dp 手机验证 100 段长文、工具方案复制/排序/启停/默认、图块后的续写、空笔迹、笔迹恢复及橡皮尺寸/拖擦/撤销重做；长手写图块 480dp 高、708dp 内容、实际触控滚动 227.7dp。普通 PNG 使用合成文件经真实 WebView File input 注入，不访问私人相册；真实键盘提交后顺序为图块、文字。测试结束恢复手机原深色与竖屏设置。
- 发现 IME 平移视觉视口时工具栏出屏，以及真实 800×360dp 横屏正文被旧桌面外壳挤出。修复视觉视口布局及短高紧凑布局，真机 WebView 临时注入样式已验证一级标题修改及横屏正文 216dp；这不是新 APK 的正式复验。IME 新包已构建，vivo 安装未取得最终确认，停止自己的安装会话；含横屏修复的最终前端 build 和 17/17 Chromium 回归通过，尚未构建/安装最终 native APK。正式包、数据未变更。
- Impeccable Doctor 6 项均属上下文/配置维护发现，不代表 UI 检测通过；实际截图另行验收。手机无搜索和 PC 折叠索引入口，未提供自由手写颜色；不虚报功能。平板实体笔尚未实测。

## 2027-01-01 随记 R07.1 视觉及交互还原补正（候选）
- 任务 a2cmrf，隔离基线 PR#19 的 d5bf40ddcabcb26a103766c6f71185e7f7594b2b。用户确认稿《Virgo-随记-R07-编辑功能与方案(1).html》不是新提案：实际旧应用弹窗 440px 窄单列无分类、无预览、无明确存储提交，旧测试仍 1/1 通过；以真实运行截图定位差距。
- 真实组件替换为三栏（方案列表/可检索分类功能库/已启用项排序），按现有主题令牌适配平板双栏、手机纵排，预览分 PC/平板/手机；完整 SVG 图标来自已批准稿。实际工具栏保留 More 固定尾部且按实际可用尺寸计算容量，平板竖栏与移动端触控目标适配。现有 BlockSuite 原生命令不变，19 项可执行，18 项未接入明确禁用。四套默认方案按当前可执行能力裁取批准集合，自定义与修改过的旧方案不覆盖，仅精确匹配旧初始方案才升级。
- 显式保存、保存默认、撤销、复制、重命名/新建/删除确认；切换方案不丢当前弹窗未保存草稿。拖动用指针捕获、rAF、固定浮层与 transform，拖动过程中不写 localStorage、不重排 React 源状态，用户松手只更新草稿，保存才写。
- Impeccable doctor 指向目标文件实测 6 项（sidecar 陈旧、品牌文档路径失效、virgo 色值漂移、DESIGN 过长、buildPath 未设置、hook 未装）；本轮不改其他产品/全局设计文档，不虚报门禁通过。make design-check 在该精确基线没有目标，未绕过；另做实际 Chromium 截图、尺寸与真实原生命令回归。证据见候选工作区 apps/desktop/.scratch/r07-fidelity/，原设计稿及用户原工作区不改。
- USB 仅只读核实正式包 v0.1.3/1005，未读取私人内容或安装；最终本轮视觉通过范围为实际 Vite 应用+Chromium合成数据（BlockSuite真实编辑引擎，Tauri bridge mock），不代替实际Android/iOS WebView、物理平板笔、生产发布或用户验收。
- 最终前端构建成功；方案迁移/排序单测 6/6；稳定产物真实 Chromium 17/17（格式、混排、手写、设置/排序、5 视口双主题及短横屏），新增独立方案新建/改名/重载持久化/删除确认路径 1/1；任务契约 check 与 git diff --check 通过。另一次运行与本轮重建产物重叠造成 1 次加载失败，保留 e2e-overlap.log；最终固定产物复测全部通过。

## 2027-01-01 · R06 收件与 R07 手写集成

- 对照稿：Virgo-精简与离线收件-R06-设计.html（SHA-256 17389aeaf3e3e0c6947f687e847495681df12416e5ab65030cb1c69758be4557）。
- Chromium 的两份 spec：收件界面以受控桥接输入驱动真实 React，随记使用真实 BlockSuite。320/390/768/1440 CSS px，含浅深色、筛选、目录归类、删除取消确认、实际剪贴板与弹性搜索；真实笔迹块在正文中段和空段插入、保留 ID 重编辑、撤销、取消、存储重开。
- 分别核验原生层：4 个 desktop/reading 测试，57 个 core/reading 相关测试；本地 HTTP fixture 验证断网入 SQLite、重开去重、联网后通过配置的代理取得正文。浏览器的受控桥接不代替端到端设备验收。
- 此轮未将应用安装到用户手机，亦未验证 Android 系统分享面板和压感设备。
- 最终门禁：`make check-quick` 63 秒通过（workspace Rust fmt、clippy、tests，桌面与静态站构建）。两个聚焦 Chromium spec 共 15/15，18.1 秒。
- 目录补验：新增 reading.sqlite 目录、关系与一次性迁移标记，创建和归类同一事务；WebView 旧格式只在原生提交后清除。目录原生 2/2：关库后仅复制 reading.sqlite 至全新目录可恢复；坏迁移不留下部分行或迁移标记；重启、去重、事务回滚与外键级联通过。补后 Chromium 15/15（18.3 秒），第二次全仓 make check-quick 亦通过（98 秒）。布局偏好仍为 WebView 级数据，不宣称跨端同步或备份服务。
- 15:55 用户确认整版，只调卡片分类标签：文字 12px、色块高 20px、水平 4px，触控行保留 44px；不改变布局分配，标签仍可键盘定位。320px 沿用目录收纳，390/768/1440 验证实际尺寸与键盘操作。
- 最终标签实际 Chromium 用例 15/15（17.3 秒），浅/深色四宽与卡片细节均留有图像；实机触摸、系统分享和手写压感仍待用户体验验收。

## 2027-01-01 · Virgo 官网 R01

实际源文件渲染中英文；320/390/1440 三宽 Chromium 6/6；无横向溢出、无 JS 异常；预览切换、金额档位、切换语言、隐私页通过。实际公开 CDN 旧版 r2 macOS/Windows/CLI 和 r3 Android 完整下载 SHA256 与公开清单一致；仓库对应文件同样 4/4。原生 R06 截图来自候选应用的真实界面，合成测试数据，不代表公开发行。
源站实际 nginx 1.29 测试容器中 HTML 中英文、内容哈希 CSS/JS gzip + Vary；HTML 缓存 60 秒，内容哈希资产 1 年 immutable，截图 7 天，安全响应头全部保留。CDN 规则通过 artifact 配置检查；线上部署后需实测 CDN 是否同样兑现响应头。

### 2027-01-01 · 收件箱代理快捷保存

收件框与剪贴板分别新增代理保存/代理导入，单条、批量复用原生 proxy-only 入队，保持下拉网络偏好。未设置代理时不入队、不清除待处理链接，并有明确提示；批量受阻的链接保留。原生后台仍受既有暂停和联网门禁控制，本轮不声称解决 Android WebView 错误报告网络状态。320/390/1440 的真 React + 受控 Tauri IPC 证据由 `proxy-quick-save.spec.ts` 提供，不代替手机验收。

### 批量导入三态策略

批量面板独立选择 fallback / proxy / direct，按文章持久化 parse_route；普通 auto 的全局超时开关仍与批量无关。明确 fallback 仅实际可确认的连接故障或超时触发一次代理；HTTP 错误、非法 URL、禁止的重定向或未识别为网络 I/O 的故障不代理。显式直连与 fallback 的直连阶段不调用图片回退服务，代理阶段仍使用同一个代理客户端。14 个 focused Rust 网络测试与 8 个 Chromium IPC/布局测试通过；真实 Android 系统网络状态仍需验收。对未知 DNS/TLS 错误不猜测回退，避免将非网络策略失败转成代理请求。

### 2027-01-01 21:10 · Android 手机真机验收（1011）

V2425A / Android 17，覆盖安装官方同一签名 APK 1011，首装时间保留，SHA256 e473d4f303893fb68a4ffb59283cf0d52c2d928a1dba70815c3793b2f451d269。真实 UI 输入合成链接，通过 USB reverse 连接仅允许测试目标的本地受控 HTTP 代理：手动代理保存和剪贴板代理导入各成功一次；批量全部代理两篇各代理一次；优先直连测试在 10 秒超时后代理一次并成功解析；仅直连测试 10 秒超时、排队失败 1、代理请求 0。实测证据截图与代理日志在 /tmp/virgo-phone-qa-20270101。6 篇合成文章全部删除，恢复原代理 127.0.0.1:7890、超时 10 秒、全局自动回退关闭，移除测试 reverse。手机本轮通过；平板与 PC 尚未验收。旧离线 WebView 信号和手写问题未归为本轮已修复。

### 2027-01-01 21:15 · Android 平板真机验收（同一 1011）

iPA2673 / 实际横屏 3840×2512，覆盖安装同一正式签名候选，首装时间保留。手动代理、剪贴板代理各成功一次；全部代理两篇各成功一次；优先直连超时约 10 秒后代理成功；仅直连超时失败且代理日志无对应请求。初次快速连续点击下拉选项与导入出现两条直连失败，未确认选择值已更新；删除后复测、明确确认已选全部代理再导入，成功。本轮共有 8 条合成记录（含该次失败两条）已全部清理，原收件数 0 不改变，原代理 7890/超时 10/全局回退关已恢复，reverse 已移除。额外发现：收件箱顶栏在 0 篇时显示 2 未读，增加测试文章时保持 +2 偏差，清理后仍 0/2；需单独排查统计口径或残留标记，不在本轮擅自修改。证据 /tmp/virgo-tablet-proxy-20270101。PC 待验。

### 2027-01-01 21:28 · macOS 真原生候选验收

同源码 release 构建，QA 专用 Bundle Identifier com.sumery.virgo.proxyqa、临时 HOME 与独立原生 reading store（不覆盖用户应用、不复用真实文章数据）。实际 AppKit/WKWebView 界面输入、点击及剪贴板导入：四条显式 proxy（两快捷按钮、两批量文章）均被受控 HTTP 代理收到一次并成功解析；fallback 在约 10 秒后代理一次并成功；direct 到 10 秒超时且无代理请求。关应用后独立 SQLite quick_check ok，6 条持久化逐行验证 (4 proxy ok / 1 fallback ok / 1 direct failed)，明确错误文本「当前策略仅直连」。受控测试证据为临时 QA 目录中的 app log、路由日志、SQLite 查询及截图，未发布或覆盖实际客户端。原始用户应用的进程未被停止或替换，仅关闭 QA PID 和 fixture；测试数据仅存在合成 QA 存储。手机、平板、macOS 本轮均 PASS；Windows/iOS 未测试。Android 与 macOS 因构建生成的本机绝对路径和未关联 schema 变更已恢复，不提交生成噪音。

### 2027-01-01 · 0.1.3 正式包候选补修

已授权 R06 精简与代理批量策略进入正式 0.1.3；Android 1012 在已同签升级的 1011 之后。原生 Android ConnectivityManager 使用 activeNetwork/INTERNET 能力（不强制 Android 的互联网探测成功，局域网代理仍可工作）；UI 和解析队列共用状态，原生 worker 开始解析和失败时再次读网络状态。断网不将 pending 伪装成失败。窄屏手写初始可见模型上缘按视窗高度和缩放定位；统计只把可阅读文章算作未读，排除随记和待解析条目。
真实 Rust 代理网络用例 14/14，客户端 clippy 通过；Chromium 聚焦用例 24/24（离线代理通过受控 Android IPC 复现 WebView navigator.onLine=true 而系统离线，恢复后 gate + resume；390/1440 顶边斜线模型 Y 变化非零，保存重开原块）及平板 768px 未读计数独立 1/1。此处是浏览器受控桥接与模型实际行为，不冒充新的 1012 真机验收；新包实体设备测试仍需相同证书安装后完成。macOS 继续现有公开未 Developer ID 签名、未公证契约；Windows 公版以真实 Windows x64 runner NSIS 构建，未实体安装。

### 2027-01-01 23:04 · 0.1.3 Android 1013 统一应用对话框

依据用户本地提交 35b4790 的原设计，精准并入共享 ActionDialog 和旧提示调用；补齐随记版本恢复、收件删除、浏览器导入及 Android 另存为目标。保留真正的 Android SAF 系统文件选择及权限提示。生产源码未再直接调用 window.confirm/alert/prompt 或 Android 业务 AlertDialog。Chrome 实际界面（390/768/1440 深浅色）、Esc、焦点、取消/确认、浏览器导入与 Android 保存目标 IPC 用例共 15 项通过；make check-quick 绿（73s）。
iPA2673 真机：同正式签名覆盖 1012→1013，安装首时刻仍 2026-12-30 19:29:22。实际暗色主题删除随记、文章以及 HTML 另存为目标均呈现应用对话框。取消和系统 Back 保留合成随记，确认仅删除合成随记；实际 IANA 文章解析后另存为取消，选择其他目录才召起系统 SAF，返回不写入；删除取消保留文章，确认后恢复原 0 文章/0 未读及原 2 条随记。未改网络/旋转/原数据，不传含私人内容截图。APK SHA256 dc27ba02da0621a4bc29d6dff09e0a2510fe03ad55a55763448f34fb76f887b2。旧 1012 不再作为正式发行候选。

### 2027-01-02 · Firefox 复用 DSH 会话（Theo V06）

以 9b5946f 为基线，用隔离临时 profile 装载 Firefox Developer Edition 扩展，绑定两个回环测试站点，用 Virgo 实际的 `openSession` 方法点击打开同一个合成会话。修前进入回退 1 次、目标收到 2 次导航、最终有 2 个会话标签；修后不回退、导航 1 次、最终只有 1 个。没有读取日常标签或使用现役 DSH。Node 10/10：包括复用/新建成功回执、延迟查询过期后不导航、拒绝请求时允许页面回退、聚焦失败不重复打开。此轮 3080 实测未改变发送方或 Tauri 行为；未验证已经开始且迟迟未返回的浏览器导航。

同一 PR 的端口补验：DSH 宿主以实际 Web 端口构造链接；只有缺少宿主的回退才固定 3080。对 3081 仅增加两个精确回环**目标**来源，不新增发送方权限。双端口假标签共存时始终选中同源 3081；3082 和非回环地址均拒绝导航。此项用不联网的浏览器 API 夹具验证，没有访问现役 3081 或检查用户会话。
