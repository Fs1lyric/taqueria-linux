// Injected into the hidden realtime page (instagram.com/direct/inbox/). Instagram's own code opens
// its own chat socket (wss://edge-chat.instagram.com/chat); this notices traffic on it and tells
// Lumen "something happened", throttled. Typing and activity status come from Instagram's own
// clients on this page, and your typing goes out through Instagram's own function. Nothing here
// touches the socket itself.
(() => {
  if (window.__lumenRt) return;
  window.__lumenRt = true;
  const post = (m) => {
    try {
      window.chrome.webview.postMessage(m);
    } catch {}
  };
  const GAP = 800;
  let last = 0;
  let timer = null;
  const ping = () => {
    const now = Date.now();
    if (now - last >= GAP) {
      last = now;
      post({ type: "rt" });
    } else if (!timer) {
      timer = setTimeout(() => {
        timer = null;
        last = Date.now();
        post({ type: "rt" });
      }, GAP - (now - last));
    }
  };
  const Native = window.WebSocket;
  // Chat sockets that are open right now; Lumen hears "rt-open" when the first one connects and
  // "rt-closed" when the last one goes away (reconnects can overlap).
  let open = 0;
  function Hooked(url, protocols) {
    const ws = protocols === undefined ? new Native(url) : new Native(url, protocols);
    const u = String(url);
    // Any of Instagram's / Meta's sockets: chat isn't guaranteed to stay on edge-chat alone.
    if (!u.includes("edge-chat") && /(instagram\.com|facebook\.com|fbcdn\.net)/.test(u)) {
      ws.addEventListener("message", (e) => {
        const d = e.data;
        if ((d ? (d.byteLength ?? d.size ?? d.length ?? 0) : 0) > 8) ping();
      });
    }
    if (u.includes("edge-chat")) {
      let counted = false;
      ws.addEventListener("open", () => {
        counted = true;
        if (open++ === 0) post({ type: "rt-open" });
      });
      ws.addEventListener("message", (e) => {
        const d = e.data;
        const n = d ? (d.byteLength ?? d.size ?? d.length ?? 0) : 0;
        // Keepalives and acks are a few bytes; anything bigger may be a message, reaction or seen.
        if (n > 8) ping();
      });
      ws.addEventListener("close", () => {
        if (!counted) return;
        counted = false;
        if (--open === 0) post({ type: "rt-closed" });
      });
    }
    return ws;
  }
  Hooked.prototype = Native.prototype;
  Object.assign(Hooked, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
  window.WebSocket = Hooked;

  // Instagram's own inbox page writes the unread count into the title ("(2) Inbox • Direct") as soon
  // as a message lands, whatever carried it: a second signal the socket hook can't miss. Attached once
  // the document exists (this script runs before it does), and after the socket hook so a failure here
  // can't take that down.
  const watchTitle = () => {
    try {
      let last = document.title;
      new MutationObserver(() => {
        if (document.title !== last) {
          last = document.title;
          ping();
        }
      }).observe(document.head || document.documentElement, { subtree: true, childList: true, characterData: true });
    } catch {}
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watchTitle);
  else watchTitle();

  // Incoming calls: Instagram's ring dialog (buttons "Join Call" / "Decline Call", phase-0 capture).
  // taqueria shows its own ring card and answers through these buttons.
  const button = (label) => document.querySelector(`[aria-label="${label}"]`);
  let ringing = false;
  setInterval(() => {
    const join = button("Join Call");
    if (join && !ringing) {
      ringing = true;
      const dialog = join.closest('[role="dialog"],[role="alertdialog"]') || join.parentElement;
      const caller = ((dialog && dialog.innerText) || "").split("\n").map((l) => l.trim()).find((l) => l) || "";
      // The dialog says what kind of call it is ("…video call…" / "…audio call…").
      const video = /video/i.test((dialog && dialog.innerText) || "");
      post({ type: "call", ringing: caller.slice(0, 80), video });
    } else if (!join && ringing) {
      ringing = false;
      post({ type: "call", ringEnded: true });
    }
  }, 500);
  window.__lumenAnswer = (yes) => {
    const b = button(yes ? "Join Call" : "Decline Call");
    // The label sits on an <svg>; a bubbling click reaches Instagram's handler on its button.
    if (b) (b.closest('[role="button"],button') || b).dispatchEvent(new MouseEvent("click", { bubbles: true }));
  };
  // Typing and activity status. Instagram's modules load after this script, so keep trying until
  // each one is there; each hook installs once.
  const req = (m) => window.require(m);
  let typingHooked = false;
  let presenceHooked = false;
  const hookTyping = () => {
    // Instagram parses every typing event here (`{activityStatus 1|0, senderIgId, threadIgId}`).
    const T = req("IGDTypingIndicatorTransformer");
    const parse = T.transformIGDTypingPayload;
    T.transformIGDTypingPayload = (e) => {
      const r = parse(e);
      try {
        if (r && r.threadIgId != null && r.senderIgId != null) post({ type: "typing", thread: String(r.threadIgId), sender: String(r.senderIgId), on: r.activityStatus === 1 });
      } catch {}
      return r;
    };
    typingHooked = true;
  };
  const hookPresence = () => {
    const P = req("IGDDesktopPresenceUnifiedClientSingleton").IGDDesktopPresenceUnifiedClientSingleton;
    let t = null;
    // Status 2 is Instagram's PresenceStatus.Active. Batched: the map can change many times a second.
    const send = () => {
      clearTimeout(t);
      t = setTimeout(() => {
        const people = [...P.getPresenceMap()].map(([id, v]) => [String(id), !!v && v.presenceStatus === 2, Math.floor(Number(v && v.lastActiveTimeSeconds) || 0)]);
        post({ type: "presence", people });
      }, 500);
    };
    P.registerListener(send);
    // Instagram's inbox UI starts the presence stream; on this hidden page nothing may have, and
    // without it the map stays empty (nobody shows active). Starting it is a no-op when it's open.
    try {
      P.startStream();
    } catch {}
    send();
    presenceHooked = true;
  };
  // A new message: Instagram's client emits this the moment one lands on its socket (it's what
  // drives its own notifications). Sent straight away, not throttled: only the thread, so Lumen
  // fetches exactly that chat.
  let messageHooked = false;
  const hookMessages = () => {
    req("getIGDNotificationEventEmitter")().addListener("newMessage", (m) => {
      try {
        if (m && m.threadFbid != null) post({ type: "msg", thread: String(m.threadFbid) });
      } catch {}
    });
    messageHooked = true;
  };
  const hooks = setInterval(() => {
    if (typeof window.require !== "function") return;
    try {
      if (!typingHooked) hookTyping();
    } catch {}
    try {
      if (!presenceHooked) hookPresence();
    } catch {}
    try {
      if (!messageHooked) hookMessages();
    } catch {}
    if (typingHooked && presenceHooked && messageHooked) clearInterval(hooks);
  }, 2000);
  // Instagram's composer calls this with the thread fbid; it only ever does it in 1:1 chats.
  window.__lumenTyping = (thread, on) => {
    try {
      req("IGDMAPISendTypingIndicator")(thread, on);
    } catch {}
  };

  // Join a call already going in this chat (on your phone, say) the way Instagram's own Join
  // button does: its ongoing-call record carries the server info that joins instead of ringing
  // anew. The call page then opens through `window.open` below. `thread` is the chat's fbid.
  window.__lumenJoin = (thread, video) => {
    (async () => {
      let info = null;
      try {
        const ReQL = req("ReQL");
        const I64 = req("I64");
        const db = await req("LSDatabaseSingleton").LSDatabaseSingleton;
        const rows = await ReQL.toArrayAsync(ReQL.fromTableAscending(db.tables.rtc_ongoing_calls_on_threads_v2));
        for (const r of rows) {
          let ig = null;
          try {
            const t = await ReQL.firstAsync(ReQL.fromTableAscending(db.tables.ig_thread_info, ["igThreadId"]).getKeyRange(r.threadKey));
            ig = t && t.igThreadId;
          } catch {}
          const keys = [r.threadKey, ig].filter((k) => k != null).map((k) => (typeof k === "string" ? k : I64.to_string(k)));
          if (keys.includes(String(thread)) && r.ongoingCallServerInfoData) {
            info = r.ongoingCallServerInfoData;
            break;
          }
        }
      } catch {}
      const url = `https://www.instagram.com/call/?has_video=${!!video}&ig_thread_id=${thread}` + (info ? `&server_info_data=${encodeURIComponent(info)}` : "");
      post({ type: "call", open: url });
    })();
  };

  // Joining opens the call in a new tab: hand its URL to taqueria's hidden call webview instead.
  const nativeOpen = window.open;
  window.open = function (url, ...rest) {
    if (/\/call\//.test(String(url))) {
      post({ type: "call", open: String(url) });
      return window;
    }
    return nativeOpen.call(window, url, ...rest);
  };
})();
