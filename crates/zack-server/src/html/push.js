// Only the browser can ask for notifications, and only in answer to a tap.
const form = document.querySelector("[data-push]"), note = document.getElementById("why");
const say = (why, button) => { note.textContent = why; note.hidden = !why; form.hidden = !button; };
const HOME = "First add Zack to the Home Screen: tap Share, then Add to Home Screen. Open it from there.";
const start = () => {
  if (!("Notification" in window)) say(navigator.standalone === false ? HOME : "This browser cannot do it.");
  else if (Notification.permission === "denied") say("Blocked. Allow notifications for Zack in the settings of this device.");
  else say("", true);
};
start();
form.addEventListener("submit", async event => {
  event.preventDefault();
  try {
    if (await Notification.requestPermission() !== "granted") return start();
    await navigator.serviceWorker.register("/sw.js");
    const { pushManager } = await navigator.serviceWorker.ready;
    // An older subscription may belong to another key.
    await (await pushManager.getSubscription())?.unsubscribe();
    const key = atob(form.dataset.push.replace(/-/g, "+").replace(/_/g, "/"));
    const { endpoint, keys } = (await pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: Uint8Array.from(key, c => c.charCodeAt(0)),
    })).toJSON();
    form.elements.endpoint.value = endpoint;
    form.elements.key.value = keys.p256dh;
    form.elements.secret.value = keys.auth;
    form.submit();
  } catch {
    say("That did not work. Try again.", true);
  }
});
