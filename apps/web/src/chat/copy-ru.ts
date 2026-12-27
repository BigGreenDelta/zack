/** The Russian words of the messages drawer (`RelayDrawer.tsx`). */
export const russianCopy = {
  title: "Сообщения",
  close: "Закрыть сообщения",
  empty: "Сообщений пока нет. Напиши первое.",
  placeholder: (to: string) => `Сообщение для ${to}`,
  send: "Отправить",
  sending: "отправляется",
  listening: "на связи",
  failed: "Не отправлено. Проверь соединение.",
  loadFailed: "Сообщения не загрузились.",
  retry: "Повторить",
  private: "Это видите только вы двое.",
} as const;
