# Android 官网发行签名与升级门禁

## 发行身份
- 应用 ID：`com.sumery.virgo`；长期发行证书 SHA-256 `460de9f581b8bb41b2b571d10b53280ac9badd7bff4f5a1e95e461d089a539b5`。
- 自持 Android APK 发行密钥，不需要付费或 Google Play。私钥是加密 PKCS12，别名 `virgo-android-release`，严禁归入 Git 或公开上传。默认本机路径 `~/Library/Application Support/Sumery/Signing/Virgo/virgo-android-release.p12`；密码由 macOS Keychain 保管。非 Mac 环境应通过维护者的安全凭据注入，不写进仓库。
- 本机有一份加密副本，并已验证可读取。它与主密钥位于同一台电脑，**不是独立灾难恢复备份**。维护者需另外保存密钥到可靠离线介质与独立备份密码；不能丢失或更换长期签名身份。
- 更换至此证书之前的旧包和 QA 包不能直接覆盖升级；先同步/导出重要数据，卸载会清除应用私有数据。永久保留历史发布文件和对应 checksum。

## 每次发布
1. 从已验收的源提交构建 arm64 APK；Android 配置 `apps/desktop/src-tauri/tauri.android.conf.json` 的 `bundle.android.versionCode` 必须严格大于上个公开版本，版本目录不得覆盖。
2. 使用 `scripts/sign-android-release.py INPUT.apk OUTPUT.apk --version-code <new> --previous-version-code <last-public>`。脚本校验包名、版本号、arm64、证书 SHA、v2 签名、16KiB 对齐；不读取或打印受保护的用户数据。默认 SDK Build Tools 36.0.0，Keychain 项 `Sumery Virgo Android release signing`。
3. 独立 ARM64 模拟器 fresh install：真实 ACTION_SEND 冷/暖分享、首次进入 await 后正文确实渲染，不依赖退出重进；观察解析失败保留 URL；同签名覆盖安装，已保存项目/文章实际可读，验证永久 files 目录而不是 cache。记录真实设备、系统、版本及证据。
4. 将最终合格的已签名 APK、SHA256SUMS 放入新的 `web/public/dl/releases/<revision>/`，双语下载链接、说明一致。不得把 QA 或尚未通过实际数据持久化验证的 APK 放到官网。
5. `make site-build`；检查链接与文件校验和。提交、正常推送到 GitHub main，`make pages-deploy-eo`；对实际公开 URL 完整下载，重算 SHA 并验签。Cloudflare 和 K8s 源站走现有独立发布流程；若集群异常，暂停滚动，不以边缘发布证明源站同步。
