/**
 * The Telegram bot starts the text of a spoken message with one line that tells
 * the agent how it became text. A title or a short preview leaves it out.
 */
const note =
  /^\[Voice message[^\n]{0,300}?Words can be misheard\.\][ \t]*(?:\r?\n)+/;

export const withoutVoiceNote = (text: string) => text.replace(note, "");
