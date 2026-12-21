// Injected into every document the hidden WebView2 loads. Runs Lumen's requests as same-origin
// fetches with the page's own cookies, and reports the login state. It never reads form fields.
(() => {
  if (window.__lumen) return;
  const post = (m) => window.chrome.webview.postMessage(m);
  // Responses go as one plain string, "R <id> <status>\n" + body, so the body isn't escaped into a
  // JSON message and parsed twice on the Rust side. Control messages stay JSON objects.
  const respond = (id, status, body) => post("R " + id + " " + status + "\n" + body);
  const cookie = (n) => (document.cookie.match("(?:^|; )" + n + "=([^;]*)") || [])[1] || null;
  const idle = location.pathname === "/robots.txt";

  window.__lumen = {
    async fetch(id, method, path, body, headers) {
      try {
        const h = Object.assign(
          { "x-csrftoken": cookie("csrftoken") || "", "x-requested-with": "XMLHttpRequest" },
          headers || {}
        );
        // Multipart uploads arrive as a marked JSON spec: { fields: {k: v}, files: [{name, filename, type, b64}] }.
        let b = body ?? undefined;
        const MP = "LUMEN-MULTIPART";
        if (typeof b === "string" && b.startsWith(MP)) {
          const spec = JSON.parse(b.slice(MP.length));
          const fd = new FormData();
          for (const [k, v] of Object.entries(spec.fields || {})) fd.append(k, v);
          for (const f of spec.files || []) {
            const bin = Uint8Array.from(atob(f.b64), (c) => c.charCodeAt(0));
            fd.append(f.name, new Blob([bin], { type: f.type }), f.filename);
          }
          b = fd;
        }
        const r = await fetch(path, { method, body: b, headers: h, credentials: "include" });
        respond(id, r.status, await r.text());
      } catch (e) {
        respond(id, 0, String(e));
      }
    },
  };

  if (idle) {
    // ds_user_id is Instagram's non-HttpOnly marker of a signed-in session.
    post({ type: "ready", user: cookie("ds_user_id") });
  } else {
    // Login page: report once the session cookie appears, then Rust hides the window.
    const tick = setInterval(() => {
      const user = cookie("ds_user_id");
      if (user) {
        clearInterval(tick);
        post({ type: "session", user });
      }
    }, 500);
  }
})();
