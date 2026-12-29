// The browser's own speech. Zack never hears anything, but some browsers ask their maker for the words.
const say = document.currentScript.dataset;
const Speech = window.SpeechRecognition || window.webkitSpeechRecognition;
for (const field of Speech ? document.querySelectorAll("textarea[data-speak]") : []) {
  const [speak, back] = [say.start, say.back].map(name => {
    const b = document.createElement("button");
    b.type = "button"; b.className = "q"; b.textContent = name;
    return b;
  });
  const note = document.createElement("p");
  note.className = "fine"; note.role = "status";
  (field.closest("label") || field).after(speak, note);
  let now, before, mine;
  speak.onclick = () => {
    if (now) return now.stop();
    const { value, selectionStart: a, selectionEnd: b } = field;
    const [front, rest] = [value.slice(0, a), value.slice(b)];
    now = new Speech();
    now.lang = navigator.language;
    now.interimResults = true;
    [before, mine] = [value, value];
    now.onresult = e => {
      // Whoever types meanwhile is right.
      if (field.value !== mine) return now.stop();
      const words = [...e.results].map(r => r[0].transcript.trim()).join(" ");
      const text = front + (/\S$/.test(front) ? " " : "") + words;
      field.value = text + (/^\S/.test(rest) ? " " : "") + rest;
      field.setSelectionRange(text.length, text.length);
      mine = field.value;
      speak.after(back);
    };
    now.onerror = e => {
      now.why = { "not-allowed": say.allow, "no-speech": say.nothing }[e.error]
        || say.cannot;
    };
    now.onend = () => { note.textContent = now.why || ""; now = null; speak.textContent = say.start; };
    speak.textContent = say.stop;
    note.textContent = say.listening;
    now.start();
  };
  back.onclick = () => { if (field.value === mine) field.value = before; back.remove(); };
}
