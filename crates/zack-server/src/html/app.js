// Zack works without this file. It keeps typed text through a reload or a lost connection,
// and it stops a second tap while the first one is on its way.
(() => {
  const store = sessionStorage, me = document.body.dataset.me, mine = `draft ${me} `;
  // A draft is for the person who typed it. Whoever is signed in now, the others are gone first.
  if (me) for (const key of Object.keys(store)) {
    if (key.startsWith("draft ") && !key.startsWith(mine)) store.removeItem(key);
  }
  // The server marks the page after a form it has taken. Any other page may only mean that the
  // connection was lost on the way.
  if (location.hash === "#saved") {
    store.removeItem(store.getItem("sent"));
    document.getElementById("saved")?.scrollIntoView();
    const here = new URL(location.href);
    for (const name of ["said", "at"]) here.searchParams.delete(name);
    history.replaceState(null, "", here.pathname + here.search);
  }

  for (const form of document.querySelectorAll("form[data-keep]")) {
    const key = mine + form.getAttribute("action") + " " + form.dataset.keep;
    // The id of the write and what the person saw first are kept with the text.
    const fields = [...form.elements].filter(e => e.name && !["csrf", "by"].includes(e.name) && e.type !== "submit");
    const shown = fields.filter(e => e.type !== "hidden");
    const value = e => e.type === "checkbox" ? e.checked : e.value;
    const keep = () => {
      try { store.setItem(key, JSON.stringify(Object.fromEntries(fields.map(e => [e.name, value(e)])))); } catch {}
    };
    const kept = JSON.parse(store.getItem(key) || "null");
    // What the server gave back is newer than any draft.
    if ("sent" in form.dataset) keep();
    else if (kept && shown.some(e => e.name in kept && kept[e.name] !== value(e))) {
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
    form.addEventListener("input", keep);
    form.addEventListener("submit", () => store.setItem("sent", key));
    document.querySelector("[data-drop]")?.addEventListener("click", () => store.removeItem(key));
  }
  document.addEventListener("submit", event => {
    const form = event.target;
    if (form.method !== "post") return;
    if (form.dataset.busy) return event.preventDefault();
    form.dataset.busy = "1";
    event.submitter?.setAttribute("aria-busy", "true");
    // Without a connection some browsers stay on this page. The same write sent again is safe.
    setTimeout(free, 5000);
    if (form.getAttribute("action") === "/logout" || event.submitter?.value === "signout") store.clear();
  });
  const free = () => {
    for (const form of document.querySelectorAll("form[data-busy]")) delete form.dataset.busy;
    for (const e of document.querySelectorAll("[aria-busy]")) e.removeAttribute("aria-busy");
  };
  // Back from the next page, the form can be used again.
  addEventListener("pageshow", free);
})();
