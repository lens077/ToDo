/* Firefox MV2 background; pure helpers are exported for node tests. */
(function (root) {
  var CHANNEL = "todo-dsh-firefox-v1";
  // The host bridge emits its actual web port; 3080 remains its no-host fallback.
  // This list authorizes only destinations, never new senders.
  var destinationOrigins = new Set([
    "http://127.0.0.1:3080", "http://localhost:3080",
    "http://127.0.0.1:3081", "http://localhost:3081"
  ]);
  function validUrl(raw) {
    try {
      var u = new URL(raw);
      if (!destinationOrigins.has(u.origin) || u.username || u.password || u.pathname !== "/" || u.hash || u.searchParams.size !== 1 || !u.searchParams.has("session")) return false;
      var s = u.searchParams.get("session");
      return !!s && /^[A-Za-z0-9_-]+$/.test(s) && new TextEncoder().encode(s).length <= 128;
    } catch (_) { return false; }
  }
  function senderAllowed(sender) {
    if (!sender || !sender.tab || sender.frameId !== 0) return false;
    var o; try { o = new URL(sender.url).origin; } catch (_) { return false; }
    return o === "http://127.0.0.1:3080" || o === "http://localhost:3080" || o === (typeof DSH_TODO_APP_ORIGIN === "string" ? DSH_TODO_APP_ORIGIN : "http://localhost:1420");
  }
  function choose(tabs, target) {
    var matches = tabs.filter(function (t) { return t.url && new URL(t.url).origin === target.origin; });
    return matches.sort(function (a,b) { return (b.active ? 1 : 0) - (a.active ? 1 : 0) || a.id - b.id; })[0];
  }
  function install(api) {
    var busy = Promise.resolve();
    api.runtime.onMessage.addListener(function (msg, sender) {
      if (!msg || msg.channel !== CHANNEL || msg.type !== "open-session" || !senderAllowed(sender)) return;
      var result = (ok, detail) => Object.assign({channel: CHANNEL, type: "open-session-result", requestId: msg.requestId, ok: ok}, detail);
      var expired = () => !Number.isFinite(msg.expiresAt) || Date.now() >= msg.expiresAt;
      var open = async function () {
        if (!validUrl(msg.url)) return result(false, {error: "invalid url"});
        if (expired()) return result(false, {error: "expired"});
        var tabs = await api.tabs.query({});
        if (expired()) return result(false, {error: "expired"});
        var hit = choose(tabs, new URL(msg.url));
        var tab = hit
          ? await api.tabs.update(hit.id, {url: msg.url, active: true})
          : await api.tabs.create({url: msg.url, active: true});
        // Navigation has already happened. Focus failure is not a reason to open a second tab.
        if (!expired()) api.windows.update(tab.windowId, {focused: true}).catch(function () {});
        return result(true, {action: hit ? "reused" : "created"});
      };
      busy = busy.then(open, open);
      return busy;
    });
  }
  root.DSHFirefox = { validUrl: validUrl, senderAllowed: senderAllowed, choose: choose, install: install };
  if (typeof browser !== "undefined") install(browser);
})(typeof globalThis !== "undefined" ? globalThis : this);
