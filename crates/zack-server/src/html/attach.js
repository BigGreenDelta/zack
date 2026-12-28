(() => {
  const form = document.currentScript.closest("form");
  const picker = form.querySelector("[data-attach]");
  const input = picker.querySelector("input");
  const status = picker.querySelector("output");
  const text = form.elements.text;
  picker.hidden = false;
  form.addEventListener("submit", event => {
    if (input.disabled) event.preventDefault();
  });
  input.onchange = async () => {
    const file = input.files[0];
    if (!file) return;
    input.disabled = true;
    const submit = form.querySelector("button");
    submit.disabled = true;
    try {
      if (!file.size) throw Error("Choose a nonempty file.");
      let part = {name: file.name};
      for (let at = 0; at < file.size;) {
        status.textContent = "Uploading " + Math.floor(100 * at / file.size) + "%";
        const bytes = new Uint8Array(await file.slice(at, at + 196608).arrayBuffer());
        let raw = "";
        for (const byte of bytes) raw += String.fromCharCode(byte);
        at += bytes.length;
        const response = await fetch("/api/v1/op/file.add", {
          method: "POST",
          headers: {"Content-Type":"application/json", "Idempotency-Key":crypto.randomUUID()},
          body: JSON.stringify({...part, data:btoa(raw), last:at === file.size})
        });
        if (!response.ok) throw Error(response.status === 413 ? "File too large." : "Upload failed. Try again.");
        part = (await response.json()).data;
      }
      text.value += (text.value ? "\n" : "") + part.markdown;
      status.textContent = "Attached. Send the form to share it.";
    } catch (error) {
      status.textContent = error.message;
    } finally {
      input.value = "";
      input.disabled = submit.disabled = false;
    }
  };
})();
