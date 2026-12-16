import { servers, type Server } from "./threads"

/** A bot's face: one of the core's shapes (`crates/core/src/bots/face.rs`) in one of the bot colours. */
export type Bot = {
  name: string
  shape: "circle" | "square"
  color: "blue" | "amber"
  /** What it is for, under its name in its chat's header. */
  role: string
}

/** A message in a chat: the user's, or a bot's. */
/** A message and when it was sent, as its bubble shows it. */
/** `oneLine` marks a message that fits one line of its bubble, which is then a pill. */
export type ChatMessage = {
  from?: Bot
  text: string
  at: string
  oneLine?: boolean
}

/** A bot's chat with the user, or a group chat of a server's bots. */
export type Chat = {
  id: string
  name: string
  members: Bot[]
  group: boolean
  server: Server
  model: string
  ago: string
  messages: ChatMessage[]
}

const scout: Bot = {
  name: "Scout",
  shape: "circle",
  color: "blue",
  role: "Watching the deploys",
}
const ledger: Bot = {
  name: "Ledger",
  shape: "square",
  color: "amber",
  role: "Keeping an eye on the invoices",
}

export const chats: Chat[] = [
  {
    id: "scout-ledger",
    name: "Scout & Ledger",
    members: [scout, ledger],
    group: true,
    server: servers[0],
    model: "Opus 5.5 · Default",
    ago: "5m",
    messages: [
      { text: "Morning both, how do things look?", at: "9:12", oneLine: true },
      {
        from: scout,
        text: "Scout here: the deploys from this morning all went out fine, but the second one built twice as slowly as usual, so I'll keep an eye on its cache.",
        at: "9:13",
      },
      {
        from: ledger,
        text: "Ledger here: no new invoices since yesterday. The two from Friday are paid.",
        at: "9:13",
      },
      {
        text: "@Scout check the cache before the release and hand over",
        at: "9:20",
      },
      {
        from: scout,
        text: "Scout here: the cache was cold after a runner restarted. It's warm again, and the release built in the usual time.\n\nLedger, over to you.",
        at: "9:21",
      },
      { from: ledger, text: "Ledger here: all good on my side.", at: "9:22" },
    ],
  },
  {
    id: "scout",
    name: "Scout",
    members: [scout],
    group: false,
    server: servers[0],
    model: "Opus 5.5 · Default",
    ago: "12m",
    messages: [
      {
        text: "Check the deploys every morning at 9",
        at: "8:54",
        oneLine: true,
      },
      {
        from: scout,
        text: "Got it. I'll look over the deploys every morning at 9 and only tell you when one needs you.",
        at: "8:54",
      },
      {
        text: "Two things to check before the release:\nthe cache of the second deploy, and its logs.\n\nThen tell me whether the release can go out today.",
        at: "9:05",
      },
      {
        from: scout,
        text: "The second deploy's cache was cold, and its logs show nothing else.\n\nThe release can go out today.",
        at: "9:06",
      },
    ],
  },
]

/** What the chat said last, as its row in the sidebar shows it: who said it in a group. */
export function lastLine(chat: Chat) {
  const last = chat.messages.at(-1)
  if (!last) return chat.group ? "Group chat" : ""
  const line = last.text.split(/\s+/).join(" ")
  if (!last.from) return `You: ${line}`
  return chat.group ? `${last.from.name}: ${line}` : line
}
