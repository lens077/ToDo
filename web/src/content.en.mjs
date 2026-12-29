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
  hreflang: "en",
  htmlLang: "en",
  ogLocale: "en_US",
  langName: "English",
  meta: {
    title: "Sumery Virgo · Reconcile your task list with your code · A local task reconciler for developers who work with AI agents",
    description:
      "Sumery Virgo gathers the TODO.md files in a project into one view, finds evidence for each item in your Git history and reports only the differences — whether something is done stays your call. Runs locally, no account. The macOS (Apple Silicon), Android (arm64) and Windows (x64) builds are ready to download.",
  },
  ui: {
    skip: "Skip to content",
    home: "Virgo home",
    nav: "On this page",
    readIn: "Read in English",
    artCaption: "Demo data: a TODO.md and what reconciliation found in it",
  },
  brand: { kicker: "SUMERY · VIRGO", name: "Virgo", sub: "Local · Markdown is the single source of truth" },
  status: {
    label: "Status",
    text: "Released: v0.1.2-r2 for macOS (Apple Silicon) and Windows (x64); Android (arm64) v0.1.2-r3 fixes the initially blank shared-article reader; the macOS archive is not Apple-signed or notarized, so the first open needs a manual override.",
    cta: { label: "Write to us", href: mailto, event: { name: "feedback", data: { from: "status" } } },
  },
  nav: [
    { href: "#how", label: "How it works" },
    { href: "#bounds", label: "Boundaries" },
    { href: "#views", label: "Views" },
    { href: "#free", label: "Free & sponsorship" },
    { href: "#get", label: "Download" },
  ],
  hero: {
    title: ["Your task list,", "checked against your code."],
    lede:
      "Push a repository forward with an agent and the task list soon stops looking like the code: finished work left unticked, ticked items that aren't really done, and an agent that reads a stale line and does completed work all over again. Virgo gathers the project's <code>TODO.md</code> files into one view, looks for evidence of each item in your Git history and reports only the differences — <strong>whether something is done is still your call.</strong>",
    actions: [
      { kind: "primary", label: "Download for macOS", href: dl.app, event: { name: "download", data: { from: "hero" } } },
      { kind: "ghost", label: "Download for Android", href: dl.apk, event: { name: "download", data: { from: "hero-android" } } },
      { kind: "ghost", label: "See how it reconciles", href: "#how" },
    ],
    fine: "v0.1.2-r2 · macOS / Windows; v0.1.2-r3 · Android · macOS build is unsigned; one-time Gatekeeper override. Android: back up data and reinstall when migrating from an older signing identity.",
  },
  how: {
    id: "how",
    title: "Thirty seconds to line the list up with the code.",
    sub: null,
    steps: [
      {
        title: "Open a project folder.",
        body: "Virgo finds every <code>TODO.md</code> in it (plus any Markdown that declares <code>todo-spec</code>) and lists them by source. No sign-in, no network.",
      },
      {
        title: "Read the reconciliation.",
        body: "Next to each item is the evidence Git can find: which changes, which commit range. Items with no evidence, or whose evidence doesn't match their status, are flagged.",
      },
      {
        title: "Write the outcome in place.",
        body: "Done, partly done (<code>◐</code>) and failed (<code>⚠</code>) are all written on that line, with a one-line note. Virgo writes back only the bytes it recognises; everything else in the file stays byte-for-byte the same.",
      },
      {
        title: "Your agent reads the same file.",
        body: "Run <code>todo hooks install --agent claude|codex|deepseek-harness</code> and the list it reads at the start of each session is the one you just reconciled.",
      },
    ],
    note: null,
    shot: {
      src: "/screens/goal.png",
      width: 1440,
      height: 900,
      alt: "Virgo's Goal view (Chinese UI): in progress, queued and done, with task details on the right",
      caption: "Real interface (Chinese UI) · demo data",
    },
  },
  bounds: {
    id: "bounds",
    title: "It reports. It doesn't decide for you.",
    sub: null,
    items: [
      {
        title: "The file is the fact; the app is a view.",
        body: "SQLite is only a derived index and can be rebuilt from the Markdown at any time. Delete Virgo and your <code>TODO.md</code> is still plain Markdown that any editor opens.",
      },
      {
        title: "Evidence shows a change exists, not that a task is done.",
        body: "Reconciliation tells you whether an item has matching changes in Git. Ticking it off is always a person's decision.",
      },
      {
        title: "A restore point before every write.",
        body: "<code>.todo/history/</code> keeps 200 by default. Whole-file rewrites (scan imports, version restores) show a side-by-side diff before you confirm; if someone changes the file while you're previewing, the write is refused with “The file was updated outside Virgo. Please try again.”",
      },
      {
        title: "No network, no sign-in.",
        body: "In local mode you open a folder and start. Semantic reconciliation is off by default; turning it on takes your own LLM key, and requests go straight from your machine to the provider you choose — never through our servers.",
      },
      {
        title: "Anonymous usage statistics, and a switch for them.",
        body: "By default the desktop app reports which view you open and which features you use, plus the app version, OS, language and screen size. Never task text, file paths or project names. Turn it off in Settings → Usage statistics.",
      },
      {
        title: "Personal captures stay out of the repo.",
        body: "Whatever you jot in the quick-capture window (<kbd>⌘⇧Space</kbd>) lives in <code>~/.todo/inbox.md</code>. It isn't covered by project restore points and is never committed.",
      },
    ],
  },
  catalog: {
    id: "views",
    title: "Four views, one file.",
    sub: null,
    items: [
      { name: "Goal", body: "In progress, queued and done on one surface; one in-progress item open by default, up to five." },
      { name: "Quadrant", body: "Drag items into four cells by <code>!1</code>–<code>!4</code>. Only that line's <code>!</code> marker is written back; unranked items wait in the tray." },
      { name: "Capture", body: "Your personal inbox, and triage. <kbd>⌘⇧Space</kbd> to jot something down, <kbd>⌘⏎</kbd> to save." },
      { name: "Scan & history", body: "Scan the whole repository for untracked work and review the diff before importing; browse and restore restore points." },
    ],
    after:
      "<code>- [ ] Task !2 ◐ ↳ note 🔗 a1b2c3..d4e5f6 &lt;!-- id --&gt;</code> — priority, partial completion, note, evidence and a stable ID are all plain characters in the file. The <code>todo</code> CLI and the desktop app read and write the same format.",
    shot: {
      src: "/screens/capture.png",
      width: 1440,
      height: 900,
      alt: "Virgo's Capture view (Chinese UI): a personal inbox and triage",
      caption: "Real interface (Chinese UI) · demo data",
    },
  },
  free: {
    id: "free",
    title: "Free for now. If it's useful, you can buy me a coffee.",
    sub: null,
    body: "Downloads and use cost nothing today, and nothing is held back: no paywall, no trial period, no sign-up, no online check. “Free for now” describes today, not a long-term commitment. If we start charging later, <strong>the capabilities you already got for free will not be taken away</strong>; released versions stay usable, and your task data is always plain Markdown in your repository.",
    sponsor: {
      body: "Sponsoring is not a purchase and does not unlock anything. It only says “this is useful.” The money goes to: the Apple Developer annual fee and notarization, the domain and object storage, and CI time.",
      tiers: ["¥1", "¥6", "¥18", "¥30", "¥68", "¥88", "Custom amount"],
      channels: "In mainland China: Alipay and Afdian. International channels (Ko-fi, GitHub Sponsors) are planned, not open yet.",
      customLabel: "Custom amount",
      backers: "Backers: the list has not started yet — leave a note when sponsoring to appear here (optional, may be anonymous; amounts are never shown, no ranking).",
    },
  },
  get: {
    id: "get",
    title: "Download Sumery Virgo.",
    sub: null,
    body: [
      `Release revision v0.1.2-r2 for macOS (Apple Silicon) and Windows (x64); Android (arm64-v8a) release revision v0.1.2-r3, free, no sign-up. Unzip the download and drag <code>Sumery Virgo.app</code> into Applications; checksums: <a href="${dl.sums}" rel="noopener">macOS / Windows</a>, <a href="${dl.androidSums}" rel="noopener">Android r3</a>. This Android release uses a new long-term signing identity. Back up or export important local data before uninstalling an older differently signed build; uninstalling clears local data. Future releases with the same signing identity can update in place.`,
      `The archive has no Developer ID signature or notarization yet (the Apple developer fee hasn't been paid), so Gatekeeper stops the first open. Pick either override: in System Settings → Privacy & Security, click “Open Anyway”; or run <code>xattr -cr "/Applications/Sumery Virgo.app"</code> in a terminal. One override, and it opens normally afterwards.`,
      `A signed and notarized build will follow; until then this unsigned build is the official release. CLI users can also download the <code>todo</code> CLI on its own. Android and Windows test builds are out; Linux will come later. If it won't open, or anything else breaks, <a href="${mailto}">write to us</a>.`,
    ],
    cta: { label: "Download Sumery Virgo v0.1.2-r2", href: dl.app, event: { name: "download", data: { from: "get" } } },
    tableCaption: "Release status by platform",
    columns: ["Platform", "Status"],
    rows: [
      ["macOS · Apple Silicon", `v0.1.2-r2 · <a href="${dl.app}">Download .app.zip</a>`],
      ["macOS CLI · Apple Silicon", `v0.1.2-r2 · <a href="${dl.cli}">Download todo .tar.gz</a>`],
      ["Android · arm64-v8a", `v0.1.2-r3 · <a href="${dl.apk}">Download .apk</a>`],
      ["Windows · x64", `v0.1.2-r2 · <a href="${dl.win}">Download .exe</a>`],
      ["Other platforms", "Linux later"],
    ],
  },
  footer: {
    sub: "Sumery Virgo · Local · Markdown is the single source of truth",
    note: "This page counts visits and button clicks with self-hosted Umami. No cookies, no identity.",
  },
  art: {
    file: "TODO.md",
    lines: [
      { box: "x", text: "Import browser pages into Reading", evidence: "2ef9e9c", flag: "ok" },
      { box: "x", text: "Harden article links", marks: "!2", flag: "warn" },
      { box: " ", text: "Heading priority", marks: "!1 ◐", note: "spec drafted" },
      { box: " ", text: "Document the DSH bridge", evidence: "48ff807", flag: "warn" },
    ],
    findings: {
      title: "Reconciliation · 2 differences",
      items: [
        { task: "Harden article links", text: "Ticked, but no matching change in Git" },
        { task: "Document the DSH bridge", text: "Changed in 48ff807, still unticked" },
      ],
      foot: "Reports only — rewrites nothing",
    },
  },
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
