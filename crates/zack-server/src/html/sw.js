// Shows a message on browsers that cannot do it by themselves. It keeps no pages and never
// stands between the browser and the server.
addEventListener("install", () => skipWaiting());
addEventListener("push", event => {
  const { title, body, tag, navigate } = event.data.json().notification;
  event.waitUntil(registration.showNotification(title, { body, tag, renotify: true, icon: "/icon-192.png", data: navigate }));
});
addEventListener("notificationclick", event => {
  event.notification.close();
  const to = new URL(event.notification.data, location.origin);
  event.waitUntil(clients.openWindow(to.origin === location.origin ? to.href : "/"));
});
