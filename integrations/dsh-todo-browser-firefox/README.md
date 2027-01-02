# DSH Todo Firefox extension

Standalone Firefox MV2 extension that opens a validated DSH web session and reuses an existing DSH tab when possible. It is web-mode only; Tauri/native mode does not call the extension and uses ToDo's existing session-window behavior.

## Temporary install

Open `about:debugging` -> This Firefox -> Load Temporary Add-on, then select `manifest.json`. Configure the exact local app origin in `config.js` (default `http://localhost:1420`) and reload the extension. Content scripts run only on localhost/127.0.0.1 pages; browser tabs permission is required.

The accepted target is an HTTP loopback root (`127.0.0.1` or `localhost`) on port `3081` (active DSH) or `3080` (legacy fallback when the host bridge has no web-server port) with one safe `session` query (`[A-Za-z0-9_-]+`, max 128 UTF-8 bytes), no hash or other query. The page waits up to two seconds for a matching result before opening its fallback tab. The extension observes the original 1.5-second deadline both before and after looking up tabs: if the lookup expires, it does not start a navigation. Once navigation succeeds it acknowledges immediately; window focus is best effort.

## Tests

```sh
pnpm test
```
