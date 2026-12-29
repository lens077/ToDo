# 0.1.2-r2 桌面下载修订（2026-12-29）

状态：本地发布候选经核验，待实际提交、站点上线及线上校验。r2 是官网分发修订路径，不是应用内部版本升级；应用与 CLI 版本仍为 0.1.2。本轮仅发布既有 X v2/串文的 Mac/Windows 产物，原 Android APK 和原 0.1.2 下载目录完整保留。官网设计与营销文案改版另行审阅。

## 构建来源与校验

- Mac 源提交：8575610bc19adf972be579d8694f5dd91883e0ba。使用仓库既有公开分发规则生成 Apple Silicon .app.zip、CLI .tar.gz；发布包为 ad-hoc 签名，无 Developer ID 签名、公证，站点保留原 Gatekeeper 说明。
- Windows 源提交：31e92c58488e3c9d6370eafcc17b592ce8dec81a；相对 8575610 仅新增 CI Windows 构建 workflow，不含产品实现差异。原 GitHub 构建成果文件为 virgo-0.1.2-windows-x64-setup.exe，保留官网既有安装包名字 Sumery-Virgo-0.1.2-x64-setup.exe，字节不变。CI target x86_64-pc-windows-msvc，NSIS 安装包。未宣称实际 Windows 安装完成。
- 保留旧 Android 是由于发布新 APK 与旧 APK 的签名证书不同，覆盖更新不兼容；不要把 16:10 新 APK 作为旧用户更新包，避免卸载引致本地数据丢失。原签名私钥未访问。
- 新目录：web/public/dl/releases/0.1.2-r2/。三件产物和 SHA256SUMS；不存在新 Android APK。
- 原目录：web/public/dl/releases/0.1.2/。四件产物与 SHA256SUMS 全部不变，证据见 Git blob、校验表与本次真实 HTTP 下载结果。

| r2 文件 | SHA-256 |
| --- | --- |
| Sumery-Virgo-0.1.2-aarch64-apple-darwin.app.zip | bb60adad94e839768226f79dcf1092899d151c06b9851277c4a262e577bde6e5 |
| Sumery-Virgo-0.1.2-x64-setup.exe | 204b85f327474a7f1d5827eb4e2d0061de0faec1b2a8859d50dac1cd965109db |
| todo-0.1.2-aarch64-apple-darwin.tar.gz | 4517a1d12dcb0d275928b0be823b2dd47a451533950823ff3db7698767115b2b |

## 本地验证

- 原及新目录各自 shasum -a 256 -c SHA256SUMS 通过；原目录与 8575610 Git 文件逐字节一致。
- node web/build.mjs：两种语言静态站构建通过。dist 中英文各 9 个下载链接实例指向同一套正确资源；Mac/Windows/CLI 指向 r2，旧 APK、旧 Android 校验链接仍指向 0.1.2。
- 隔离 loopback HTTP 服务实际 GET 下载六个唯一资源并核对响应 HTTP 200 与 SHA256；此外旧全部 5 个文件 HTTP 200、SHA256 与 Git 原版一致。
- Mac app ZIP CRC 通过，内部 Info.plist 版本仍 0.1.2；Windows PE 容器可辨识（NSIS stub 为 x86，不能据此推断载荷架构；x64 目标由 CI 记录证明）。静态站构建物约 92 MiB，每个安装包未超过原有单文件大小。
- todo contract check --root .：PASS；git diff --check：PASS。
- 实际发布仍待执行，未安装客户端或触及原网站/集群。

## 发布操作（维护者执行）

1. 在隔离工作树审查并提交以下范围：本文件、web/src/content.zh.mjs、web/src/content.en.mjs、web/public/dl/releases/0.1.2-r2/。不要纳入其他本地界面、项目审计或生成文件。保留原目录。
2. 审查后快进 main，并推送已批准发布提交；独立工作树应保持干净。官网下载实际指向 EdgeOne 域 virgo-pages.apikv.com。用已有站点入口 make pages-deploy-eo 发布 EdgeOne；按既定流程同步 make pages-deploy（Cloudflare）。上线后实际 GET 官网中英文下载入口及两个 checksum 文件，再分别完整下载三件 r2 产物与旧 APK、核对 SHA256。只有满足线上证据后才记发布完成。
3. 同步集群源站时用既有 site-release-check、site-release-gate、site-release-build、site-release-push、site-release-write、site-release-mirror。注意实际 Makefile 的 site-release 依赖链没有 pages-deploy/pages-deploy-eo，不能以其成功推定边缘发布；在工作树非 main 分支上，site-release-write 会提交镜像 digest 至该分支而 site-release-mirror 固定 push main，因此必须在推送前确认 main 已包含 digest 提交、不能仅推旧 main。不要在用户有未审查变更的实际工作树强制清理/stash。
4. 已有私有对象存储 cold spare 不作为官网公开下载入口。若执行冷备，必须显式选择 r2 目录和版本，不能覆盖 0.1.2；本轮未读凭据。
5. 回滚：原下载路径完整保留。若本轮发布失败，仅还原本轮两个内容文件的下载版本引用（保持原目录）并按同一站点发布流程发布，禁止删除历史 APK。

线上校验目标：https://virgo-pages.apikv.com/dl/releases/0.1.2-r2/ 下三件新产物及 SHA256SUMS；原 APK：https://virgo-pages.apikv.com/dl/releases/0.1.2/virgo-0.1.2-arm64-v8a.apk，原 SHA256 5a57481f9d5f9594f240bc44cba5f6165e14461bf19e933920283bd5f9d47462。
