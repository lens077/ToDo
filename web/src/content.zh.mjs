// 中文页。文案出自 docs/site-copy.md（六屏骨架见 work/docs/brand/LANDING.md），
// 事实以 PRODUCT.md / CONTEXT.md 为准。改这里时同步改 content.en.mjs——
// 构建会检查两份结构一致。

const mailto = "mailto:support@looke.cloud?subject=" + encodeURIComponent("Sumery Virgo 意见反馈");
// 下载统一走 EdgeOne 边缘：主站 virgo.apikv.com 经 Pangolin 隧道，实测 ~0.6 MB/s，
// 边缘 ~3.4 MB/s。产物路径与桶对象键保持一致（dl/releases/<version>/<file>），
// 桶为冷备；发布与换版本流程见 docs/macos-release.md「未签名公开分发」。
const CDN = "https://virgo-pages.apikv.com";
const dl = {
  app: `${CDN}/dl/releases/0.1.2-r2/Sumery-Virgo-0.1.2-aarch64-apple-darwin.app.zip`,
  cli: `${CDN}/dl/releases/0.1.2-r2/todo-0.1.2-aarch64-apple-darwin.tar.gz`,
  apk: `${CDN}/dl/releases/0.1.2-r3/virgo-0.1.2-r3-arm64-v8a.apk`,
  win: `${CDN}/dl/releases/0.1.2-r2/Sumery-Virgo-0.1.2-x64-setup.exe`,
  sums: `${CDN}/dl/releases/0.1.2-r2/SHA256SUMS`,
  androidSums: `${CDN}/dl/releases/0.1.2-r3/SHA256SUMS`,
};

export default {
  hreflang: "zh-Hans",
  htmlLang: "zh-Hans",
  ogLocale: "zh_CN",
  langName: "中文",
  meta: {
    title: "Sumery Virgo · 任务与代码现实对账 · 给 AI 协作开发者的本地任务对账器",
    description:
      "Sumery Virgo 把项目里的 TODO.md 汇总成一个视图，用 Git 里的改动给每一项找物证，只报告差异，完成与否由你决定。本地运行，不需要登录。macOS（Apple Silicon）和 Windows（x64）v0.1.2-r2、Android（arm64）v0.1.2-r3 可直接下载。",
  },
  ui: {
    skip: "跳到正文",
    home: "Virgo 首页",
    nav: "页面导航",
    readIn: "阅读中文版",
    artCaption: "演示数据：一份 TODO.md 与它的对账结果",
  },
  brand: { kicker: "SUMERY · VIRGO", name: "Virgo", sub: "本地 · Markdown 是唯一事实源" },
  status: {
    label: "当前状态",
    text: "macOS（Apple Silicon）及 Windows（x64）已发布 v0.1.2-r2，Android（arm64）发布 v0.1.2-r3（修复首次分享阅读正文）；macOS 包未做 Apple 签名与公证，首次打开需手动放行。",
    cta: { label: "写信给我们", href: mailto, event: { name: "feedback", data: { from: "status" } } },
  },
  nav: [
    { href: "#how", label: "怎么用" },
    { href: "#bounds", label: "边界" },
    { href: "#views", label: "视图" },
    { href: "#free", label: "免费与赞助" },
    { href: "#get", label: "下载" },
  ],
  hero: {
    title: ["任务与代码，", "对一次账。"],
    lede:
      "和 agent 一起推进一个仓库，任务清单很快就不是代码的样子了：做完的没勾，勾了的其实没做完，agent 读到过期的一行，把已经完成的工作再做一遍。Virgo 把项目里的 <code>TODO.md</code> 汇总成一个视图，用 Git 里的改动给每一项找物证，只报告差异——<strong>完成与否，还是你来定。</strong>",
    actions: [
      { kind: "primary", label: "下载 macOS 版", href: dl.app, event: { name: "download", data: { from: "hero" } } },
      { kind: "ghost", label: "下载 Android 版", href: dl.apk, event: { name: "download", data: { from: "hero-android" } } },
      { kind: "ghost", label: "看它怎么对账", href: "#how" },
    ],
    fine: "v0.1.2-r2 · macOS / Windows；v0.1.2-r3 · Android · macOS 包未签名，首次打开需放行一次。Android 旧签名版本需先备份数据，再卸载重装。",
  },
  how: {
    id: "how",
    title: "三十秒，把清单对回代码。",
    sub: null,
    steps: [
      {
        title: "打开项目目录。",
        body: "Virgo 找出目录里所有的 <code>TODO.md</code>（以及声明了 <code>todo-spec</code> 的 Markdown），按来源分开列出，不需要登录，也不需要网络。",
      },
      {
        title: "看对账结果。",
        body: "每一项旁边是 Git 里能找到的物证：哪些改动、哪个区间。没有物证的、物证和状态对不上的，标出来。",
      },
      {
        title: "在原地写结局。",
        body: "完成、部分完成（<code>◐</code>）、失败（<code>⚠</code>）都在那一行写完，附一句说明。写回去的只有 Virgo 认识的那几个字节，文件里其他内容逐字节不动。",
      },
      {
        title: "agent 读同一份文件。",
        body: "<code>todo hooks install --agent claude|codex|deepseek-harness</code>，它在会话开始时读到的就是你刚对过账的清单。",
      },
    ],
    note: null,
    shot: {
      src: "/screens/goal.png",
      width: 1440,
      height: 900,
      alt: "Virgo 目标视图：正在推进、待办与已完成，右侧是任务详情",
      caption: "真实界面 · 演示数据",
    },
  },
  bounds: {
    id: "bounds",
    title: "它只报告，不替你改。",
    sub: null,
    items: [
      {
        title: "文件是事实，界面是视图。",
        body: "SQLite 只是派生的索引，随时可以从 Markdown 重建。删掉 Virgo，你的 <code>TODO.md</code> 还是一份普通的 Markdown，任何编辑器都能开。",
      },
      {
        title: "物证证明改动存在，不证明任务完成。",
        body: "对账结果是「这一项在 Git 里有 / 没有对应的改动」，勾不勾永远是人的决定。",
      },
      {
        title: "每次写入之前先建还原点。",
        body: "<code>.todo/history/</code> 默认保留 200 个。整文件改写（扫描导入、版本恢复）必须先看左右 diff 再确认；预览期间文件被别人改了，写入会被拒绝，提示「文件已在外部更新，请重试」。",
      },
      {
        title: "不需要网络，不需要登录。",
        body: "本地模式打开目录就能用。语义对账默认关闭；打开它需要你自己的 LLM key，请求从你的机器直接发到你选的服务商，不经过我们的服务器。",
      },
      {
        title: "匿名使用统计可以关。",
        body: "桌面端默认发送打开了哪个视图、用了哪些功能，以及版本号、系统、语言和屏幕尺寸；不发送任务内容、文件路径或项目名。在「设置 → 使用统计」关闭。",
      },
      {
        title: "个人随记不进仓库。",
        body: "速记窗口（<kbd>⌘⇧Space</kbd>）记下的东西存在 <code>~/.todo/inbox.md</code>，不受项目还原点保护，也不会被提交。",
      },
    ],
  },
  catalog: {
    id: "views",
    title: "四个视图，一份文件。",
    sub: null,
    items: [
      { name: "目标", body: "推进中、待办、已完成在同一个工作区；推进中默认展开 1 项，最多 5 项。" },
      { name: "象限", body: "按 <code>!1</code>–<code>!4</code> 拖进四格，写回的只是那一行的 <code>!</code> 标记；没定级的留在托盘。" },
      { name: "随记", body: "个人收件箱与分拣；<kbd>⌘⇧Space</kbd> 随时记一条，<kbd>⌘⏎</kbd> 保存。" },
      { name: "扫描与历史", body: "全仓扫描未跟踪的工作，导入前看 diff；查看与恢复还原点。" },
    ],
    after:
      "<code>- [ ] 任务 !2 ◐ ↳ 说明 🔗 a1b2c3..d4e5f6 &lt;!-- id --&gt;</code>——优先级、部分完成、说明、物证、稳定 ID 都是文件里的普通字符。CLI <code>todo</code> 和桌面端读写同一套。",
    shot: {
      src: "/screens/capture.png",
      width: 1440,
      height: 900,
      alt: "Virgo 随记视图：个人收件箱与分拣",
      caption: "真实界面 · 演示数据",
    },
  },
  free: {
    id: "free",
    title: "目前免费。想赞助的话，可以请我喝杯咖啡。",
    sub: null,
    body: "现在下载和使用都不收费，功能也不打折：没有付费墙，没有试用期，不用注册，不用联网校验。「目前免费」只是现状，不是长期承诺。如果以后改收费，<strong>已经免费给你的能力不会收回</strong>，已发布的版本继续可用，任务数据始终是你仓库里的普通 Markdown。",
    sponsor: {
      body: "赞助不是购买，也不换任何功能。它只表示「这东西有用」。钱花在：Apple Developer 年费与公证、域名与对象存储、CI 时间。",
      tiers: ["¥1", "¥6", "¥18", "¥30", "¥68", "¥88", "自定义金额"],
      channels: "国内：支付宝、爱发电。国际渠道（Ko-fi、GitHub Sponsors）在计划中，尚未开通。",
      customLabel: "自定义金额",
      backers: "已赞助的朋友：名单尚未开始——赞助时留言即自愿留名，可匿名，不显示金额，不排序。",
    },
  },
  get: {
    id: "get",
    title: "下载 Sumery Virgo。",
    sub: null,
    body: [
      `macOS（Apple Silicon）与 Windows（x64）发布修订 v0.1.2-r2，Android（arm64-v8a）发布修订 v0.1.2-r3，免费，不用注册。下载解压后，把 <code>Sumery Virgo.app</code> 拖进「应用程序」即可；文件校验和：<a href="${dl.sums}" rel="noopener">macOS / Windows</a>、<a href="${dl.androidSums}" rel="noopener">Android r3</a>。Android 本次改用长期发行签名：旧签名版本无法直接覆盖安装，先备份或导出重要数据，再卸载旧版并安装；卸载会清除本地数据。之后同签名版本可正常更新。`,
      `安装包还没做 Developer ID 签名与公证（Apple 开发者年费还没花），首次打开会被 Gatekeeper 拦一次，两种放行方式任选其一：系统设置 → 隐私与安全性 → 点「仍要打开」；或在终端执行 <code>xattr -cr "/Applications/Sumery Virgo.app"</code>。放行一次，之后正常打开。`,
      `签名与公证版本会随后补上；在那之前，这个未签名版本就是正式发布版本。命令行用户也可以单独下载 <code>todo</code> CLI。Android 与 Windows 已有测试包，Linux 随后再说。遇到打不开或别的问题，<a href="${mailto}">写信告诉我们</a>。`,
    ],
    cta: { label: "下载 Sumery Virgo v0.1.2-r2", href: dl.app, event: { name: "download", data: { from: "get" } } },
    tableCaption: "各平台发布状态",
    columns: ["平台", "状态"],
    rows: [
      ["macOS · Apple Silicon", `v0.1.2-r2 · <a href="${dl.app}">下载 .app.zip</a>`],
      ["macOS CLI · Apple Silicon", `v0.1.2-r2 · <a href="${dl.cli}">下载 todo .tar.gz</a>`],
      ["Android · arm64-v8a", `v0.1.2-r3 · <a href="${dl.apk}">下载 .apk</a>`],
      ["Windows · x64", `v0.1.2-r2 · <a href="${dl.win}">下载 .exe</a>`],
      ["其他平台", "Linux 等后续再说"],
    ],
  },
  footer: {
    sub: "Sumery Virgo · 本地 · Markdown 是唯一事实源",
    note: "本页用自托管的 Umami 统计访问量与按钮点击，不设 Cookie，不记录身份。",
  },
  art: {
    file: "TODO.md",
    lines: [
      { box: "x", text: "阅读页导入浏览器页面", evidence: "2ef9e9c", flag: "ok" },
      { box: "x", text: "加固文章链接", marks: "!2", flag: "warn" },
      { box: " ", text: "标题优先级", marks: "!1 ◐", note: "规格已起草" },
      { box: " ", text: "写 DSH 桥接文档", evidence: "48ff807", flag: "warn" },
    ],
    findings: {
      title: "对账 · 2 处差异",
      items: [
        { task: "加固文章链接", text: "已勾选，Git 里没有对应改动" },
        { task: "写 DSH 桥接文档", text: "有改动 48ff807，仍未勾选" },
      ],
      foot: "只报告，不改写",
    },
  },
  privacy: {
    title: "隐私政策",
    updated: "最近更新：2026-10-30",
    body: [
      "Virgo 官网只做一件事来了解访问量：用一份自托管的 Umami 统计页面浏览与按钮点击次数。它不设置 Cookie，不使用 localStorage 做跨站跟踪，不记录你的 IP 地址、设备指纹或任何身份信息，也不与任何第三方共享统计数据。",
      "赞助流程由支付宝或爱发电处理。我们只在自己的服务器上保存订单号、金额与支付状态，用于对账与开具致谢名单；不保存你的支付宝账号信息。支付过程中的所有数据受支付宝隐私政策约束。",
      "任务文件、阅读库与标注是 Virgo 软件自身的本地数据，只存在于你的电脑上，官网与赞助服务不接触它们。",
      "对本页面有任何疑问，写信到 support@looke.cloud。",
    ],
  },
};
