// The page of the person who shows their screen. The words stand in the page, in their language.
// What stands there without this script is meant for a browser that does not understand it.
const page = document.querySelector("[data-code]"), words = page.dataset, agent = navigator.userAgent;
const find = name => page.querySelector(`[data-${name}]`);
const view = name => page.querySelectorAll("[data-view]").forEach(part => part.hidden = part.dataset.view !== name);
const hint = name => page.querySelectorAll("[data-hint]").forEach(part => part.hidden = part.dataset.hint !== name);
// An iPad says that it is a Mac.
const phone = /Android|iPhone|iPad|iPod|Mobile/.test(agent) || /Mac/.test(agent) && navigator.maxTouchPoints > 1;
const safari = /Safari/.test(agent) && !/Chrom|Edg|Firefox/.test(agent);
const able = navigator.mediaDevices?.getDisplayMedia && window.OffscreenCanvas && !safari;
view(phone ? "phone" : able ? "ask" : "browser");

const show = async minutes => {
  view("choose");
  let stream;
  try {
    stream = await navigator.mediaDevices.getDisplayMedia({
      video: { frameRate: { max: 10 } }, audio: false,
      monitorTypeSurfaces: "include", surfaceSwitching: "include", selfBrowserSurface: "exclude",
    });
  } catch (error) {
    view("ask");
    return hint(/Mac/.test(agent) && /system/i.test(error.message) ? "mac" : "none");
  }
  view("joining");
  hint();
  const [track] = stream.getVideoTracks();
  let worker, over = false, looked = false, slow;
  // However it ends, nothing is captured after it.
  const stop = by => {
    if (over) return;
    over = true;
    clearTimeout(slow);
    removeEventListener("pagehide", end);
    stream.getTracks().forEach(track => track.stop());
    worker?.terminate();
    document.title = "Zack";
    // Nobody saw anything yet, and the link still works.
    if (by === "failed" || by === "full") return view("ask"), hint(by);
    view(by === "gone" ? "gone" : "ended");
    page.querySelectorAll("[data-by]").forEach(part => part.hidden = part.dataset.by !== by);
    find("given").hidden = !looked;
  };
  const end = () => {
    worker.postMessage({ end: true });
    // If the worker hangs, it is over all the same.
    setTimeout(stop, 1000, "customer");
  };
  const play = async () => {
    const video = document.createElement("video");
    video.muted = true;
    video.srcObject = stream;
    await video.play();
    return video;
  };
  // One video goes on for our side. An agent gets one of its own that starts after its request, so
  // it cannot show anything older.
  // A video that got no first picture gets none later, but the next one may.
  let running;
  const grab = async again => {
    const video = await (again ? running ??= play() : play());
    try {
      return await createImageBitmap(video);
    } finally {
      if (!again) video.srcObject = null;
    }
  };
  try {
    worker = new Worker("/help/show.js");
  } catch {
    return stop("failed");
  }
  worker.onerror = () => stop("failed");
  slow = setTimeout(stop, 25_000, "failed");
  track.contentHint = "detail";
  const start = { code: words.code, minutes, agents: !!find("agents")?.checked, url: words.socket };
  if (window.MediaStreamTrackProcessor) start.frames = new MediaStreamTrackProcessor({ track, maxBufferSize: 1 }).readable;
  worker.postMessage(start, start.frames ? [start.frames] : []);
  track.onended = end;
  addEventListener("pagehide", end);
  find("end").onclick = end;
  find("longer").onclick = () => {
    find("longer").disabled = true;
    worker.postMessage({ longer: true });
  };
  const may = find("still");
  if (may) {
    may.checked = start.agents;
    may.onchange = () => worker.postMessage({ agents: may.checked });
  }
  let watching = 0, seeing = 0, away = false;
  // Three things that are true at different times. "Sees" only after a window of ours painted a picture.
  const tell = () => {
    find("seen").hidden = !seeing;
    find("unseen").hidden = seeing || watching || looked;
    find("linked").hidden = seeing || away || !watching && !looked;
  };
  worker.onmessage = async ({ data }) => {
    if (over) return;
    if (data.live) {
      clearTimeout(slow);
      view("live");
      tell();
    }
    if (data.grab) {
      // A video that never starts must not keep the next one waiting.
      const late = new Promise(done => setTimeout(done, 3000));
      const picture = await Promise.race([grab(data.again).catch(() => null), late]) ?? null;
      if (!picture && data.again) running = null;
      worker.postMessage({ picture, n: data.grab }, picture ? [picture] : []);
    }
    if ("watching" in data) {
      ({ watching, seeing } = data);
      tell();
    }
    if ("away" in data) {
      find("away").hidden = !(away = data.away);
      if (away) watching = seeing = 0;
      tell();
    }
    if (data.looked) {
      looked = true;
      const time = new Date().toLocaleTimeString(document.documentElement.lang, { hour: "2-digit", minute: "2-digit" });
      find("looks").textContent = words.gave.replace("#", time);
      find("looks").hidden = false;
      tell();
    }
    if ("left" in data) {
      find("left").textContent = data.left === 1 ? words.one : words.many.replace("#", data.left);
      find("longer").hidden = !data.more;
      find("longer").disabled = !data.can;
      document.title = `● ${data.left} min · Zack`;
    }
    if (data.end) stop(data.end);
  };
};
page.querySelectorAll("[data-minutes]").forEach(button => button.onclick = () => show(+button.dataset.minutes));
