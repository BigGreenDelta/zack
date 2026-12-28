// Shows a message. It keeps no pages and never stands between the browser and the server.
addEventListener("install", () => skipWaiting());
addEventListener("push", event => {
  const { title, body, navigate } = event.data.json().notification;
  event.waitUntil(registration.showNotification(title, { body, tag: "inbox", renotify: true, icon: "/icon-192.png", data: navigate }));
});
addEventListener("notificationclick", event => {
  event.notification.close();
  event.waitUntil(clients.openWindow(event.notification.data));
});
