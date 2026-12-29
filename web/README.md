# Virgo 官网（海外站，Cloudflare Pages）

主域 `https://virgo.apikv.com`；镜像 `virgo-pages.apikv.com` 与 `virgo-overseas.pages.dev`。
纯静态、零依赖，Node 26（CI 固定 26.12.1）与 pnpm 12。

| 路径 | 作用 |
| --- | --- |
| `build.mjs` | 渲染 `dist/`：`/en/`、`/zh/` 两份完整页面，外加根路径的语言路由页、`sitemap.xml`、`robots.txt` |
| `src/content.en.mjs` / `src/content.zh.mjs` | 两种语言的全部文案。两份结构必须一致，构建会校验，缺一段直接失败 |
| `src/page.mjs` | 新版骨架（首屏 / 任务对账 / 阅读与随记 / 项目智能开发预览 / 数据与边界 / 个人免费与商业支持 / 下载 / 页脚），见 [新版设计](../docs/website-redesign-2026-12-29.md) |
| `src/art.mjs` | 原首屏产品物件（历史实现）；新版使用实际应用截图 |
| `src/site.css` | 新版暖白纸面、琥珀色强调与深色预览区的响应式样式 |
| `src/site.mjs` | 站点常量：Pages 项目、Umami 站点 ID、备案信息 |
| `public/` | 原样拷进 `dist/`：品牌图标（`work/tools/brand-icon/out/virgo/`）、界面截图（`screens/`，桌面端 mock 数据；桌面端界面目前只有中文，英文页图注已注明）、`_headers` |
| `deploy/k8s/` | `virgo.apikv.com` 的镜像与清单：nginx 静态站，经 `default/cilium-gateway` 的 https 监听 |

新版双语文案以 `src/content.*.mjs` 为当前来源，`docs/site-copy.md` 为历史稿；事实与英文术语按 `PRODUCT.md` / `CONTEXT.md` 对齐。

## 语言

- `/` 是路由页：用户点过顶部的语言切换就按那次选择（`localStorage` 的 `sumery.lang`），否则取 `navigator.languages` 里第一个 `zh` 或 `en`，都没有就用英文。
- `/en/`、`/zh/` 是完整渲染好的静态页，互相用 `hreflang` 标注；直接打开哪个就是哪个，不会被自动跳走。
- 没有 JavaScript 时根路径显示两个语言链接。

## 构建与发布

```bash
cd web
pnpm run build      # → dist/
pnpm run preview    # 本机 http://localhost:5191
```

在仓库根目录用 Makefile 发三端（同一份 `dist/`）：

```bash
make site-deploy          # 三端一起发
make pages-deploy         # Cloudflare Pages → virgo-overseas.pages.dev
make pages-deploy-eo      # EdgeOne Pages → virgo-site（域名 virgo-pages.apikv.com）
make k8s-deploy           # k1 集群 → virgo.apikv.com
```

`pages-deploy` 需要本机已登录 Wrangler；`pages-deploy-eo` 需要 EdgeOne CLI 已登录；
`k8s-deploy` 会构建 amd64 镜像推到 TCR，再 `helm upgrade` 到 `virgo` 命名空间。
日常 k8s 发布走 CI + ArgoCD，`make argo-apply` 只负责注册 Application。

集群连 GitHub 不稳定，ArgoCD 的源是 GitLab 镜像 `sumery/virgo`；CI 每次会回写
`values-prod.yaml` 的镜像 tag 并把 main 推到 GitLab。`virgo.apikv.com` 的 Pangolin
资源目标是 `10.10.31.240:443`（HTTPS，保留 Host）。

GitHub Actions 的 Secrets：`TCR_USERNAME`、`TCR_PASSWORD`、`GITLAB_TOKEN`、
`EDGEONE_TOKEN`、`CLOUDFLARE_ACCOUNT_ID`、`CLOUDFLARE_API_TOKEN`。缺 Cloudflare
token 时该步骤只 warning 并跳过。

## 统计

页面加载自托管 Umami（站点「Virgo 官网」），统计三个生产域名：
`virgo.apikv.com`、`virgo-pages.apikv.com`、`virgo-overseas.pages.dev`，不带查询串。
canonical、sitemap 与 `hreflang` 统一指向主域 `virgo.apikv.com`。按钮事件用
`data-umami-event`：`notify`（`from` = status / hero / get）、`lang_switch`（`to`）。
