// Sends the screen of the person outside, and only what changed. It runs beside the page, because a
// browser slows a page down as soon as another window covers it.
const EVERY = 250, LOST = 20_000, TILE = 128, WIDEST = 3840, SMALLER = 2560, FOR_AGENTS = 2000;
const MORE = 30, MOST = 240, TRIES = 6, FULL = 1_000_000;
let url, hello, socket, tried = 0, tries = 0, live = false, over = false;
let wall, clock, before = Date.now(), total, heard, beat = 0, told, wants = false;
let watching = 0, agents = false, whole = true, wholeAt = -LOST, busy = false;
// The number of the last picture that was sent, of the last one that all windows of ours painted, and
// what is between the two.
let sent = 0, seen = null, flights = [], answered = 0;
// How long a small answer takes, how fast the line is in bytes per millisecond, and how much a pixel costs.
let quick = Infinity, speed = Infinity, dense = 0;
let frame, asks = false, streamed = false, fresh = false, waits, empty, known;
// Pictures that the page shall take. Each one belongs to one request, so none is older than it.
let last = 0;
const grabs = new Map();
const canvas = new OffscreenCanvas(1, 1), draw = canvas.getContext("2d", { willReadFrequently: true, alpha: false });

const say = message => socket.readyState === 1 && socket.send(JSON.stringify(message));
const end = by => {
  if (over) return;
  over = true;
  frame?.close();
  postMessage({ end: by });
  socket.close();
};
const measure = () => {
  const here = performance.now();
  while (flights.length && flights[0].n <= seen) {
    const { at, bytes } = flights.shift(), took = here - Math.max(at, answered);
    quick = Math.min(quick, here - at);
    // A small picture says nothing about how fast the line is.
    if (bytes > 200_000) speed = bytes / Math.max(1, took - quick);
    answered = here;
  }
};
// The server took "longer", and so does this page: by half an hour, and only if it asked for it.
const prolong = minutes => {
  if (wants && minutes === total + MORE) {
    total += MORE;
    wall += MORE * 60_000;
    clock += MORE * 60_000;
  }
  wants = false;
  told = null;
};
const connect = () => {
  tried = performance.now();
  tries++;
  // The code stands beside the request as well, or the server takes only small messages.
  const own = socket = new WebSocket(url, ["zack", hello.token ?? hello.code]);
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
        postMessage({ live: true });
      } else {
        prolong(news.minutes);
        say({ say: "agents", may: agents });
      }
      hello = { visit: news.visit, token: news.token };
      live = whole = true;
      wholeAt = -LOST;
      told = null;
      postMessage({ away: false });
    } else if (news.minutes) {
      prolong(news.minutes);
    }
    if ("watching" in news) {
      // What was drawn before nobody looked is old, unless the browser sends every change by itself.
      if (!watching && news.watching) {
        fresh = streamed;
        waits = performance.now();
        empty = null;
      }
      ({ watching, seen } = news);
      if (watching) measure();
      else flights = [];
      postMessage({ watching, seeing: news.seeing });
    }
    if (news.whole) whole = true;
    if (news.look && agents) look(news.look).catch(() => {});
    if (news.looked) postMessage({ looked: true });
  };
  own.onclose = () => {
    if (own !== socket || over) return;
    watching = 0;
    flights = [];
    if (live) postMessage({ away: true });
  };
};

const grab = again => new Promise(done => {
  grabs.set(++last, done);
  postMessage({ grab: last, again });
});
const encode = async (from, x, y, width, height, scale, options) => {
  const piece = new OffscreenCanvas(Math.round(width * scale), Math.round(height * scale));
  const pen = piece.getContext("2d", { alpha: false });
  pen.imageSmoothingQuality = "high";
  pen.drawImage(from, x, y, width, height, 0, 0, piece.width, piece.height);
  return (await piece.convertToBlob(options)).arrayBuffer();
};
// One picture for one request of an agent, taken after the request and only while the yes to it lasts.
let yes = 0;
const look = async n => {
  const mine = yes, picture = await grab();
  if (!picture) return;
  const { width, height } = picture;
  let quality = 0.85, scale = Math.min(1, FOR_AGENTS / Math.max(width, height)), data;
  do {
    data = await encode(picture, 0, 0, width, height, scale, { type: "image/jpeg", quality });
    quality -= 0.2;
  } while (data.byteLength > FULL && quality > 0);
  picture.close();
  if (over || mine !== yes || !agents || socket.readyState !== 1 || data.byteLength > FULL) return;
  const head = new DataView(new ArrayBuffer(5));
  head.setUint8(0, 2);
  head.setUint32(1, n);
  socket.send(new Blob([head, data]));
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
      else if (run && run[2] < TILE * 8) run[2] += wide;
      else runs.push(run = [x, y, wide, tall]);
    }
  }
  return runs;
};
const send = async () => {
  if (frame) {
    const from = [frame.displayWidth ?? frame.width, frame.displayHeight ?? frame.height];
    const longest = Math.max(...from);
    // Every pixel, unless the line would need seconds for it.
    const size = Math.min(longest, WIDEST), cost = from[0] * from[1] * (size / longest) ** 2 * dense / speed;
    const most = canvas.width > SMALLER || canvas.height > SMALLER || canvas.width === 1 ? 3000 : 1500;
    const scale = (cost > most ? Math.min(size, SMALLER) : size) / longest;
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
  if (whole) {
    known = null;
    wholeAt = performance.now();
  }
  whole = false;
  const pixels = new Uint32Array(draw.getImageData(0, 0, width, height).data.buffer);
  const runs = changed(pixels);
  known = pixels;
  if (!runs.length) return;
  const parts = await Promise.all(runs.map(run => encode(canvas, ...run, 1, { type: "image/webp", quality: 0.85 })));
  // A few messages instead of a large one, so that a slow line always moves.
  const messages = [];
  let bytes = 0;
  runs.forEach(([x, y], n) => {
    const size = parts[n].byteLength, place = new DataView(new ArrayBuffer(8));
    place.setUint16(0, x);
    place.setUint16(2, y);
    place.setUint32(4, size);
    if (!messages.length || messages.at(-1).size + size > 200_000 || messages.at(-1).count > 300) messages.push({ size: 0, count: 0, pieces: [] });
    const message = messages.at(-1);
    message.size += size;
    message.count++;
    message.pieces.push(place, parts[n]);
    bytes += size;
  });
  if (over || socket.readyState !== 1) return whole = true;
  for (const { count, pieces } of messages) {
    const head = new DataView(new ArrayBuffer(7));
    head.setUint8(0, 1);
    [width, height, count].forEach((value, n) => head.setUint16(n * 2 + 1, value));
    socket.send(new Blob([head, ...pieces]));
  }
  const area = runs.reduce((sum, run) => sum + run[2] * run[3], 0);
  if (area > width * height / 4) dense = bytes / area;
  flights.push({ n: ++sent, at: performance.now(), bytes });
  say({ say: "sent", n: sent });
};
// Asks the page for a picture. A browser that shares and gives none for ten seconds gives none at all.
const refresh = async () => {
  waits = Infinity;
  const picture = await grab(true);
  waits = performance.now();
  if (!picture) {
    empty ??= waits;
    if (waits - empty > 10_000 && watching) {
      say({ say: "blank" });
      end("blank");
    }
    return;
  }
  empty = null;
  if (over) return picture.close();
  frame?.close();
  frame = picture;
  fresh = true;
};

const tick = () => {
  if (over) return;
  const now = Date.now(), here = performance.now(), slept = now - before > LOST;
  before = now;
  if (!live) {
    // The link is still good. The page offers to try again.
    if (tries >= TRIES && socket.readyState > 1 || here - heard > LOST) return end("failed");
    return socket.readyState > 1 && here - tried > 1000 && connect();
  }
  if (slept || here - heard > LOST) return end("lost");
  if (now >= wall || here >= clock) return end("time");
  const open = socket.readyState === 1;
  const left = Math.ceil(Math.min(wall - now, clock - here) / 60_000), more = total + MORE <= MOST, can = open && !wants;
  if (told !== `${left} ${more} ${can}`) postMessage({ left, more, can });
  told = `${left} ${more} ${can}`;
  if (socket.readyState > 1) return here - tried > 2000 && connect();
  if (open && here - beat > 4000) {
    beat = here;
    say({ say: "here" });
  }
  if (busy || !open || !watching) return;
  // A screen on which nothing moves may give no picture on its own.
  if (!frame && (asks || !fresh || canvas.width === 1) && here - waits > (asks ? 0 : 700)) refresh();
  if (!fresh || !frame && (!whole || canvas.width === 1)) return;
  // One picture on its way and one behind it. A slow line then gets fewer, never older ones.
  // The server drops a window that says nothing for ten seconds.
  if (flights.length && here - flights[0].at > LOST) flights.shift();
  const ready = flights.length < 2;
  if (whole ? here - wholeAt < 2000 && !ready : !ready) return;
  if (socket.bufferedAmount > FULL) return;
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
    fresh = streamed = true;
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
    grabs.get(data.n)?.(data.picture);
    grabs.delete(data.n);
  }
  if ("agents" in data && !data.code) {
    agents = data.agents;
    yes++;
    say({ say: "agents", may: agents });
  }
  if (data.longer) {
    if (!wants && total + MORE <= MOST && socket.readyState === 1) {
      wants = true;
      say({ say: "longer" });
    }
    told = null;
  }
  if (data.end) {
    say({ say: "end" });
    end("customer");
  }
};
