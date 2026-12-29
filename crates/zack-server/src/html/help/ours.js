// Our side: the link until somebody opens it, then their screen, then the end.
const page = document.querySelector("[data-socket]"), find = name => page.querySelector(`[data-${name}]`);
const view = name => page.querySelectorAll("[data-view]").forEach(part => part.hidden = part.dataset.view !== name);
const canvas = page.querySelector("canvas"), draw = canvas.getContext("2d", { alpha: false });
const copy = find("copy"), link = find("link").textContent;
const copied = () => navigator.clipboard.writeText(link).then(() => copy.textContent = "Link copied", () => {});
let socket, given = false, until = 0, over = false, failed = 0, drawn = Promise.resolve();
if (navigator.clipboard) {
  copy.hidden = false;
  copy.onclick = copied;
}

const paint = async data => {
  const read = new DataView(data), size = [read.getUint16(1), read.getUint16(3)];
  // Their page never sends more. Something else that has the link might.
  if (Math.max(...size) > 2560) return;
  const parts = [];
  for (let at = 7, n = read.getUint16(5); n--;) {
    const x = read.getUint16(at), y = read.getUint16(at + 2), length = read.getUint32(at + 4);
    parts.push([createImageBitmap(new Blob([new Uint8Array(data, at + 8, length)])), x, y]);
    at += 8 + length;
  }
  const pictures = await Promise.all(parts.map(part => part[0]));
  if (canvas.width !== size[0] || canvas.height !== size[1]) [canvas.width, canvas.height] = size;
  pictures.forEach((picture, n) => {
    draw.drawImage(picture, parts[n][1], parts[n][2]);
    picture.close();
  });
  canvas.hidden = false;
  find("wait").hidden = true;
};
const count = () => {
  const left = Math.max(0, Math.ceil((until - Date.now()) / 60_000));
  page.querySelectorAll("[data-left]").forEach(part => part.textContent = `${left} min left`);
};
const connect = () => {
  socket = new WebSocket(page.dataset.socket);
  socket.binaryType = "arraybuffer";
  socket.onmessage = ({ data }) => {
    failed = 0;
    find("away").hidden = true;
    // One after the other, or an old part covers a new one.
    if (typeof data !== "string") return drawn = drawn.then(() => paint(data)).catch(() => {});
    const now = JSON.parse(data);
    until = Date.now() + now.left * 1000;
    count();
    find("agents").hidden = !now.agents;
    if (now.stage === "ended") {
      over = true;
      page.querySelectorAll("[data-by]").forEach(part => part.hidden = part.dataset.by !== (now.by));
      // Nothing of it stays on our side either.
      canvas.width = canvas.height = 1;
    }
    // Once, as soon as the link is good for something. Some browsers want a click for it.
    if (now.stage === "invited" && !given && navigator.clipboard) copied();
    given = true;
    document.body.classList.toggle("screen", now.stage === "live");
    view(now.stage);
  };
  socket.onclose = () => {
    if (over) return;
    find("away").hidden = false;
    // The page itself knows what became of it.
    if (++failed > 5) return location.reload();
    setTimeout(connect, 1000);
  };
};
find("end").onclick = () => socket.send("end");
canvas.onclick = () => canvas.classList.toggle("real");
setInterval(count, 5000);
connect();
