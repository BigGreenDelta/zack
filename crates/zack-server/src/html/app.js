// Zack works without this file. It keeps typed text through a reload or a lost connection,
// and it stops a second tap while the first one is on its way.
(() => {
  const store = sessionStorage, prefix = "draft ";
  const alert = document.querySelector("[role=alert]");
  // The server marks the page after a form it has taken. Any other page may only mean that the
  // connection was lost on the way.
  if (location.hash === "#saved") {
    store.removeItem(store.getItem("sent"));
    history.replaceState(null, "", location.pathname + location.search);
  }

  for (const form of document.querySelectorAll("form[data-keep]")) {
    const key = prefix + form.getAttribute("action") + " " + form.dataset.keep;
    const fields = [...form.elements].filter(e => e.name && e.name !== "csrf" && e.type !== "submit");
    const typed = fields.filter(e => e.matches("textarea,input.t"));
    const kept = JSON.parse(store.getItem(key) || "null");
    if (kept && !alert && typed.some(e => e.name in kept && kept[e.name] !== e.value)) {
      for (const e of fields) if (e.name in kept) {
        if (e.type === "checkbox") e.checked = kept[e.name]; else e.value = kept[e.name];
      }
      const note = document.createElement("p"), drop = document.createElement("button");
      note.className = "kept";
      note.setAttribute("role", "status");
      note.textContent = "Your unsent text is back.";
      drop.type = "button";
      drop.textContent = "Discard it";
      drop.onclick = () => { store.removeItem(key); location.reload(); };
      note.append(drop);
      form.prepend(note);
    }
    form.addEventListener("input", () => {
      const now = {};
      for (const e of fields) now[e.name] = e.type === "checkbox" ? e.checked : e.value;
      try { store.setItem(key, JSON.stringify(now)); } catch {}
    });
    form.addEventListener("submit", () => store.setItem("sent", key));
  }
  document.addEventListener("submit", event => {
    const form = event.target;
    if (form.method !== "post" || event.defaultPrevented) return;
    if (form.dataset.busy) return event.preventDefault();
    form.dataset.busy = "1";
    event.submitter?.setAttribute("aria-busy", "true");
    if (form.getAttribute("action") === "/logout" || event.submitter?.value === "signout") store.clear();
  });
  // Back from the next page, the form can be used again.
  addEventListener("pageshow", () => {
    for (const form of document.querySelectorAll("form[data-busy]")) delete form.dataset.busy;
    for (const e of document.querySelectorAll("[aria-busy]")) e.removeAttribute("aria-busy");
  });

  // Notifications. Only the browser can ask for them, and only in answer to a tap.
  const push = document.querySelector("form[data-push]");
  if (push) {
    const say = what => {
      push.hidden = what === "home" || what === "none" || what === "blocked";
      for (const e of document.querySelectorAll("[data-when]")) e.hidden = e.dataset.when !== what;
    };
    const state = () => {
      const able = "Notification" in window && (window.pushManager || ("PushManager" in window && navigator.serviceWorker));
      const apple = /iP(hone|ad|od)/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
      if (!able) return apple && !navigator.standalone ? "home" : "none";
      return Notification.permission === "denied" ? "blocked" : "";
    };
    // Safari subscribes without a worker. The others need one to show the message.
    const manager = async () => {
      if (window.pushManager) return window.pushManager;
      await navigator.serviceWorker.register("/sw.js");
      return (await navigator.serviceWorker.ready).pushManager;
    };
    say(state());
    push.addEventListener("submit", async event => {
      event.preventDefault();
      const button = push.querySelector("button");
      button.disabled = true;
      try {
        if (await Notification.requestPermission() !== "granted") return say(state());
        const pushes = await manager();
        // An older subscription may belong to another key.
        await (await pushes.getSubscription())?.unsubscribe();
        const text = atob(push.dataset.push.replace(/-/g, "+").replace(/_/g, "/"));
        const { endpoint, keys } = (await pushes.subscribe({
          userVisibleOnly: true,
          applicationServerKey: Uint8Array.from(text, c => c.charCodeAt(0)),
        })).toJSON();
        push.elements.endpoint.value = endpoint;
        push.elements.key.value = keys.p256dh;
        push.elements.secret.value = keys.auth;
        push.submit();
      } catch {
        say("failed");
      } finally {
        button.disabled = false;
      }
    });
  }
})();
