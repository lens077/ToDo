# Virgo 官网刷新 · 2026-12-29

## 设计来源

经用户确认的 HTML 原型：原工作区 `.project/design/website-refresh-2026-12-29/index.html`。采用暖白纸面、琥珀色强调、产品截图为主的展示方式，并保留正常 Web 导航。正式生产源为 `web/src/{content.zh.mjs,content.en.mjs,page.mjs,site.css}`，不是直接发布原型：移除评审栏与候选内容、补齐中英文静态页面、下载版本和真实链接、赞助/隐私/备案/语言切换。

- 实际截图：`web/public/screens/{goal-normal,reader-start,inbox-list,audit-dark}.jpg`，均为真实界面与合成演示数据。
- 项目智能区标注开发预览，不承诺未完成的生产功能。
- 个人免费；商业组织建议 ¥299/年自愿支持，不构成许可证购买或功能解锁。
- 下载沿用已发布产物和校验和；禁止将桌面浏览器视觉验收宣称为原生多设备功能验收。
- 保留旧链接锚点、搜索引擎元信息、双语路由、统计事件及原赞助交互。

## 验证与发布

- `node web/build.mjs` 构建生成中英文首页及隐私页。
- Playwright 在 Edge Beta Chromium 实测简体中文、英文 × 1280 / 768 / 390px，共六种场景，检查页面横向溢出、图片解码、锚点、下载链接、语言切换、隐私、安装与赞助展开，无实际支付。
- 对四种当前下载包逐一验证 SHA256；历史安装包路径保持不变。
- 官网发布遵循 `web/README.md` 的 EdgeOne、Cloudflare 与集群发布边界。仅宣称实际通过的生产渠道，不将 Git 提交等同于所有镜像已部署。
