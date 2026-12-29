# Virgo Android 0.1.2-r3

Android arm64 only; build versionName 0.1.2, versionCode 1003. Mac/Windows/CLI stay on r2. This is the first public release using the long-term distribution signing certificate documented in [android-release-signing.md](android-release-signing.md).

- ShareReceiverActivity empty task affinity/noHistory: fixes repeated warm share delivery.
- Reader content update follows content_html/image_dir for the same article ID; first open handles asynchronous parsing completion, request ordering, missing event, pending/failure and note draft protection.
- First Android launch creates durable files directory rather than silently using cache. If no permanent directory is available, do not pretend cache is durable. Old QA builds may have stored data in cache; no migration claim.
- New signed Android APK SHA-256: `45a7a580c469865178c4b1a37718821371e265c60dd0899990fa0c8cc1b431cf`.
- Certificate SHA-256: `460de9f581b8bb41b2b571d10b53280ac9badd7bff4f5a1e95e461d089a539b5`. APK signature schemes v2/v3 and 16 KiB alignment verified.

## Evidence (2026-12-29)
- Browser: original reader regression reproduced; 37/37 focused E2E passed with asynchronous read and recovery fixtures. Rust desktop lib 39 pass/5 intentional ignores including 6/6 mobile durable directory tests.
- Actual ARM64 Android emulator, production APK WebView and real native network parse: cold ACTION_SEND RFC1149 and warm RFC2549 show pending then real article text without return/reopen; previous official candidate failed persistence so was NOT published.
- **Final durable official candidate**: fresh install first launch log confirms /data/user/0/com.sumery.virgo/files initially absent then created. Same-signer `adb install -r`, unchanged firstInstallTime and first-open inbox count 2→2 with both articles and progress. Subsequent log same durable files path. After reinstall, WiFi and mobile data disabled on QA emulator; both saved articles opened with full body offline. Network restored after test. Screenshots/command evidence retained locally under virgo-reader-acceptance-20261229. No physical WeChat app or user phone claim.
- Old public Android signer is different; existing QA APK also uses a different certificate. Users need to back up or export their local data before uninstall/reinstall once. No old data migration or compatibility claim. Old public file stays at its original URL with old SHA.
- Website only download reference/version/upgrade warning changes for this release. Independent redesigned website is tracked separately; this release's signed artifact must not change during redesign.

## Physical Android acceptance (2026-12-29)
- vivo V2425A, Android 17, ARM64: existing 0.1.1 Debug-signed installation rejected the official r3 upgrade with `INSTALL_FAILED_UPDATE_INCOMPATIBLE`. The owner explicitly approved uninstall/reinstall on this device; the official r3 installed successfully.
- Installation reports versionName 0.1.2, versionCode 1003. The installed base APK SHA-256 and signer certificate SHA-256 match the published artifact exactly.
- Cold Android system ACTION_SEND with a public RFC1149 URL: the share chooser offered both “Save to Virgo” and “Open in Virgo”. Selecting “Open in Virgo” once opened the reader directly with the parsed article body, without returning to the list, reopening or pressing reparse.
- This validates installation and first-open rendering on actual hardware. The exact WeChat application sharing flow remains a distinct manual acceptance scenario; no private WeChat conversations or content were accessed. Evidence screenshots remain local.
