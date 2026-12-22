import {
  FolderPlusIcon,
  GitCommitHorizontalIcon,
  Maximize2Icon,
  Minimize2Icon,
  PanelLeftIcon,
  PanelRightIcon,
  SlidersHorizontalIcon,
  SquarePenIcon,
  type LucideIcon,
} from "lucide-react"
import { useEffect, useRef, useState, type RefObject } from "react"
import { ChatHeader, ChatTranscript } from "./chat"
import { chats as startingChats, type Chat, type ChatMessage } from "./chats"
import { Composer } from "./composer"
import { DiffPanel } from "./diff-panel"
import { Glow } from "./glow"
import { MenuChevron, ProjectIcon, TrafficLights } from "./icons"
import { Sidebar } from "./sidebar"
import { ThreadCardLayer, useThreadPeek } from "./thread-card"
import { threads as startingThreads, type Item, type Thread } from "./threads"
import { Transcript } from "./transcript"
import { cn } from "@/lib/utils"

type Panel = "closed" | "open" | "maximized"

const COMPOSER_ROOM = "px-6 pt-12 pb-4"

/** The Mac app's window, with made-up threads that can be opened, answered and written in. */
export function Demo() {
  const [threads, setThreads] = useState(startingThreads)
  const [chats, setChats] = useState(startingChats)
  const [selectedId, setSelectedId] = useState(startingThreads[0].id)
  const [panel, setPanel] = useState<Panel>("closed")
  const [sidebarShown, setSidebarShown] = useState(true)
  const demoWindow = useRef<HTMLDivElement>(null)
  const { peek, point } = useThreadPeek(demoWindow)
  const rows = useRef<HTMLDivElement>(null)
  const composerRoom = useRef<HTMLDivElement>(null)
  useComposerTop(rows, composerRoom)
  const seconds = useSeconds()

  const thread = threads.find((one) => one.id === selectedId) ?? threads[0]
  const chat = chats.find((one) => one.id === selectedId)
  const say = (id: string, message: ChatMessage) =>
    setChats((all) =>
      all.map((one) =>
        one.id === id
          ? { ...one, ago: "now", messages: [...one.messages, message] }
          : one
      )
    )
  const elapsed = (since: number) => formatElapsed(since + seconds)
  const update = (id: string, change: (thread: Thread) => Partial<Thread>) =>
    setThreads((all) =>
      all.map((one) => (one.id === id ? { ...one, ...change(one) } : one))
    )
  const finish = (id: string, items: Item[]) =>
    update(id, (one) => ({
      items: [...one.items, ...items],
      status: { kind: "idle", ago: "now" },
    }))

  const send = (text: string) => {
    if (chat) {
      const bot = chat.members[0]
      say(chat.id, { text, at: clock() })
      setTimeout(() => {
        const reply =
          "this is a demo, so nothing ran. On your own server, I'd be on it now."
        say(chat.id, {
          from: bot,
          text: chat.group
            ? `${bot.name} here: ${reply}`
            : reply[0].toUpperCase() + reply.slice(1),
          at: clock(),
        })
      }, 1400)
      return
    }
    const id = thread.id
    update(id, (one) => ({
      items: [...one.items, { kind: "user", text }],
      status: { kind: "working", since: -seconds },
    }))
    setTimeout(() => {
      const agent = {
        claude: "Claude Code",
        codex: "Codex",
        antigravity: "Antigravity",
        opencode: "OpenCode",
      }[thread.agent]
      finish(id, [
        {
          kind: "text",
          text: `This is a demo, so nothing ran. On your own server, ${agent} would be on it now, and the thread would keep going with the window closed.`,
        },
        { kind: "end", worked: "Worked for 2s" },
      ])
    }, 2400)
  }

  const answer = (allow: boolean) => {
    if (!thread.approval) return
    finish(thread.id, allow ? thread.approval.allowed : thread.approval.denied)
  }

  const togglePanel = () => setPanel(panel === "closed" ? "open" : "closed")

  return (
    <div className="@container relative isolate w-full">
      <Glow />
      <div className="h-[calc(760px*var(--demo-scale))] [--demo-scale:var(--demo-fit,min(1,tan(atan2(100cqw,1200px))))]">
        <div
          ref={demoWindow}
          className="relative flex h-[760px] w-[1200px] origin-top-left scale-(--demo-scale) overflow-hidden rounded-xl bg-background text-(length:--type-sm) text-foreground ring-1 ring-border select-none"
        >
          <div className="absolute top-5 left-5 z-20">
            <TrafficLights />
          </div>
          <div className="absolute top-2.5 left-[74px] z-20 flex">
            <WindowButton
              icon={PanelLeftIcon}
              label="Show or hide the sidebar"
              onClick={() => setSidebarShown(!sidebarShown)}
            />
          </div>
          <div className="absolute top-2.5 right-2.5 z-20 flex">
            {panel !== "closed" && (
              <WindowButton
                icon={panel === "maximized" ? Minimize2Icon : Maximize2Icon}
                label="Maximize or restore the right panel"
                onClick={() =>
                  setPanel(panel === "maximized" ? "open" : "maximized")
                }
              />
            )}
            <WindowButton
              icon={PanelRightIcon}
              label="Show or hide the right panel"
              onClick={togglePanel}
            />
          </div>

          {sidebarShown && (
            <aside className="flex w-[268px] shrink-0 flex-col border-r">
              <div className="h-[52px] shrink-0" />
              <div className="min-h-0 flex-1">
                <Sidebar
                  actions={<ProjectButtons />}
                  threads={threads}
                  chats={chats}
                  selectedId={chat?.id ?? thread.id}
                  elapsed={elapsed}
                  onSelect={setSelectedId}
                  onPoint={point}
                />
              </div>
            </aside>
          )}

          <main
            className={cn(
              "flex min-w-0 flex-1 flex-col",
              panel === "maximized" && "hidden"
            )}
          >
            <div
              className={cn(
                "flex h-[52px] shrink-0 items-center gap-2",
                sidebarShown ? "pl-4" : "pl-[116px]",
                panel === "closed" ? "pr-[54px]" : "pr-2"
              )}
            >
              {chat ? (
                <>
                  <ChatHeader chat={chat} />
                  <SettingsButton chat={chat} />
                </>
              ) : (
                <div className="min-w-0">
                  <p className="flex items-center gap-1 text-(length:--type-xs) text-muted-foreground">
                    <ProjectIcon project={thread.project} size={14} />
                    <span>
                      {thread.project.name}{" "}
                      <span className="text-muted-stronger-foreground">·</span>{" "}
                      {thread.branch}
                    </span>
                  </p>
                  <p className="truncate text-(length:--type-sm) font-semibold">
                    {thread.title}
                  </p>
                </div>
              )}
              {!chat && thread.diff && <GitButton />}
            </div>
            <div className="relative min-h-0 flex-1">
              <div
                ref={rows}
                className="absolute inset-0 flex flex-col-reverse overflow-y-auto"
              >
                <div className="mb-auto">
                  {chat ? (
                    <ChatTranscript key={chat.id} chat={chat} />
                  ) : (
                    <Transcript
                      key={thread.id}
                      thread={thread}
                      elapsed={elapsed}
                      onOpenDiff={() => setPanel("open")}
                    />
                  )}
                  <div
                    aria-hidden
                    inert
                    className={cn(COMPOSER_ROOM, "invisible")}
                  >
                    <Composer
                      thread={thread}
                      chat={chat}
                      elapsed={elapsed}
                      onSend={ignore}
                      onAnswer={ignore}
                      onStop={ignore}
                    />
                  </div>
                </div>
              </div>
              <div
                ref={composerRoom}
                className={cn(
                  COMPOSER_ROOM,
                  "pointer-events-none absolute inset-x-0 bottom-0 z-10 *:pointer-events-auto"
                )}
              >
                <TranscriptFade />
                <Composer
                  key={chat?.id ?? thread.id}
                  thread={thread}
                  chat={chat}
                  elapsed={elapsed}
                  onSend={send}
                  onAnswer={answer}
                  onStop={() =>
                    update(thread.id, () => ({
                      status: { kind: "idle", ago: "now" },
                    }))
                  }
                />
              </div>
            </div>
          </main>

          {panel !== "closed" && (
            <section
              className={cn(
                "flex min-w-0 flex-col",
                panel === "maximized" ? "flex-1" : "w-[440px] shrink-0 border-l"
              )}
            >
              <DiffPanel
                key={thread.id}
                diff={thread.diff}
                pastWindowButtons={panel === "maximized" && !sidebarShown}
                onClose={() => setPanel("closed")}
              />
            </section>
          )}
          <ThreadCardLayer peek={peek} />
        </div>
      </div>
    </div>
  )
}

function ProjectButtons() {
  return (
    <>
      <WindowButton icon={FolderPlusIcon} label="Add a project" inline />
      <WindowButton icon={SquarePenIcon} label="New thread" inline />
    </>
  )
}

function WindowButton({
  icon: Icon,
  label,
  inline = false,
  onClick,
}: {
  icon: LucideIcon
  label: string
  inline?: boolean
  onClick?: () => void
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={label}
      title={label}
      className={cn(
        "flex size-8 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-background-accent hover:text-foreground",
        !inline && "m-0.5"
      )}
    >
      <Icon className="size-4" />
    </button>
  )
}

/** A chat's settings, at the end of its header. */
function SettingsButton({ chat }: { chat: Chat }) {
  const label = chat.group
    ? "The group chat's settings"
    : `${chat.members[0].name}'s settings`
  return (
    <span className="ml-auto">
      <WindowButton icon={SlidersHorizontalIcon} label={label} />
    </span>
  )
}

function GitButton() {
  return (
    <span className="mx-1.5 ml-auto flex h-8 shrink-0 items-center overflow-hidden rounded-md border border-border text-(length:--type-xs) font-medium">
      <span className="flex h-full items-center gap-1.5 pr-[11px] pl-[9px] hover:bg-background-accent">
        <GitCommitHorizontalIcon className="size-3.5" />
        Commit
      </span>
      <span className="flex h-full items-center justify-center border-l border-border px-[11px] hover:bg-background-accent">
        <MenuChevron className="text-foreground" />
      </span>
    </span>
  )
}

function ignore() {}

/** Fades the transcript out from the room above the composer down to the composer's middle, as in the Mac app. */
function TranscriptFade() {
  return (
    <div className="pointer-events-none! absolute inset-0 -z-10 bg-[linear-gradient(to_bottom,transparent,var(--background)_calc(50%+16px))]" />
  )
}

/**
 * Keeps `--composer-top` on the rows at how far the composer's top is from their bottom, which a
 * group chat's faces ride.
 */
function useComposerTop(
  rows: RefObject<HTMLDivElement | null>,
  room: RefObject<HTMLDivElement | null>
) {
  useEffect(() => {
    const scroller = rows.current
    const box = room.current
    if (!scroller || !box) return
    const observer = new ResizeObserver(() => {
      const composer = box.lastElementChild as HTMLElement | null
      const top = box.offsetHeight - (composer?.offsetTop ?? 0)
      scroller.style.setProperty("--composer-top", `${top}px`)
    })
    observer.observe(box)
    return () => observer.disconnect()
  }, [rows, room])
}

/** Seconds since the page opened, so the timers of working threads count up. */
function useSeconds() {
  const [seconds, setSeconds] = useState(0)
  useEffect(() => {
    const timer = setInterval(() => setSeconds((value) => value + 1), 1000)
    return () => clearInterval(timer)
  }, [])
  return seconds
}

function formatElapsed(seconds: number) {
  if (seconds < 60) return `${seconds}s`
  const twoDigits = (value: number) => String(value).padStart(2, "0")
  if (seconds < 3600)
    return `${Math.floor(seconds / 60)}m ${twoDigits(seconds % 60)}s`
  return `${Math.floor(seconds / 3600)}h ${twoDigits(Math.floor((seconds % 3600) / 60))}m`
}

/** The time of day, as a chat's bubble says when its message was sent. */
function clock() {
  return new Date().toLocaleTimeString([], {
    hour: "numeric",
    minute: "2-digit",
  })
}
