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
    if (form.method !== "post") return;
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
})();
