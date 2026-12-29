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
  "hreflang": "zh-Hans",
  "htmlLang": "zh-Hans",
  "ogLocale": "zh_CN",
  "langName": "中文",
  "meta": {
    "title": "Sumery Virgo · 让任务和代码重新对上",
    "description": "给 AI 协作开发者的本地任务对账与项目知识工作台。Git 物证辅助对账，Markdown 是项目任务事实源。"
  },
  "ui": {
    "skip": "跳到正文",
    "home": "Virgo 首页",
    "nav": "主导航",
    "readIn": "阅读中文版"
  },
  "brand": {
    "kicker": "SUMERY",
    "name": "Virgo",
    "sub": "本地优先 · 为 AI 协作开发者而生"
  },
  "nav": [
    [
      "#tasks",
      "任务对账"
    ],
    [
      "#reading",
      "阅读与随记"
    ],
    [
      "#trust",
      "数据与边界"
    ],
    [
      "#download",
      "下载"
    ]
  ],
  "hero": {
    "title": [
      "让任务和代码",
      "重新",
      "对上。"
    ],
    "lede": "与 AI 一起做项目，任务清单会逐渐偏离代码现实。Virgo 用 Git 物证辅助对账，把任务、阅读和项目资料留在你的工作中。完成与否，仍然由你决定。",
    "actions": [
      "选择下载版本",
      "了解怎么对账"
    ],
    "fine": [
      "macOS / Windows / CLI v0.1.2-r2 · Android v0.1.2-r3",
      "本地模式无需账号 · Markdown 项目任务由你掌控"
    ],
    "shot": [
      "goal-normal.jpg",
      "Virgo 当前目标视图：正在推进、待办和已完成",
      "Virgo · 目标",
      "同一份任务文件的项目视图"
    ]
  },
  "tasks": {
    "kicker": "01 / 任务对账",
    "title": "从任务清单，到可以核对的事实。",
    "sub": "不是再建一套任务数据库。你和 Agent 使用项目里已经存在的 Markdown 文件，Virgo 让它的状态与 Git 证据更便于核查。",
    "steps": [
      [
        "打开项目",
        "找到项目中的 TODO.md 和已声明的任务文件；按来源汇总，不必迁移到专有格式。"
      ],
      [
        "对照证据",
        "查看 Git 改动、区间和任务状态的差异。证据说明改动发生，不代替验收。"
      ],
      [
        "记录结局",
        "确认完成、部分完成或失败，附上说明。只写回已识别的区间，Agent 下一次读取同一份文件。"
      ]
    ]
  },
  "reading": {
    "kicker": "02 / 阅读与随记",
    "title": [
      "收藏不是终点。",
      "把阅读接到项目上。"
    ],
    "body": "链接、文章和随记可以存进收件箱；阅读器保留进度、标注和笔记，并让你把有价值的内容关联到项目或任务。个人阅读库和项目任务分开存储。",
    "checks": [
      "文章与个人随记集中收纳",
      "保留阅读位置、标注和笔记",
      "为项目和任务添加可追踪的阅读上下文"
    ],
    "shot": [
      "reader-start.jpg",
      "Virgo 阅读器中的高亮和笔记侧栏",
      "Virgo · 阅读器",
      "阅读时保留标注和思考"
    ],
    "miniAlt": "Virgo 收件箱：文章和随记"
  },
  "intelligence": {
    "kicker": "03 / Project Intelligence",
    "badge": "开发中 · 仅作能力预览",
    "title": [
      "不只记录任务，",
      "也记录项目为什么如此。"
    ],
    "body": "项目档案、环境扫描、知识文档索引、开发会话与可追踪的审计发现，是 Virgo 正在收敛的项目工作视图。智能审计显示已执行的规则和发现；阶段验收尚未完成，不作为正式稳定功能承诺。",
    "checks": [
      "查看项目现状、里程碑和阻塞项",
      "确定性规则的审计记录与发现",
      "事实和人类声明分开，不替人下结论"
    ],
    "shot": [
      "audit-dark.jpg",
      "Virgo 智能审计开发预览：运行记录、规则发现与阶段",
      "Virgo · 智能审计",
      "开发阶段预览 · 非正式发布承诺"
    ]
  },
  "trust": {
    "kicker": "04 / 数据与控制",
    "title": "你的项目数据，仍属于你的项目。",
    "sub": "Virgo 的设计以可验证、可恢复为基础。与 AI 协作的过程，不需要牺牲人的判断权。",
    "items": [
      [
        "Markdown 是项目任务事实源",
        "SQLite 是可重建的派生索引。不用 Virgo，仍能用普通编辑器阅读项目任务文件。"
      ],
      [
        "对账不自动替你勾完成",
        "Git 物证只表明改动存在。任务完成需要人的判断，整文件变更先预览差异。"
      ],
      [
        "项目任务写入可恢复",
        "写入前建立还原点；外部编辑发生冲突时拒绝覆盖。个人随记不写入项目仓库，需单独备份。"
      ],
      [
        "本地优先，AI 可选",
        "本地模式不需要登录。语义对账默认关闭，自带模型提供方；匿名使用统计可在设置中关闭。"
      ]
    ]
  },
  "pricing": {
    "kicker": "使用与支持",
    "title": "个人使用目前免费。",
    "body": "没有付费墙或试用期。未来如果改变收费方式，已经免费获得的能力不收回；项目任务数据仍是普通 Markdown。赞助不换取功能，也不影响使用体验。",
    "personal": "个人使用 · 目前",
    "company": "公司 / 年 · 商业授权，荣誉制，无客户端联网校验",
    "contact": "了解商业授权与赞助 →",
    "sponsorTitle": "赞助开发（自愿）",
    "sponsorBody": "赞助不是购买，也不换任何功能。资金用于 Apple Developer 年费与公证、域名、对象存储及 CI。",
    "tiers": [
      "¥1",
      "¥6",
      "¥18",
      "¥30",
      "¥68",
      "¥88",
      "自定义金额"
    ],
    "channels": "国内渠道：支付宝、爱发电；国际渠道尚未开通。"
  },
  "get": {
    "kicker": "DOWNLOAD / CURRENT RELEASE",
    "title": "下载 Sumery Virgo",
    "sub": "请选择适合你的平台。开发中的能力预览不代表已正式发布，安装状态与校验信息见下方。",
    "cards": [
      [
        "macOS",
        "Apple Silicon · aarch64",
        "v0.1.2-r2 · 未做 Developer ID 签名与 Apple 公证",
        "下载 .app.zip",
        "app",
        "desktop"
      ],
      [
        "Windows",
        "x64",
        "v0.1.2-r2 · 安装包已发布；未进行 Windows 真机复验",
        "下载 .exe",
        "win",
        "desktop"
      ],
      [
        "Android",
        "arm64-v8a",
        "v0.1.2-r3 · 正式发行签名，首次阅读修复；旧测试版先备份再重装。",
        "下载 .apk",
        "apk",
        "mobile"
      ],
      [
        "CLI",
        "macOS · Apple Silicon",
        "v0.1.2-r2 · 命令行工具，与 Markdown 格式共用",
        "下载 .tar.gz",
        "cli",
        "cli"
      ]
    ],
    "sums": [
      "macOS / Windows / CLI SHA256 校验和",
      "Android SHA256 校验和"
    ],
    "linux": "Linux 尚未提供正式下载入口",
    "help": "需要帮助？联系我们",
    "summary": "关于当前平台与安装状态",
    "details": [
      "macOS 包未做 Developer ID 签名及 Apple 公证。核对官方来源和校验和后，解压并将 Sumery Virgo.app 拖到「应用程序」。若 Gatekeeper 拒绝打开，可前往「系统设置 → 隐私与安全性」手动放行，或阅读项目安装说明。",
      "Android r3 使用长期发行签名。旧测试 APK 若签名不同，无法覆盖安装。先备份或导出重要数据，再卸载旧版、安装 r3；卸载会清除本地应用数据。后续相同发行签名的更新无需卸载。Android 已通过模拟设备分享与阅读回归，微信真机仍待复测。Windows 安装包未进行真机复验。"
    ]
  },
  "footer": {
    "sub": "© Sumery · Virgo / 上思希曼科技工作室",
    "links": [
      "隐私与数据",
      "授权与赞助",
      "回到顶部"
    ],
    "note": "本页使用自托管的 Umami 统计访问量与按钮点击，不设 Cookie，不记录身份。"
  },
  "caption": "实际界面 · 合成演示数据",
  downloads: dl,
  mailto,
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
