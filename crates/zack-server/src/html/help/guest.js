// The page of the person who shows their screen. The words stand in the page, in their language.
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
  const [track] = stream.getVideoTracks(), worker = new Worker("/help/show.js");
  track.contentHint = "detail";
  const start = { code: words.code, minutes, agents: !!find("agents")?.checked, url: words.socket };
  let video;
  const grab = async () => {
    if (!video) {
      video = document.createElement("video");
      video.muted = true;
      video.srcObject = stream;
      await video.play();
    }
    return createImageBitmap(video);
  };
  if (window.MediaStreamTrackProcessor) start.frames = new MediaStreamTrackProcessor({ track, maxBufferSize: 1 }).readable;
  worker.postMessage(start, start.frames ? [start.frames] : []);
  const end = () => worker.postMessage({ end: true });
  track.onended = end;
  find("end").onclick = end;
  find("longer").onclick = () => worker.postMessage({ longer: true });
  const may = find("still");
  if (may) {
    may.checked = start.agents;
    may.onchange = () => worker.postMessage({ agents: may.checked });
  }
  worker.onmessage = async ({ data }) => {
    if (data.live) view("live");
    if (data.grab) {
      const picture = await grab().catch(() => null);
      worker.postMessage({ picture }, picture ? [picture] : []);
    }
    if ("watching" in data) {
      find("seen").hidden = !data.watching;
      find("unseen").hidden = !!data.watching;
    }
    if ("away" in data) {
      find("away").hidden = !data.away;
      if (data.away) find("looks").hidden = true;
    }
    if (data.looked) {
      find("looks").hidden = false;
      clearTimeout(show.looks);
      show.looks = setTimeout(() => find("looks").hidden = true, 5000);
    }
    if ("left" in data) {
      find("left").textContent = data.left === 1 ? words.one : words.many.replace("#", data.left);
      find("longer").hidden = !data.more;
      document.title = `● ${data.left} min · Zack`;
    }
    if (data.end) {
      stream.getTracks().forEach(track => track.stop());
      worker.terminate();
      document.title = "Zack";
      view(data.end === "gone" ? "gone" : "ended");
      page.querySelectorAll("[data-by]").forEach(part => part.hidden = part.dataset.by !== data.end);
    }
  };
};
page.querySelectorAll("[data-minutes]").forEach(button => button.onclick = () => show(+button.dataset.minutes));
