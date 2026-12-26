// The call's chat (row k-call-chat-files, part 1), its logic shared by the renderer and the unit tests: the chat as the
// server answers it, a refusal made into the words shown, and a message's author made into how the call shows them.
// No I/O here. The server decides who reads and who writes (the people in the call, during it; staff who may watch
// read only); the page only shows what it answered.

/** How often the chat is read again while it is open, whatever the call says: the server tells the call of each new
 * message (`noticeOf`) and the chat is read then; this slower read only catches a notice the call missed (a lost line,
 * the provider unreachable) and a chat turned on or off. */
export const CHAT_SAFETY_READ_MS = 15000;

/** Whether a message on the call's `chat` topic tells of a new message (`{"t":"message","id":..}`, never the text: the
 * chat is read to see it). Anything else is not a notice. */
export function noticeOf(bytes: Uint8Array | string): boolean {
  let m: unknown;
  try {
    m = JSON.parse(typeof bytes === 'string' ? bytes : new TextDecoder().decode(bytes));
  } catch {
    return false;
  }
  return !!m && typeof m === 'object' && (m as Record<string, unknown>).t === 'message' && typeof (m as Record<string, unknown>).id === 'string';
}

export type Message = { id: string; by: string; body: string; sentAt: string };
export type Chat = {
  /** Oldest first, as the server answers them. */
  messages: Message[];
  /** Whether this person may write (a person in the call, during it); a watcher reads only. */
  mayWrite: boolean;
  /** The longest message the server takes now (the agency's `video.chat.max_chars`). */
  maxChars: number;
};

/** A message as the server keeps it, or null: every field a string. */
export function messageOf(v: unknown): Message | null {
  if (!v || typeof v !== 'object') return null;
  const { id, by, body, sent_at } = v as Record<string, unknown>;
  if (typeof id !== 'string' || typeof by !== 'string' || typeof body !== 'string' || typeof sent_at !== 'string') return null;
  return { id, by, body, sentAt: sent_at };
}

/** The chat of a read, or null when it is not one: a message that is not one is left out. */
export function chatOf(body: unknown): Chat | null {
  if (!body || typeof body !== 'object') return null;
  const b = body as Record<string, unknown>;
  if (!Array.isArray(b.messages) || !Number.isInteger(b.max_chars) || (b.max_chars as number) < 1) return null;
  return {
    messages: b.messages.map(messageOf).filter((m): m is Message => m !== null),
    mayWrite: b.may_write === true,
    maxChars: b.max_chars as number,
  };
}

/** The chat with a message just sent added (the send's answer), unless a read already brought it. */
export function withSent(chat: Chat, m: Message): Chat {
  return chat.messages.some((x) => x.id === m.id) ? chat : { ...chat, messages: [...chat.messages, m] };
}

/** The words for a refused send, as a string key and its English text: empty, too long (with the server's limit), or
 * not sent (anything else: the call is over, the line is lost). */
export function refusalOf(errors: readonly { code: string; params?: Record<string, string> }[]): {
  key: string;
  text: string;
  max?: string;
} {
  const e = errors[0];
  if (e?.code === 'call.chat_empty') return { key: 'video.chat.empty', text: 'Write something first.' };
  if (e?.code === 'call.chat_too_long')
    return { key: 'video.chat.too_long', text: 'This message is too long: {max} characters at most.', max: e.params?.max };
  return { key: 'video.chat.failed', text: 'The message could not be sent.' };
}

/** How the call shows a message's author: "You" for one's own, the call's label for a person in it, and otherwise
 * someone no longer in the call (the chat never names anyone: the call does not either). */
export function authorOf(
  by: string,
  me: string | null,
  people: readonly { id: string; label: string }[],
): { key: string; text: string; label?: string } {
  if (me !== null && by === me) return { key: 'video.chat.you', text: 'You' };
  const p = people.find((x) => x.id === by);
  if (p) return { key: '', text: p.label, label: p.label };
  return { key: 'video.chat.someone', text: 'Someone no longer in the call' };
}
