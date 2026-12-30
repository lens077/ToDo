# Virgo：品牌图标与验证

R4 A「任务与证据双列」，在任务勾选、证据列与琥珀卷尾里保留 Virgo 的辨识度。可提交的唯一图标源是 [8 份品牌原稿](../apps/desktop/icon/source/README.md)，使用 SHA-256 固定出处。不同格式只做衬底、系统裁切安全区、衬底对比与光学尺寸适配，不重绘核心形状。

## 使用位置

| 入口 | 资源 | 策略 |
| --- | --- | --- |
| 应用栏、官网品牌标识 | 两个 `public/brand-mark-{light,dark}.png` | 跟随系统浅深；22px 应用栏选光学版，官网选完整图形 |
| 浏览器标签、书签 | 两个 `public/favicon-{light,dark}.png`；`favicon.png` 回退；网站 `favicon.ico` | 光学版 16px，不靠 1024 图硬缩；无偏好支持时使用有衬底回退 |
| 网站和应用的 Apple Touch | 两个 `public/apple-touch-icon.png` | 180px、全铺衬底，由系统裁形；不是 iOS 原生安装资产 |
| 网站链接预览 | `web/public/favicon-512.png` | 保留原有 OG 路径，换成新图；不承诺第三方平台的缓存已刷新 |
| Web App 安装 | `apps/desktop/public/icon-{192,512}.png` 和 `icon-maskable-512.png` | Manifest 分开声明普通和 maskable；后者完整衬底且主形在内接安全圆 |
| macOS Finder/Dock、Windows 应用/NSIS、Linux deb/rpm | `apps/desktop/src-tauri/icons/` | 同一深色固定版；ICNS 含普通/Retina，ICO 含 16/24/32/48/64/128/256，Linux 由 Tauri 使用现有 PNG 清单 |
| Android 旧版、系统分享/启动器 | `mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}` | 五密度和圆形回退；Manifest 使用既有应用标识与新接入圆形资源 |
| Android 8+ 自适应、Android 13+ 主题图标 | `mipmap-anydpi-v26/` 与 `mipmap-anydpi-v33/` | 前后景分层，由启动器提供实际蒙版；108dp 前景通过直径 66dp 安全区，API 33 单色从批准的单色原稿生成并引用独立 drawable vector，由系统着色 |
| 自动启动画面与系统菜单 | 默认跟随系统/应用图标 | Android 主题未实现独立 Splash 图层；macOS 只有产品名称菜单，无 Virgo 托盘状态图标；不增设入口 |
| iOS 原生 | 无 | 当前项目未维护 iOS 宿主、AppIcon Asset Catalog 或发布构建；不造空设置 |

官网实际引用的四张演示图 `goal-normal.jpg`、`inbox-list.jpg`、`reader-start.jpg`、`audit-dark.jpg` 由真实 React 页面和内置合成数据重新截图，无历史标识混入；不改文案、下载链接、截图说明或旧未引用证据。

## 生成与复核

使用仓库 `.node-version`、锁定依赖版与对应 Playwright Chromium，离线时复用已安装浏览器缓存。初次环境须有 Playwright Chromium；本命令不安装依赖或浏览器、不签名或发布。

```sh
pnpm --filter @todo/desktop icon
node scripts/generate-brand-icons.mjs --check
pnpm --filter @todo/desktop build
node scripts/capture-website-screens.mjs
node web/build.mjs
pnpm --filter @todo/desktop test:identity
```

`--check` 不写文件，核对 8 个原稿 SHA-256、47 个派生文件逐字节复现，并测量 Android/Web App 蒙版安全区。不同 Chromium 版本的抗锯齿/编码可能不同，请用锁定浏览器复核。纯浏览器截图不是 iOS、Windows、Linux 或 Android 真机验收；macOS iconutil 解析 ICNS 也不是产品启动、安装或 Dock 实验。独立的 Android AAPT2 验证只编译、链接图标资源，不安装 APK。

回退以原提交 `441f2e7b31cc86464f7e6020848a56af5a02fb16` 为基准，不需要迁移数据。合并前不采用该隔离分支即可；以后若单独合并本次变更，回退相应图标提交（包含源码引用与生成资产），不操作旧安装包和用户目录。
