(function () {
  var channel = "todo-dsh-firefox-v1";
  window.addEventListener("message", function (event) {
    if (event.source !== window || event.origin !== window.location.origin) return;
    var data = event.data;
    if (!data || data.channel !== channel || data.type !== "open-session") return;
    var deadline = Date.now() + 1500;
    var expiresAt = Number.isFinite(data.expiresAt) ? Math.min(deadline, data.expiresAt) : deadline;
    var fail = function () {
      window.postMessage({ channel: channel, type: "open-session-result", requestId: data.requestId, ok: false }, event.origin);
    };
    browser.runtime.sendMessage({ channel: channel, type: "open-session", requestId: data.requestId, url: data.url, expiresAt: expiresAt })
      .then(function (reply) {
        if (!reply || reply.channel !== channel || reply.type !== "open-session-result" || reply.requestId !== data.requestId) return fail();
        window.postMessage(reply, event.origin);
      }, fail);
  });
})();
