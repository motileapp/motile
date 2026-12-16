import { Fragment, useId, useLayoutEffect, useRef, type ReactNode } from "react"
import { lastLine, type Bot, type Chat, type ChatMessage } from "./chats"
import { cn } from "@/lib/utils"

const TONE: Record<Bot["color"], string> = {
  blue: "text-bot-blue",
  amber: "text-bot-amber",
}

const CHIP: Record<Bot["color"], string> = {
  blue: "border-bot-blue/(--opacity-color-tint-chart) bg-bot-blue/(--opacity-color-tint) text-bot-blue",
  amber:
    "border-bot-amber/(--opacity-color-tint-chart) bg-bot-amber/(--opacity-color-tint) text-bot-amber",
}

/** Each shape's eyes on the core's 24-unit grid: their left x, top and bottom. */
const SHAPES: Record<Bot["shape"], { eyes: [number, number, number] }> = {
  circle: { eyes: [14, 11.2, 14.6] },
  square: { eyes: [14, 10.8, 14.4] },
}
const EYES_APART = 3.4
const STROKE = 2

type Paint = { fill?: string; stroke?: string; strokeWidth?: number }

function Outline({ shape, ...paint }: { shape: Bot["shape"] } & Paint) {
  if (shape === "circle") return <circle cx={12} cy={12} r={10} {...paint} />
  return <rect x={2} y={2} width={20} height={20} rx={6} {...paint} />
}

/** A bot's face as the core draws it: its outline and two eyes, stroked in its colour. */
function FaceStrokes({ bot }: { bot: Bot }) {
  const [x, top, bottom] = SHAPES[bot.shape].eyes
  return (
    <g className={TONE[bot.color]}>
      <Outline shape={bot.shape} />
      <path d={`M${x} ${top}V${bottom}M${x + EYES_APART} ${top}V${bottom}`} />
    </g>
  )
}

function FaceSvg({ size, children }: { size: number; children: ReactNode }) {
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={STROKE}
      strokeLinecap="round"
      strokeLinejoin="round"
      className="shrink-0"
      aria-hidden
    >
      {children}
    </svg>
  )
}

export function Face({ bot, size }: { bot: Bot; size: number }) {
  return (
    <FaceSvg size={size}>
      <FaceStrokes bot={bot} />
    </FaceSvg>
  )
}

/** A group chat's first two members, overlapped: the first on top, clearing a ring round it in the second. */
export function GroupFaces({ bots, size }: { bots: Bot[]; size: number }) {
  const mask = useId()
  const [front, back] = bots
  const scale = 0.72
  const offset = 24 - 24 * scale
  return (
    <FaceSvg size={size}>
      <mask id={mask}>
        <rect width={24} height={24} fill="white" stroke="none" />
        <g transform={`scale(${scale})`}>
          <Outline
            shape={front.shape}
            fill="black"
            stroke="black"
            strokeWidth={STROKE * 3}
          />
        </g>
      </mask>
      {back && (
        <g mask={`url(#${mask})`}>
          <g transform={`translate(${offset} ${offset}) scale(${scale})`}>
            <FaceStrokes bot={back} />
          </g>
        </g>
      )}
      <g transform={`scale(${scale})`}>
        <FaceStrokes bot={front} />
      </g>
    </FaceSvg>
  )
}

function ChatFaces({ chat, size }: { chat: Chat; size: number }) {
  return chat.group ? (
    <GroupFaces bots={chat.members} size={size} />
  ) : (
    <Face bot={chat.members[0]} size={size} />
  )
}

/** A bot's or a group chat's row in the sidebar: its faces, its name, when it last spoke and what it said. */
export function ChatRow({
  chat,
  selected,
  onSelect,
}: {
  chat: Chat
  selected: boolean
  onSelect: () => void
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      className={cn(
        "group mx-2 my-px flex w-[calc(100%-16px)] items-center gap-2.5 rounded-md px-2 pt-[5px] pb-[7px] text-left",
        selected
          ? "bg-background-accent-larger-stronger"
          : "hover:bg-background-accent-larger"
      )}
    >
      <ChatFaces chat={chat} size={24} />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="flex h-[22px] items-center gap-1.5">
          <span
            className={cn(
              "truncate text-(length:--type-sm) font-medium group-hover:text-foreground",
              selected ? "text-foreground" : "text-muted-foreground"
            )}
          >
            {chat.name}
          </span>
          <span className="ml-auto shrink-0 text-(length:--type-xs) text-muted-stronger-foreground">
            {chat.ago}
          </span>
        </span>
        <span className="h-[18px] truncate text-(length:--type-xs) leading-[18px] text-muted-stronger-foreground">
          {lastLine(chat)}
        </span>
      </span>
    </button>
  )
}

/** The chat's faces, its name and what it is: the bot's role and server, or how many bots it has. */
export function ChatHeader({ chat }: { chat: Chat }) {
  const about = chat.group
    ? `${chat.members.length} bots`
    : `${chat.members[0].role} · ${chat.server.name}`
  return (
    <div className="flex min-w-0 items-center gap-2.5">
      <ChatFaces chat={chat} size={22} />
      <div className="min-w-0">
        <p className="truncate text-(length:--type-sm) font-semibold">
          {chat.name}
        </p>
        <p className="truncate text-(length:--type-xs) text-muted-foreground">
          {about}
        </p>
      </div>
    </div>
  )
}

/** Room left of a group chat's bubbles for its members' faces: a circle as tall as a bubble of one line and the gap after it. */
const FACE_CIRCLE = 36
const FACE_GAP = 4
/** How far over the composer a face riding it stays, as the jump to the end. */
const OVER_COMPOSER = 10

/**
 * A chat's messages as bubbles in a messenger's column of 680, set as the Mac sets them: 14 on 18
 * lines, a step of 5 between paragraphs, the ink 14 from the bubble's top and bottom, 13 in a pill of
 * one line, and 16 from its sides. In a group, a run of a bot's bubbles is headed by its name in its colour and ends by its face,
 * which rides the composer's top, as Telegram's avatars do, held beside the run.
 */
export function ChatTranscript({ chat }: { chat: Chat }) {
  return (
    <div
      className={cn(
        "mx-auto flex max-w-[756px] flex-col px-[38px] pt-6 pb-2",
        chat.group && "pl-[78px]"
      )}
    >
      {runs(chat.messages).map((run, index) => {
        const bot = run[0].from
        return (
          <div key={index} className={cn(index > 0 && "pt-2.5")}>
            <div className="relative flex flex-col gap-[3px]">
              {chat.group && bot && <RunFace bot={bot} />}
              {run.map((message, at) =>
                message.from ? (
                  <BotBubble
                    key={at}
                    message={message}
                    bot={message.from}
                    chat={chat}
                    named={chat.group && at === 0}
                  />
                ) : (
                  <div key={at} className="flex justify-end">
                    <Fitted
                      oneLine={message.oneLine === true}
                      className="group relative max-w-[min(614px,calc(100%-40px))] rounded-[18px] bg-background-secondary px-4 pt-2.5 pb-[9px] data-[lines=many]:pt-[11px] data-[lines=many]:pb-2.5"
                      stamp={
                        <Stamp
                          at={message.at}
                          className="right-4 bottom-[9px] group-data-[lines=many]:bottom-2.5"
                        />
                      }
                    >
                      <Words text={message.text} chat={chat} at={message.at} />
                    </Fitted>
                  </div>
                )
              )}
            </div>
          </div>
        )
      })}
    </div>
  )
}

/** The chat's messages in runs of one speaker's. */
function runs(messages: ChatMessage[]) {
  const all: ChatMessage[][] = []
  for (const message of messages) {
    const run = all.at(-1)
    if (run && run[0].from === message.from) run.push(message)
    else all.push([message])
  }
  return all
}

/** A bot's face in a circle outlined as its bubbles are, beside its run, at the last one's bottom or on the composer's top. */
function RunFace({ bot }: { bot: Bot }) {
  return (
    <span
      className="absolute top-0 bottom-0 flex flex-col justify-end"
      style={{ left: -(FACE_CIRCLE + FACE_GAP) }}
    >
      <span
        className="sticky flex items-center justify-center rounded-full border"
        style={{
          width: FACE_CIRCLE,
          height: FACE_CIRCLE,
          bottom: `calc(var(--composer-top, 0px) + ${OVER_COMPOSER}px)`,
        }}
      >
        <Face bot={bot} size={18} />
      </span>
    </span>
  )
}

function BotBubble({
  message,
  bot,
  chat,
  named,
}: {
  message: ChatMessage
  bot: Bot
  chat: Chat
  named: boolean
}) {
  return (
    <div className="relative flex">
      <Fitted
        className={cn(
          "group relative max-w-[80%] rounded-[18px] border px-[15px] pt-[9px] pb-2 data-[lines=many]:pt-2.5 data-[lines=many]:pb-[9px]",
          named && "data-[lines=many]:pt-[11px]"
        )}
        oneLine={!named && message.oneLine === true}
        stamp={
          <Stamp
            at={message.at}
            className="right-[15px] bottom-2 group-data-[lines=many]:bottom-[9px]"
          />
        }
        heading={
          named && (
            <p
              className={cn(
                "mb-[5px] truncate text-(length:--type-sm) leading-4 font-semibold",
                TONE[bot.color]
              )}
            >
              {bot.name}
            </p>
          )
        }
      >
        <Words text={message.text} chat={chat} at={message.at} />
      </Fitted>
    </div>
  )
}

/**
 * A bubble as wide as its widest line rather than the room it wraps in, as the Mac fits its
 * bubbles: the text is measured once laid out, and the bubble takes its width.
 */
function Fitted({
  className,
  heading,
  stamp,
  oneLine,
  children,
}: {
  className: string
  heading?: ReactNode
  stamp?: ReactNode
  /** A bubble of one line is a pill, with a little less room above and below. */
  oneLine: boolean
  children: ReactNode
}) {
  const text = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const box = text.current
    if (!box) return
    box.style.width = ""
    const scale =
      parseFloat(getComputedStyle(box).getPropertyValue("--demo-scale")) || 1
    const rects = textRects(box)
    if (rects.length === 0) return
    const left = Math.min(...rects.map((rect) => rect.left))
    const right = Math.max(...rects.map((rect) => rect.right))
    box.style.width = `${Math.ceil((right - left) / scale)}px`
  })
  return (
    <div
      data-lines={oneLine ? "one" : "many"}
      className={cn("min-w-0", className)}
    >
      {heading}
      <div ref={text} className="max-w-full">
        {children}
      </div>
      {stamp}
    </div>
  )
}

function textRects(box: Element) {
  const range = document.createRange()
  range.selectNodeContents(box)
  return [...range.getClientRects()].filter((rect) => rect.width > 0)
}

/** When a message was sent, at its bubble's bottom end on its last line's baseline. */
function Stamp({ at, className }: { at: string; className: string }) {
  return (
    <span
      className={cn(
        "absolute text-(length:--type-md) leading-[18px] whitespace-nowrap",
        className
      )}
    >
      <span className="text-(length:--type-xs) text-muted-stronger-foreground">
        {at}
      </span>
    </span>
  )
}

/**
 * A message's words: a newline breaks the line, blank lines start a paragraph a step below, and a
 * member's @name is a chip with its face. Room as wide as the time it was sent, `at`, ends the last
 * line, so that the time at the bubble's bottom end stands on that line where it has room, or
 * else on a line of its own.
 */
function Words({ text, chat, at }: { text: string; chat: Chat; at: string }) {
  const paragraphs = text.split(/\n\s*\n/)
  return (
    <>
      {paragraphs.map((paragraph, index) => (
        <p
          key={index}
          className="text-(length:--type-md) leading-[18px] text-foreground not-last:mb-[5px]"
        >
          {paragraph.split("\n").map((line, row) => (
            <Fragment key={row}>
              {row > 0 && <br />}
              <Mentions line={line} chat={chat} />
            </Fragment>
          ))}
          {index === paragraphs.length - 1 && (
            <span
              aria-hidden
              className="invisible inline-block pl-2.5 text-(length:--type-xs) leading-none whitespace-nowrap"
            >
              {at}
            </span>
          )}
        </p>
      ))}
    </>
  )
}

function Mentions({ line, chat }: { line: string; chat: Chat }) {
  return line.split(/(@\w+)/).map((piece, index) => {
    const bot = chat.members.find((member) => `@${member.name}` === piece)
    if (!bot) return piece
    return (
      <span
        key={index}
        className={cn(
          "mx-px -my-px inline-flex h-5 items-center gap-1 rounded-xs border pr-[5px] pl-0.5 align-middle text-(length:--type-sm) font-medium",
          CHIP[bot.color]
        )}
      >
        <Face bot={bot} size={14} />
        {bot.name}
      </span>
    )
  })
}
