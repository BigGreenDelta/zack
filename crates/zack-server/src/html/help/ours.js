// Our side: the link until somebody opens it, then their screen, then the end.
const page = document.querySelector("[data-socket]"), words = page.dataset, find = name => page.querySelector(`[data-${name}]`);
const view = name => page.querySelectorAll("[data-view]").forEach(part => part.hidden = part.dataset.view !== name);
const canvas = page.querySelector("canvas"), draw = canvas.getContext("2d", { alpha: false });
const copy = find("copy"), link = find("link"), SILENT = 10_000, WIDEST = 3840, PARTS = 400;
let socket, stage, given = false, until = 0, wall = 0, over = false, failed = 0, heard = 0, heardAt = 0, waits = 0;
// Every loss makes what is still being decoded worthless.
let turn = 0, drawn = Promise.resolve();
const spent = () => performance.now() > until || Date.now() > wall;

const copied = asked => navigator.clipboard.writeText(link.textContent).then(() => copy.textContent = words.copied, () => {
  // Some browsers want a click first. If that does not help either, the address is marked for the keys.
  if (!asked) return;
  getSelection().selectAllChildren(link);
  find("keys").hidden = false;
});
if (navigator.clipboard) {
  copy.hidden = false;
  copy.onclick = () => copied(true);
}

// Nothing of their screen stays in this page when nobody shows it any more.
const blank = () => {
  turn++;
  canvas.width = canvas.height = 1;
  canvas.hidden = find("size").hidden = true;
  find("wait").hidden = false;
  find("late").hidden = true;
  waits = performance.now();
};
// The parts of one message. The server checked it, and this page does not take its word for it.
const parts = data => {
  const read = new DataView(data), size = [read.getUint16(1), read.getUint16(3)], count = read.getUint16(5), found = [];
  if (Math.min(...size) < 1 || Math.max(...size) > WIDEST || count < 1 || count > PARTS) return;
  let at = 7;
  for (let n = 0; n < count; n++) {
    const x = read.getUint16(at), y = read.getUint16(at + 2), length = read.getUint32(at + 4);
    at += 8;
    if (x >= size[0] || y >= size[1] || at + length > data.byteLength) return;
    found.push([new Blob([new Uint8Array(data, at, length)]), x, y]);
    at += length;
  }
  return at === data.byteLength ? { size, found } : undefined;
};
const paint = async (data, mine) => {
  const { size, found } = parts(data) ?? {};
  if (!size) return;
  for (const [blob, x, y] of found) {
    if (mine !== turn || spent()) return;
    const picture = await createImageBitmap(blob);
    // It may have ended while the browser was busy with it.
    if (mine === turn && !spent() && x + picture.width <= size[0] && y + picture.height <= size[1]) {
      if (canvas.width !== size[0] || canvas.height !== size[1]) [canvas.width, canvas.height] = size;
      draw.drawImage(picture, x, y);
    }
    picture.close();
  }
  if (mine !== turn || spent()) return;
  canvas.hidden = find("size").hidden = false;
  find("wait").hidden = find("late").hidden = true;
};
const hold = why => {
  over = true;
  blank();
  find("away").hidden = true;
  document.body.classList.remove("screen");
  view(why);
};
const count = () => {
  if (until === Infinity) return;
  const left = Math.max(0, Math.ceil(Math.min(until - performance.now(), wall - Date.now()) / 60_000));
  page.querySelectorAll("[data-left]").forEach(part => part.textContent = words.rest.replace("#", left));
};
const connect = () => {
  const own = socket = new WebSocket(words.socket);
  heard = performance.now();
  heardAt = Date.now();
  own.binaryType = "arraybuffer";
  own.onmessage = ({ data }) => {
    if (own !== socket || over) return;
    heard = performance.now();
    heardAt = Date.now();
    failed = 0;
    find("away").hidden = true;
    // One after the other, or an old part covers a new one.
    const mine = turn;
    if (typeof data !== "string") return drawn = drawn.then(() => paint(data, mine)).catch(() => {});
    const now = JSON.parse(data);
    if (now.done) return drawn = drawn.then(() => mine === turn && !canvas.hidden && own.readyState === 1 && own.send(now.done));
    if (!now.stage) return;
    if (now.stage === "full") return hold("full");
    // It got longer in the last moment, and only a whole picture helps now.
    if (stage === "live" && spent() && now.stage === stage && now.left) return own.close();
    until = performance.now() + now.left * 1000;
    wall = Date.now() + now.left * 1000;
    count();
    find("agents").hidden = !now.agents;
    if (now.stage === "ended") {
      hold("ended");
      page.querySelectorAll("[data-by]").forEach(part => part.hidden = part.dataset.by !== now.by);
      find("given").hidden = !now.looked;
      return;
    }
    // Once, as soon as the link is good for something.
    if (now.stage === "invited" && !given && navigator.clipboard) copied();
    given = true;
    if (now.stage !== stage || now.away) blank();
    find("gap").hidden = !now.away;
    stage = now.stage;
    document.body.classList.toggle("screen", stage === "live");
    view(stage);
  };
  own.onclose = () => own === socket && lost();
};
const lost = () => {
  if (over) return;
  const old = socket;
  socket = null;
  old?.close();
  until = wall = Infinity;
  blank();
  find("away").hidden = false;
  // The page stays as it is. Loading it again by itself would never come to an end.
  if (++failed > 5) return hold("failed");
  setTimeout(connect, 1000);
};
const watch = () => {
  if (over) return;
  const here = performance.now();
  // A line that only stopped talking looks open for minutes. Either clock may stand still in a sleep.
  if (socket && Math.max(here - heard, Date.now() - heardAt) > SILENT) lost();
  if (stage !== "live") return;
  // The server says who ended it. Until then nothing is left to see.
  if (spent() && !canvas.hidden) blank();
  if (canvas.hidden && find("away").hidden && find("gap").hidden && here - waits > SILENT) {
    find("wait").hidden = true;
    find("late").hidden = false;
  }
};
// Works without a connection, too: then the form of this page goes the usual way.
find("end").onclick = () => socket?.readyState === 1 ? socket.send("end") : find("stop").click();
find("again").onclick = () => location.reload();
const real = () => find("size").textContent = canvas.classList.toggle("real") ? words.fit : words.real;
canvas.onclick = find("size").onclick = real;
addEventListener("pagehide", () => {
  over = true;
  blank();
  socket?.close();
});
addEventListener("pageshow", event => event.persisted && location.reload());
setInterval(count, 5000);
setInterval(watch, 500);
connect();
