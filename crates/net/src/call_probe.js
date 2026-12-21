// Phase-0 calls probe (only injected when LUMEN_CALL_PROBE=1). Logs what Instagram's call page and
// inbox do around calls: media requests, peer connections, call-ish buttons/dialogs, <video> sizes,
// and call-ish words on the chat socket. Never logs message text or names: only labels and tokens.
(() => {
  if (window.__lumenProbe) return;
  window.__lumenProbe = 1;
  const post = (text) => {
    try {
      window.chrome.webview.postMessage({ type: "probe", text: String(text).slice(0, 400) });
    } catch (_) {}
  };
  post(`page ${location.host}${location.pathname}`);

  const md = navigator.mediaDevices;
  if (md && md.getUserMedia) {
    const gum = md.getUserMedia.bind(md);
    md.getUserMedia = async (c) => {
      post(`getUserMedia ${JSON.stringify(c)}`);
      try {
        const s = await gum(c);
        post(`getUserMedia ok: ${s.getTracks().map((t) => t.kind).join(",")}`);
        return s;
      } catch (e) {
        post(`getUserMedia failed: ${e.name}`);
        throw e;
      }
    };
  }

  const PC = window.RTCPeerConnection;
  if (PC) {
    const Hooked = function (...a) {
      const pc = new PC(...a);
      post("RTCPeerConnection created");
      pc.addEventListener("connectionstatechange", () => post(`pc ${pc.connectionState}`));
      pc.addEventListener("track", (e) => post(`pc remote track ${e.track.kind}`));
      return pc;
    };
    Hooked.prototype = PC.prototype;
    window.RTCPeerConnection = Hooked;
  }

  // Instagram opens calls in a new tab: log the URL and load it here instead, so this script keeps watching.
  const open = window.open;
  window.open = function (url, ...rest) {
    post(`window.open ${url}`);
    if (/call/i.test(String(url))) {
      location.href = url;
      return window;
    }
    return open.call(window, url, ...rest);
  };

  const seen = new Set();
  const once = (k, text) => {
    if (!seen.has(k)) {
      seen.add(k);
      post(text);
    }
  };
  const CALLISH = /call|mute|unmute|camera|video|end|hang|answer|accept|decline|microphone|mic|screen|join|ring|speaker/i;
  const scan = () => {
    document.querySelectorAll("[aria-label]").forEach((el) => {
      const l = el.getAttribute("aria-label") || "";
      if (CALLISH.test(l)) once(`l:${el.tagName}:${l}`, `label <${el.tagName.toLowerCase()}> "${l}"`);
    });
    document.querySelectorAll('[role="dialog"],[role="alertdialog"]').forEach((d) => {
      const head = [...d.querySelectorAll("[aria-label]")].map((b) => b.getAttribute("aria-label")).filter((l) => CALLISH.test(l)).join(" | ");
      if (head) once(`d:${head}`, `dialog with buttons: ${head}`);
    });
    const v = [...document.querySelectorAll("video")];
    once(`v:${v.length}:${v.map((x) => x.videoWidth).join()}`, `videos: ${v.length} ${v.map((x) => `${x.videoWidth}x${x.videoHeight}`).join(" ")}`);
  };
  let t = 0;
  new MutationObserver(() => {
    clearTimeout(t);
    t = setTimeout(scan, 250);
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ["aria-label"] });
  setInterval(scan, 3000);

  // Which requests a page makes: path plus the GraphQL operation or Bloks app name, nothing else.
  if (location.pathname.startsWith("/your_activity") || location.pathname.startsWith("/direct/t/")) {
    const name = (body) => {
      const s = typeof body === "string" ? body : body instanceof URLSearchParams ? body.toString() : "";
      const m = s.match(/fb_api_req_friendly_name=([^&]+)/) || s.match(/bk_client_context|app_id=([^&]+)/);
      return m ? decodeURIComponent(m[1] || m[0]) : "";
    };
    const XO = XMLHttpRequest.prototype.open, XS = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function (method, url) {
      this.__u = `${method} ${String(url).split("?")[0]}`;
      return XO.apply(this, arguments);
    };
    XMLHttpRequest.prototype.send = function (body) {
      post(`xhr ${this.__u} ${name(body)}`);
      // The chat query's exact variables and doc id (digits masked).
      const b = typeof body === "string" ? body : body instanceof URLSearchParams ? body.toString() : "";
      if (b.includes("IGDThreadDetailQuery")) {
        const q = new URLSearchParams(b);
        const v = JSON.parse(q.get("variables") || "{}");
        Object.entries(v).forEach(([k, x]) => post(`detail var ${k.replace("__relay_internal__pv__", "pv:")}=${JSON.stringify(x).replace(/[0-9]{5,}/g, "N")}`));
      }
      return XS.apply(this, arguments);
    };
    const F = window.fetch;
    window.fetch = function (input, init) {
      const full = String(input && input.url ? input.url : input);
      const u = full.split("?")[0];
      post(`fetch ${u.replace(location.origin, "")} ${name(init && init.body)}`);
      // Bloks: the app id and parameter names (values of params masked to their length).
      if (u.includes("wbloks")) {
        post(`wbloks query ${full.split("?")[1] || ""}`);
        const b = init && init.body;
        const s = typeof b === "string" ? b : b instanceof URLSearchParams ? b.toString() : b instanceof FormData ? [...b.keys()].join("&") : String(b);
        post(`wbloks body keys ${s.split("&").map((kv) => kv.split("=")[0]).join(",")}`);
        const params = new URLSearchParams(s).get("params");
        if (params) post(`wbloks params ${params.replace(/[0-9]{6,}/g, "N").slice(0, 380)}`);
      }
      return F.apply(this, arguments);
    };
  }

  // DM thread layout: the computed style of text bubbles (numbers and keywords, never the text).
  const bubbles = () => {
    if (!location.pathname.startsWith("/direct/t/")) return;
    const cs = (el, keys) => keys.map((k) => `${k}=${getComputedStyle(el)[k]}`).join(" ");
    const texts = [...document.querySelectorAll('div[dir="auto"], span[dir="auto"]')].filter((el) => el.textContent.length > 25 && el.closest('[role="row"], [data-scope="messages_table"], main'));
    texts.slice(-6).forEach((el, i) => {
      let b = el;
      while (b && b.parentElement && getComputedStyle(b).backgroundColor === "rgba(0, 0, 0, 0)") b = b.parentElement;
      const row = el.closest('[role="row"]') || b.parentElement;
      const lh = parseFloat(getComputedStyle(el).lineHeight) || 1;
      once(`b:${i}:${Math.round(b.getBoundingClientRect().width)}`, `bubble ${i}: text ${el.textContent.length} chars, ${Math.round(el.getBoundingClientRect().height / lh)} lines, bubble w ${Math.round(b.getBoundingClientRect().width)} of row w ${Math.round(row.getBoundingClientRect().width)}, window ${innerWidth}`);
      once(`bs:${i}`, `bubble ${i} style: ${cs(b, ["maxWidth", "paddingTop", "paddingLeft", "borderTopLeftRadius", "borderBottomRightRadius"])}`);
      once(`ts:${i}`, `text ${i} style: ${cs(el, ["fontSize", "lineHeight", "fontWeight", "whiteSpace", "wordBreak", "overflowWrap", "textWrap", "maxWidth", "letterSpacing"])}`);
      // Every ancestor that caps width, up to the row.
      let a = el, caps = [];
      while (a && a !== row) {
        const m = getComputedStyle(a).maxWidth;
        if (m !== "none") caps.push(`${a.tagName.toLowerCase()}:${m}`);
        a = a.parentElement;
      }
      once(`c:${i}`, `bubble ${i} max-width chain: ${caps.join(" > ") || "none"}`);
    });
  };
  setInterval(bubbles, 4000);

  // Can taqueria use Instagram's own typing and presence clients on the inbox page? Ids only.
  setTimeout(() => {
    if (!location.pathname.startsWith("/direct/inbox")) return;
    const req = window.require;
    post(`require: ${typeof req}`);
    for (const m of ["IGDTypingIndicatorTransformer", "IGDMAPISendTypingIndicator", "IGDDesktopPresenceUnifiedClientSingleton", "IGDTypingIndicatorTypes"]) {
      try {
        const x = req(m);
        post(`${m}: ${Object.keys(x || {}).join(",")}`);
      } catch (e) {
        post(`${m}: not loaded (${e.message.slice(0, 60)})`);
      }
    }
    try {
      const T = req("IGDTypingIndicatorTransformer");
      const orig = T.transformIGDTypingPayload;
      T.transformIGDTypingPayload = (e) => {
        const r = orig(e);
        post(`typing event: status ${r && r.activityStatus} ttl ${r && r.ttl} thread ${r ? String(r.threadIgId).length : 0} digits`);
        return r;
      };
      post("typing hook installed");
    } catch (e) {
      post(`typing hook failed: ${e.message.slice(0, 80)}`);
    }
    try {
      const P = req("IGDDesktopPresenceUnifiedClientSingleton").IGDDesktopPresenceUnifiedClientSingleton;
      const show = () => {
        const m = P.getPresenceMap();
        const v = [...m.values()];
        post(`presence map ${m.size} entries, active ${v.filter((x) => x && x.presenceStatus === 2).length}, statuses ${[...new Set(v.map((x) => x && x.presenceStatus))].join("/")}, keys ${v[0] ? Object.keys(v[0]).join(",") : "-"}`);
      };
      show();
      P.registerListener(show);
    } catch (e) {
      post(`presence failed: ${e.message.slice(0, 80)}`);
    }
  }, 9000);

  // Chat socket: only call-ish identifiers (topic and field names), never payload text.
  const WS = window.WebSocket;
  const words = (s) => [...new Set(s.match(/[A-Za-z_/]*(?:rtc|call|ring|zenon|voip|typing|presence|activ)[A-Za-z_]*/gi) || [])].slice(0, 12);
  const Hooked = function (url, protocols) {
    const ws = protocols === undefined ? new WS(url) : new WS(url, protocols);
    if (String(url).includes("edge-chat")) {
      ws.addEventListener("message", async (e) => {
        let buf = e.data;
        if (buf instanceof Blob) buf = await buf.arrayBuffer();
        if (!(buf instanceof ArrayBuffer)) return;
        const s = new TextDecoder("latin1").decode(buf);
        const w = words(s);
        if (w.length) post(`socket ${buf.byteLength}B: ${w.join(" ")}`);
      });
    }
    return ws;
  };
  Hooked.prototype = WS.prototype;
  Object.assign(Hooked, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
  window.WebSocket = Hooked;
})();
