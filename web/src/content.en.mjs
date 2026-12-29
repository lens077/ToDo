// English page. Same facts as content.zh.mjs (source: docs/site-copy.md,
// PRODUCT.md, CONTEXT.md); terms follow the CONTEXT.md glossary — Task Source,
// Evidence, Capture, Triage, restore point. The build fails if the two files
// do not have the same shape.

const mailto = "mailto:support@looke.cloud?subject=" + encodeURIComponent("Sumery Virgo feedback");
// Downloads always go through the EdgeOne edge: the primary host routes
// through a Pangolin tunnel (~0.6 MB/s measured) while the edge serves
// ~3.4 MB/s. Paths mirror the bucket object keys (dl/releases/<version>/<file>);
// the bucket is a cold spare. See docs/macos-release.md, "Unsigned distribution".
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
  "hreflang": "en",
  "htmlLang": "en",
  "ogLocale": "en_US",
  "langName": "English",
  "meta": {
    "title": "Sumery Virgo · Bring tasks and code back into alignment",
    "description": "A local-first task reconciliation and project knowledge workspace for AI-assisted developers. Git supplies evidence; Markdown remains the project task source of truth."
  },
  "ui": {
    "skip": "Skip to content",
    "home": "Virgo home",
    "nav": "Main navigation",
    "readIn": "Read in English"
  },
  "brand": {
    "kicker": "SUMERY",
    "name": "Virgo",
    "sub": "Local-first · Built for AI-assisted developers"
  },
  "nav": [
    [
      "#tasks",
      "Task reconciliation"
    ],
    [
      "#reading",
      "Reading & notes"
    ],
    [
      "#trust",
      "Data & boundaries"
    ],
    [
      "#download",
      "Download"
    ]
  ],
  "hero": {
    "title": [
      "Bring tasks and code",
      "back into ",
      "alignment."
    ],
    "lede": "When you build with AI, task lists can drift away from the reality of your code. Virgo uses Git evidence to help reconcile them, keeping tasks, reading and project notes connected to your work. You still decide what is done.",
    "actions": [
      "Choose your download",
      "See how it works"
    ],
    "fine": [
      "macOS / Windows / CLI v0.1.2-r2 · Android v0.1.2-r3",
      "No account needed for local mode · Your Markdown stays yours"
    ],
    "shot": [
      "goal-normal.jpg",
      "Virgo Goals view: in progress, to do, and completed",
      "Virgo · Goals",
      "A project view of the same task files"
    ]
  },
  "tasks": {
    "kicker": "01 / Task reconciliation",
    "title": "From a task list to evidence you can check.",
    "sub": "Not another task database. You and your agent use the Markdown files already in the project. Virgo makes their status and Git evidence easier to check.",
    "steps": [
      [
        "Open a project",
        "Find TODO.md and declared task files, grouped by source. No migration to a proprietary format."
      ],
      [
        "Check the evidence",
        "Compare Git changes, ranges and task status. Evidence shows that changes happened, not that an outcome was accepted."
      ],
      [
        "Record the outcome",
        "Confirm complete, partial or failed, with a note. Only recognized ranges are written back; your agent reads the same file next time."
      ]
    ]
  },
  "reading": {
    "kicker": "02 / Reading & notes",
    "title": [
      "Saving isn't the end.",
      "Connect reading to your work."
    ],
    "body": "Keep links, articles and quick notes in your inbox. The reader saves your place, highlights and notes, and lets you connect useful material to a project or task. Your personal reading library stays separate from project tasks.",
    "checks": [
      "Collect articles and personal notes together",
      "Keep reading position, highlights and notes",
      "Add traceable reading context to projects and tasks"
    ],
    "shot": [
      "reader-start.jpg",
      "Virgo reader with highlights and the note panel",
      "Virgo · Reader",
      "Keep annotations and thoughts while reading"
    ],
    "miniAlt": "Virgo inbox with articles and quick notes"
  },
  "intelligence": {
    "kicker": "03 / Project Intelligence",
    "badge": "In development · Capability preview",
    "title": [
      "Not just what tasks exist,",
      "but why the project is this way."
    ],
    "body": "Project profiles, environment scans, knowledge indexes, development sessions and traceable audit findings form the project workspace Virgo is developing. Smart audit shows the rules run and their findings; stage acceptance remains unfinished, so this is not a stable-release promise.",
    "checks": [
      "See project status, milestones and blockers",
      "Trace deterministic audit rules and findings",
      "Keep observed facts separate from human declarations"
    ],
    "shot": [
      "audit-dark.jpg",
      "Virgo smart audit development preview: runs, findings and stages",
      "Virgo · Smart audit",
      "Development preview · Not a release promise"
    ]
  },
  "trust": {
    "kicker": "04 / Data & control",
    "title": "Your project data still belongs to your project.",
    "sub": "Virgo is designed around verification and recovery. Working with AI should not mean giving up human judgment.",
    "items": [
      [
        "Markdown is the project task source of truth",
        "SQLite is a rebuildable index. Even without Virgo, ordinary editors can read your task files."
      ],
      [
        "Reconciliation doesn't tick tasks for you",
        "Git evidence shows that changes exist. People judge completion; whole-file changes require a diff preview."
      ],
      [
        "Project task writes are recoverable",
        "A restore point is made before writes; external edit conflicts are not overwritten. Personal notes are separate and need their own backups."
      ],
      [
        "Local-first, AI optional",
        "Local mode needs no account. Semantic reconciliation is off by default; bring your own model provider. Anonymous app analytics can be disabled in settings."
      ]
    ]
  },
  "pricing": {
    "kicker": "Use & support",
    "title": "Personal use is currently free.",
    "body": "No paywall or trial. If pricing changes later, capabilities already received free won't be taken away. Project tasks remain ordinary Markdown. Sponsorship buys no features and changes no part of the experience.",
    "personal": "Personal use · currently",
    "company": "Company / year · Commercial license by honor, no online license check",
    "contact": "Commercial licensing & sponsorship →",
    "sponsorTitle": "Sponsor development (optional)",
    "sponsorBody": "Sponsorship is not a purchase and unlocks no features. It funds Apple Developer fees and notarization, domains, object storage and CI.",
    "tiers": [
      "¥1",
      "¥6",
      "¥18",
      "¥30",
      "¥68",
      "¥88",
      "Custom amount"
    ],
    "channels": "Domestic channels: Alipay and Afdian. International channels are not open yet."
  },
  "get": {
    "kicker": "DOWNLOAD / CURRENT RELEASE",
    "title": "Download Sumery Virgo",
    "sub": "Choose the right platform. Development previews do not imply a released feature; installation status and checksums appear below.",
    "cards": [
      [
        "macOS",
        "Apple Silicon · aarch64",
        "v0.1.2-r2 · No Developer ID signature or Apple notarization",
        "Download .app.zip",
        "app",
        "desktop"
      ],
      [
        "Windows",
        "x64",
        "v0.1.2-r2 · Installer released; not re-tested on physical Windows hardware",
        "Download .exe",
        "win",
        "desktop"
      ],
      [
        "Android",
        "arm64-v8a",
        "v0.1.2-r3 · Release signed, first-read fix; back up before reinstalling from older test builds.",
        "Download .apk",
        "apk",
        "mobile"
      ],
      [
        "CLI",
        "macOS · Apple Silicon",
        "v0.1.2-r2 · Command-line tool using the same Markdown format",
        "Download .tar.gz",
        "cli",
        "cli"
      ]
    ],
    "sums": [
      "macOS / Windows / CLI SHA256 checksums",
      "Android SHA256 checksums"
    ],
    "linux": "No official Linux download yet",
    "help": "Need help? Contact us",
    "summary": "Platform and installation notes",
    "details": [
      "The macOS bundle has no Developer ID signature or Apple notarization. Verify the official source and checksum, unzip, and drag Sumery Virgo.app into Applications. If Gatekeeper refuses to open it, use System Settings → Privacy & Security to allow it manually, or consult the project installation instructions.",
      "Android r3 uses a long-term release signing key. If your old test APK has a different signer, it cannot be updated in place. Back up or export important data before uninstalling it, then install r3. Uninstalling clears local app data. Future updates with the same release signer do not require an uninstall. Android sharing and reading passed emulator regression; physical WeChat testing remains pending. The Windows installer has not been re-tested on physical hardware."
    ]
  },
  "footer": {
    "sub": "© Sumery · Virgo / 上思希曼科技工作室",
    "links": [
      "Privacy & data",
      "Licensing & sponsorship",
      "Back to top"
    ],
    "note": "This site uses self-hosted Umami to count visits and button clicks. No cookies, no identity."
  },
  "caption": "Actual app UI · Synthetic demo data (Chinese interface)",
  downloads: dl,
  mailto,
  privacy: {
    title: "Privacy",
    updated: "Last updated: 2026-10-30",
    body: [
      "This site tracks exactly one thing to understand traffic: a self-hosted Umami instance counting page views and button clicks. It sets no cookies, uses no cross-site localStorage tracking, records no IP address, device fingerprint, or identity of any kind, and shares nothing with third parties.",
      "Sponsorships are processed by Alipay or Afdian. Our own server stores only the order id, the amount, and the payment status, for bookkeeping and the backers list; your Alipay account details are never stored. Everything during payment is governed by Alipay's own privacy policy.",
      "Task files, the reading library, and annotations are local data of the Virgo app itself — they live on your machine, and the website and sponsorship service never touch them.",
      "Questions about this page: write to support@looke.cloud.",
    ],
  },
};
