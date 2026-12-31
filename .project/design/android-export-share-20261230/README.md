# Android 已保存 HTML：复制位置与分享完整文章包

基线 r4 `568be66d81db7ae40a8c2e3f0069a5495a284758`。用户 2026-12-30 20:40 授权在独立候选落地两个 Android 保存后入口，不涉及产品发布/同步服务/PC改造。

## 交互与数据契约

- HTML 成功提示显示真实 MediaStore `Download/Virgo/...` 或用户选定 SAF 树下相对位置；「复制保存位置」用原生 Android 剪贴板复制相对展示路径和原记录 `content://` URI。不会伪装成 PC 文件系统绝对路径；记录代表保存当时位置，不声明以后文件一定还存在。
- 卡片常驻「已保存」可展开两动作；提示12s消失后仍可以找到。旧 HTML 记录可复制已有位置，但没有完整文件清单，分享必须重新保存一次。Markdown 不出现分享完整 HTML 文章包。PC 原打开目录、复制绝对路径、保存方式无变动。
- HTML 每次选独立包裹目录（原名+8位随机后缀），保持 `img/` 相对文件名；避免重复另存时独立图片自动改名后正文引用错位。逐文件校验实际发布显示名和 MediaStore 实际相对目录。
- 发布完成后在 app 私有 files 内按文章id的 SHA256 命名原子写入 native receipt：随机 id、文章 id、主位置、确切 `content://` + 相对文件名 + 大小 + SHA256。Web 只拥有 receipt ID，不提交待打包的文件列表；重启后可凭原有 MediaStore 所有权或 Android SAF持久授权读取，不扫描下载目录。如果另存 MD 最近记录仍遵循原最近一次导出的现有规则。原有本机 localStorage 记录只增加可选 `receiptId`。
- 用户显式点击才打包，ZIP 含原 HTML/已保存 `img/`。仅 receipt 内同一篇文章的文件允许读取；校验内容未改、缺失拒绝；200MiB/4000文件限制；拒绝路径穿越、非HTML/图片条目、重复不区分大小写的名称和 URI、非 content URI、变更文件。失败删除仅本次生成的临时 ZIP，不动已有导出。发布失败尝试撤销仅本次新建文档，不删除任何文件夹或用户其他文件。原文仍含未成功本地化的远程图时，只打包实际已保存图片，不能保证离线有未下载的图。
- Android chooser `application/zip`，FileProvider 新窄路径 `article-archives/`；已有其他 provider path保留，授予此 ZIP 临时只读权限，不给接收者整个目录。分享名称来自保存的主文件标题。生成 ZIP 位于 app 私有 cache，过24h在下一次启动/分享时清理（也可由系统回收），不删除刚分享且接收应用可能仍读取的文件；缓存最多8份，满时明确提示，不猜发送成功或自动选应用。取消 chooser 不算分享成功，未删除源文件。无新增 broad storage 权限。

## 实际验收与限制

- Kotlin真实源码 JVM probe 19条正反断言；两张16×16有效PNG+HTML精确ZIP，路径、重名、重复URI、file URI、缺失、同长篡改、超大小、失败清理全部过关。真实 Chromium 离线解包后图片均16×16、0 HTTP。中文ZIP名 EFS UTF-8 标志正确，Python标准 ZIP 提取正常；本机旧 `/usr/bin/unzip` 的 locale 对中文文件名兼容不佳，并非 ZIP 内容丢失。
- 前端 TS/build PASS，Chromium Android synthetic IPC 3/3（立即、重启、旧记录重新保存、失效反馈、无未点击分享、长路径宽高及无横向溢出）。一轮测试导航查错导致超时，改用真实底部导航后通过。第一轮真实 emulator 长路径被压为竖条；第二轮 CSS 使消息单独整行，成功截图三动作在同一行。
- 两轮 Android arm64真实 release APK构建成功；仅独立 `emulator-5580` 空 AVD（`ro.kernel.qemu=1`、`sdk_gphone64_arm64`）安装测试签名候选，飞行模式且 Wi-Fi/data关闭。真实 Android 17：导入合成HTML→保存 MediaStore→点击复制→实际粘贴到输入栏见确切相对位置和 `content://media/external/downloads/23`；分享打开真实 system chooser（没有外发）。
- 二图实测：仅在独立模拟器内通过同QA签名的测试 instrumentation 在合成DB增加明确的一篇文章及两张PNG，不读取任何真实文章。通过实际 Virgo UI 保存 MediaStore（图片2张），System chooser选本地 QA receiver （独立合成接收器），`application/zip`+实际 FileProvider只读授权，接收包恰好三条目（849/80/78 bytes），并验证HTML相对引用。
- 二轮最终版：Android SAF在专用 `Documents/VirgoExportQA` 目录授权后保存图片2张，完成提示真实布局；强停重启后从持久「已保存」入口成功分享，chooser 显示友好文件名 `Virgo QA two images - Sumery Virgo.zip`，本地接收器真实读取 ZIP 1070B（SHA256 `253d21c3dcbdecad79f2e9422a4a4089a4f8e25ac9c1090df3931cac51eb4024`）。三文件SHA与MediaStore版本完全一致；解包后实际Chromium断网加载两张16×16图片、0 HTTP。无外部应用/外部传输。
- 负例实际 Android：删除仅合成 SAF 对应的一张 PNG，实际点击分享失败、仍为 Virgo 主界面、没有 chooser，显示重新保存 HTML。原生异常文案较长，尾部小修映射为中文简短恢复文案，针对最终源码 `:app:compileUniversalReleaseKotlin` 实际2s PASS，未再次构建完整 release 或再次安装（第三次完整构建不必要）；负例底层失败机制在真实第二轮已验。跨供应商 SAF、真实手机/平板、ChatGPT/Codex/DSH 作为接收应用均未验。用户真实设备未操作，未签正式长期证书、未发布/上传/提交/推送。

## 证据与继续方式

仅合成资料的 `.scratch/export-share/` 包括 archive-test.log，Android 两轮构建日志、browser-final.log、kotlin-final-compile.log、emulator-save-final.png、emulator-restart-menu.png、emulator-saf-chooser-final.png、emulator-saf-receiver-final.png、emulator-paste.png、emulator-stale-final.png、received-saf-final.zip、received-saf-offline.png；本机测试接收器源码在 `native-probe/`（只用于独立 AVD）。正式测试：`apps/desktop/e2e/android-export-share.spec.ts`、`apps/desktop/src-tauri/gen/android/app/src/test/java/com/sumery/virgo/ArticleBundleArchiveTest.kt`。JUnit 运行依赖未缓存，独立实际 Kotlin JVM probe 验证了同一生产 archive 类和有效PNG，不能称JUnit已跑；未降低门禁。

未来和代理/网络修复分支合并时，重叠文件 `apps/desktop/src-tauri/src/reading.rs`、`apps/desktop/src/lib/reading.ts`、`apps/desktop/src/hooks/useArticleExport.ts`：保留代理分支的 route/network warning 参数/返回字段、原导出函数行为，再叠加 `receipt_id`/`receiptId`、Android native copy/share bridge 和 notice actions。并行代理的 `crates/todo-core/src/reading.rs`、`ReaderContextMenu.tsx` 本分支没有修改。保持单一现有导出权威、不可将旧复制路径当作 absolute PC path；不要回退现有网络提示。合并后重新走快门禁和一次统一 Android build，真实设备及正式发版由用户决定。
