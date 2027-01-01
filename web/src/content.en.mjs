// Shared R01 landing content; current release links and privacy retained.
export default {
  "hreflang": "en",
  "htmlLang": "en",
  "ogLocale": "en_US",
  "langName": "English",
  "ui": {
    "skip": "Skip to content",
    "home": "Virgo home",
    "nav": "Main navigation",
    "readIn": "Read in English"
  },
  "brand": {
    "kicker": "SUMERY",
    "name": "Virgo"
  },
  "downloads": {
    "app": "https://virgo-pages.apikv.com/dl/releases/0.1.2-r2/Sumery-Virgo-0.1.2-aarch64-apple-darwin.app.zip",
    "cli": "https://virgo-pages.apikv.com/dl/releases/0.1.2-r2/todo-0.1.2-aarch64-apple-darwin.tar.gz",
    "apk": "https://virgo-pages.apikv.com/dl/releases/0.1.2-r3/virgo-0.1.2-r3-arm64-v8a.apk",
    "win": "https://virgo-pages.apikv.com/dl/releases/0.1.2-r2/Sumery-Virgo-0.1.2-x64-setup.exe",
    "sums": "https://virgo-pages.apikv.com/dl/releases/0.1.2-r2/SHA256SUMS",
    "androidSums": "https://virgo-pages.apikv.com/dl/releases/0.1.2-r3/SHA256SUMS"
  },
  "mailto": "mailto:support@looke.cloud?subject=Sumery%20Virgo%20feedback",
  "privacy": {
    "title": "Privacy",
    "updated": "Last updated: 2026-10-30",
    "body": [
      "This site tracks exactly one thing to understand traffic: a self-hosted Umami instance counting page views and button clicks. It sets no cookies, uses no cross-site localStorage tracking, records no IP address, device fingerprint, or identity of any kind, and shares nothing with third parties.",
      "Sponsorships are processed by Alipay or Afdian. Our own server stores only the order id, the amount, and the payment status, for bookkeeping and the backers list; your Alipay account details are never stored. Everything during payment is governed by Alipay's own privacy policy.",
      "Task files, the reading library, and annotations are local data of the Virgo app itself — they live on your machine, and the website and sponsorship service never touch them.",
      "Questions about this page: write to support@looke.cloud."
    ]
  },
  "meta": {
    "title": "Sumery Virgo · Read and keep",
    "description": "One place to collect articles, another to record your thoughts. Save first, even offline. Parse when connected. Turn what you read into notes of your own."
  },
  "r01": {
    "hero": [
      "Keep what is",
      "worth keeping."
    ],
    "lead": "One place to collect articles, another to record your thoughts. Save first, even offline. Parse when connected. Turn what you read into notes of your own.",
    "nav": [
      "Inbox",
      "Notes",
      "Pricing",
      "Download"
    ],
    "cta": [
      "View downloads",
      "Explore the new version"
    ],
    "state": "Currently free for personal use · New inbox and notes version in acceptance testing",
    "preview": [
      "Inbox",
      "Notes",
      "Actual candidate app · Sample data",
      "Phone shown at a 390 CSS px browser viewport"
    ],
    "inbox": [
      "Save it first,",
      "read it later.",
      "There is no need to decide how you will read as soon as you save."
    ],
    "features": [
      [
        "Save offline",
        "Links are saved on your device first and parsed when connected. Review pending items, retry, or explicitly select a proxy."
      ],
      [
        "One article, several collections",
        "Organize reading lists, engineering, and ideas. Find articles by date, reading state, or title."
      ],
      [
        "Keep what you read",
        "Resume reading, copy the full text, and export articles with their saved file locations."
      ]
    ],
    "notes": [
      "Keyboard and pen,",
      "together.",
      "Write text, insert images, handwrite and continue editing your strokes in the same note. Ideas remain in the order you wrote them.",
      "The personal app has just Inbox, Notes, and Settings.",
      "Actual candidate app · Synthetic test handwriting"
    ],
    "download": [
      "Download Virgo",
      "The currently public builds are legacy releases. The redesigned inbox and notes shown here are not yet officially released. Downloads will be updated after acceptance.",
      "Public legacy releases",
      "Download r2",
      "Download r3",
      "Legacy CLI remains available separately",
      "Apple Silicon download",
      "Checksums",
      "Installation and compatibility"
    ],
    "platforms": [
      "Apple Silicon · ZIP · r2 · Not notarized",
      "arm64-v8a · APK · r3",
      "x64 · EXE · r2"
    ],
    "pricing": [
      "Currently free for personal use.",
      "Download and use the app without a paywall. If pricing changes later, access to capabilities already provided for free will not be withdrawn.",
      "Commercial use is licensed separately.",
      "Contact us about business licensing",
      "Like Virgo? Support its development.",
      "Sponsorship is not a purchase and unlocks no features. It helps cover developer fees, notarization, domains and CI.",
      "Support Virgo"
    ],
    "footer": [
      "Sumery website",
      "Privacy policy",
      "Contact",
      "Local-first software",
      "Candidate preview · not yet released"
    ]
  },
  "sponsor": {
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
  "installation": [
    "The macOS bundle has no Developer ID signature or Apple notarization. Verify the official source and checksum, unzip, and drag Sumery Virgo.app into Applications. If Gatekeeper refuses to open it, use System Settings → Privacy & Security to allow it manually, or consult the project installation instructions.",
    "Android r3 uses a long-term release signing key. If your old test APK has a different signer, it cannot be updated in place. Back up or export important data before uninstalling it, then install r3. Uninstalling clears local app data. Future updates with the same release signer do not require an uninstall. Android sharing and reading passed emulator regression; physical WeChat testing remains pending. The Windows installer has not been re-tested on physical hardware."
  ],
  "legalNote": "This site uses self-hosted Umami to count visits and button clicks. No cookies, no identity."
};
