// Sends the screen of the person outside, and only what changed. It runs beside the page, because a
// browser slows a page down as soon as another window covers it.
const EVERY = 250, LOST = 20_000, TILE = 128, WIDEST = 2560, FOR_AGENTS = 2000, MOST = 240;
let url, hello, socket, tried = 0, live = false, over = false;
let wall, clock, before = Date.now(), total, heard, beat = 0, told, since = 0;
let watching = 0, agents = false, whole = true, looking = false, busy = false;
let frame, got = false, asks = false, grabbing = false, known;
const canvas = new OffscreenCanvas(1, 1), draw = canvas.getContext("2d", { willReadFrequently: true, alpha: false });

const say = message => socket?.readyState === 1 && socket.send(JSON.stringify(message));
const end = by => {
  if (over) return;
  over = true;
  frame?.close();
  postMessage({ end: by });
  socket?.close();
};
const connect = () => {
  tried = performance.now();
  const own = socket = new WebSocket(url);
  own.binaryType = "arraybuffer";
  own.onopen = () => own.send(JSON.stringify(hello));
  own.onmessage = ({ data }) => {
    if (own !== socket || over) return;
    const news = JSON.parse(data);
    heard = performance.now();
    if (news.end) return end(news.end);
    if (news.token) {
      // This page counts the time itself. Nothing that the server says makes it longer.
      if (!live) {
        total = hello.minutes;
        wall = Date.now() + total * 60_000;
        clock = performance.now() + total * 60_000;
        postMessage({ live: true, watching: 0 });
      } else {
        say({ say: "agents", may: agents });
      }
      hello = { visit: news.visit, token: news.token };
      live = whole = true;
      postMessage({ away: false });
    }
    if ("watching" in news) {
      if (news.watching > watching) whole = true, since = performance.now();
      postMessage({ watching: watching = news.watching });
    }
    if (news.whole) whole = true;
    if (news.look && agents) looking = true;
  };
  own.onclose = () => {
    if (own !== socket || over) return;
    if (!live) return end("lost");
    watching = 0;
    postMessage({ away: true });
  };
};

const encode = async (x, y, width, height, scale, options) => {
  const piece = new OffscreenCanvas(Math.round(width * scale), Math.round(height * scale));
  const pen = piece.getContext("2d", { alpha: false });
  pen.imageSmoothingQuality = "high";
  pen.drawImage(canvas, x, y, width, height, 0, 0, piece.width, piece.height);
  return (await piece.convertToBlob(options)).arrayBuffer();
};
// The parts of the picture that differ from the last one, joined within a row of tiles.
const changed = pixels => {
  const { width, height } = canvas, runs = [];
  for (let y = 0; y < height; y += TILE) {
    const tall = Math.min(TILE, height - y);
    let run;
    for (let x = 0; x < width; x += TILE) {
      const wide = Math.min(TILE, width - x);
      let differs = !known;
      for (let row = y; row < y + tall && !differs; row++) {
        for (let at = row * width + x, last = at + wide; at < last; at++) {
          if (pixels[at] !== known[at]) { differs = true; break; }
        }
      }
      if (!differs) run = null;
      else if (run) run[2] += wide;
      else runs.push(run = [x, y, wide, tall]);
    }
  }
  return runs;
};
const send = async () => {
  if (frame) {
    const from = [frame.displayWidth ?? frame.width, frame.displayHeight ?? frame.height];
    const scale = Math.min(1, WIDEST / Math.max(...from));
    const [width, height] = from.map(side => Math.max(1, Math.round(side * scale)));
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
      whole = true;
    }
    draw.drawImage(frame, 0, 0, width, height);
    frame.close();
    frame = null;
  }
  const { width, height } = canvas;
  if (width === 1) return;
  if (looking) {
    looking = false;
    const scale = Math.min(1, FOR_AGENTS / Math.max(width, height));
    const picture = await encode(0, 0, width, height, scale, { type: "image/jpeg", quality: 0.85 });
    if (agents && socket.readyState === 1) {
      socket.send(new Blob([Uint8Array.of(2), picture]));
      postMessage({ looked: true });
    }
  }
  if (!watching) return;
  if (whole) known = null;
  whole = false;
  const pixels = new Uint32Array(draw.getImageData(0, 0, width, height).data.buffer);
  const runs = changed(pixels);
  known = pixels;
  if (!runs.length) return;
  const parts = await Promise.all(runs.map(run => encode(...run, 1, { type: "image/webp", quality: 0.85 })));
  const head = new DataView(new ArrayBuffer(7));
  [1, width, height, runs.length].forEach((value, n) => n ? head.setUint16(n * 2 - 1, value) : head.setUint8(0, value));
  const pieces = runs.flatMap(([x, y], n) => {
    const place = new DataView(new ArrayBuffer(8));
    place.setUint16(0, x);
    place.setUint16(2, y);
    place.setUint32(4, parts[n].byteLength);
    return [place, parts[n]];
  });
  if (socket.readyState === 1) socket.send(new Blob([head, ...pieces]));
  else whole = true;
};

const tick = () => {
  if (over) return;
  const now = Date.now(), here = performance.now(), slept = now - before > LOST;
  before = now;
  if (slept || here - heard > LOST) return end("lost");
  if (!live) return;
  if (now >= wall || here >= clock) return end("time");
  const left = Math.ceil(Math.min(wall - now, clock - here) / 60_000), more = total + 30 <= MOST;
  if (told !== `${left} ${more}`) postMessage({ left, more });
  told = `${left} ${more}`;
  if (socket.readyState > 1) return here - tried > 2000 && connect();
  if (here - beat > 4000) {
    beat = here;
    say({ say: "here" });
  }
  // Nobody looks, or the line is slower than the screen.
  if (busy || !watching && !looking || socket.bufferedAmount > 1_000_000) return;
  // A screen on which nothing moves may give no picture on its own.
  if ((asks || !got && here - since > 700) && !grabbing) {
    grabbing = true;
    postMessage({ grab: true });
  }
  if (!frame && !whole && !looking) return;
  busy = true;
  send().catch(() => whole = true).finally(() => busy = false);
};
const take = async frames => {
  const reader = frames.getReader();
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return;
    frame?.close();
    if (over) return value.close();
    frame = value;
    got = true;
  }
};

onmessage = ({ data }) => {
  if (data.code) {
    url = data.url;
    agents = data.agents;
    hello = { code: data.code, minutes: data.minutes, agents };
    heard = performance.now();
    asks = !data.frames;
    if (data.frames) take(data.frames);
    connect();
    setInterval(tick, EVERY);
  }
  if ("picture" in data) {
    grabbing = false;
    if (data.picture) {
      frame?.close();
      frame = data.picture;
      got = true;
    }
  }
  if ("agents" in data && !data.code) {
    agents = data.agents;
    if (!agents) looking = false;
    say({ say: "agents", may: agents });
  }
  if (data.longer && total + 30 <= MOST) {
    total += 30;
    wall += 30 * 60_000;
    clock += 30 * 60_000;
    say({ say: "longer" });
  }
  if (data.end) {
    say({ say: "end" });
    end("customer");
  }
};
