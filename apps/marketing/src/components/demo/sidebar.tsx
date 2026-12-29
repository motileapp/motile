import {
  AlarmClockIcon,
  ArrowDownIcon,
  ArrowUpIcon,
  BotIcon,
  ChartColumnIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  CircleDashedIcon,
  CircleDotDashedIcon,
  EyeIcon,
  GitBranchIcon,
  GitPullRequestIcon,
  LoaderIcon,
  RefreshCwIcon,
  SearchIcon,
  SettingsIcon,
  ShieldIcon,
  type LucideIcon,
} from "lucide-react"
import { useEffect, useRef, useState, type ReactNode } from "react"
import { ChatRow } from "./chat"
import type { Chat } from "./chats"
import { AgentIcon, ProjectIcon, ServerMark } from "./icons"
import { ServerStatsCard } from "./server-stats"
import {
  archivedThreads,
  servers,
  shortName,
  snoozedThreads,
  type Server,
  type ShelvedThread,
  type Thread,
} from "./threads"
import { cn } from "@/lib/utils"

const serversPaths = new Set(servers.map((server) => server.path))
const serversReach = `${serversPaths.size > 1 ? "Mixed" : servers[0].path} · ${Math.max(...servers.map((server) => server.ms))} ms`

export function Sidebar({
  actions,
  threads,
  chats,
  selectedId,
  elapsed,
  onSelect,
  onPoint,
}: {
  actions: ReactNode
  threads: Thread[]
  /** The bots' chats and group chats, listed above the threads, each under a line while both are there. */
  chats: Chat[]
  selectedId: string
  elapsed: (since: number) => string
  onSelect: (id: string) => void
  /** The pointer is on a thread's row, or on none. */
  onPoint: (thread: Thread | ShelvedThread | null, row?: HTMLElement) => void
}) {
  const [search, setSearch] = useState("")
  const [botsOpen, setBotsOpen] = useState(true)
  const [threadsOpen, setThreadsOpen] = useState(true)
  const [workingOpen, setWorkingOpen] = useState(true)
  const [snoozedOpen, setSnoozedOpen] = useState(false)
  const [archivedOpen, setArchivedOpen] = useState(false)
  const [serversOpen, setServersOpen] = useState(false)
  const [found, setFound] = useState<Found[]>([])
  const [searching, setSearching] = useState(false)
  const [highlighted, setHighlighted] = useState(0)
  /** The shelved thread opened from the search, which its shelf shows. */
  const [revealed, setRevealed] = useState<string | null>(null)
  const list = useRef<HTMLDivElement>(null)
  const [jumps, setJumps] = useState({ top: false, bottom: false })
  /** The newest rows are at the top, so this is the transcript's turned over: the way to the top shows once
   * the list is a screen down, and the way to the bottom once it is three screens down, until the last screen. */
  const measure = () => {
    const view = list.current
    if (!view) return
    const screen = view.clientHeight
    const above = view.scrollTop
    const below = view.scrollHeight - above - screen
    const top = screen > 0 && above >= screen
    const bottom = screen > 0 && above >= screen * 3 && below >= screen
    if (top !== jumps.top || bottom !== jumps.bottom) setJumps({ top, bottom })
  }
  const jump = (toBottom: boolean) => {
    const view = list.current
    if (view) view.scrollTop = toBottom ? view.scrollHeight : 0
  }
  const query = normalized(search)
  const results = searchResults(threads, query, found)
  const active = threads.filter((thread) => !isWorking(thread))
  const working = threads.filter(isWorking)
  /** The bots and the threads each sit under a line only while both are there. */
  const shelves = chats.length > 0 && active.length > 0
  const threadRows = active.map((thread) => (
    <ThreadRow
      key={thread.id}
      thread={thread}
      selected={thread.id === selectedId}
      elapsed={elapsed}
      onSelect={() => {
        onPoint(null)
        setRevealed(null)
        onSelect(thread.id)
      }}
      onPoint={onPoint}
    />
  ))

  // What was found for the search before stays while it fits, until the messages are searched.
  const changeSearch = (text: string) => {
    setSearch(text)
    const next = normalized(text)
    if (next === query) return
    setHighlighted(0)
    setFound((found) =>
      searchable(next)
        ? found.filter((one) => hasWords(one.excerpt, next))
        : []
    )
    setSearching(searchable(next))
  }

  // As the server would: a moment after the search stops changing, the messages are searched.
  useEffect(() => {
    if (!searchable(query)) return
    const timer = setTimeout(() => {
      setFound(searchMessages(threads, query))
      setSearching(false)
    }, 450)
    return () => clearTimeout(timer)
  }, [query, threads])

  const open = (result: Result) => {
    onPoint(null)
    if (result.kind === "active") onSelect(result.thread.id)
    if (result.kind === "snoozed") setSnoozedOpen(true)
    if (result.kind === "archived") setArchivedOpen(true)
    setRevealed(result.kind === "active" ? null : result.thread.title)
    changeSearch("")
  }

  return (
    <div className="flex h-full flex-col">
      <div className="mx-2 mt-0.5 mb-1.5 flex shrink-0 gap-2">
        <label className="flex h-8 min-w-0 flex-1 items-center gap-1.5 rounded-md bg-input px-[9px]">
          <SearchIcon className="size-3 text-muted-stronger-foreground" />
          <input
            value={search}
            onChange={(event) => changeSearch(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") changeSearch("")
              if (results.length === 0) return
              const step = { ArrowDown: 1, ArrowUp: -1 }[event.key]
              if (step) {
                event.preventDefault()
                setHighlighted(
                  (highlighted + step + results.length) % results.length
                )
              }
              if (event.key === "Enter") open(results[highlighted])
            }}
            placeholder="Search"
            className="w-full bg-transparent text-(length:--type-xs) outline-none placeholder:text-muted-stronger-foreground pointer-coarse:text-(length:--type-lg)"
          />
        </label>
        <div className="flex">{actions}</div>
      </div>
      <div className="relative flex min-h-0 flex-1 flex-col">
      <div
        ref={list}
        className="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[3px]"
        onScroll={() => {
          onPoint(null)
          measure()
        }}
      >
        {query &&
          results.map((result, index) => (
            <ResultRow
              key={result.thread.title}
              result={result}
              query={query}
              highlighted={index === highlighted}
              elapsed={elapsed}
              onOpen={() => open(result)}
              onPoint={(row) => {
                setHighlighted(index)
                onPoint(row ? result.thread : null, row)
              }}
            />
          ))}
        {query && (results.length === 0 || searching) && (
          <p className="flex items-center gap-1.5 px-4 py-[7px] text-(length:--type-xs) text-muted-stronger-foreground">
            {searching && <LoaderIcon className="size-3 animate-spin" />}
            {searching ? "Searching messages" : "No threads found"}
          </p>
        )}
        {!query && shelves && (
          <>
            <Section
              title="Bots"
              count={chats.length}
              open={botsOpen}
              onToggle={() => setBotsOpen(!botsOpen)}
            >
              {chats.map((chat) => (
                <ChatRow
                  key={chat.id}
                  chat={chat}
                  selected={chat.id === selectedId}
                  onSelect={() => {
                    setRevealed(null)
                    onSelect(chat.id)
                  }}
                />
              ))}
            </Section>
            <Section
              title="Threads"
              count={active.length}
              open={threadsOpen}
              onToggle={() => setThreadsOpen(!threadsOpen)}
            >
              {threadRows}
            </Section>
          </>
        )}
        {!query && !shelves && (
          <>
            {chats.map((chat) => (
              <ChatRow
                key={chat.id}
                chat={chat}
                selected={chat.id === selectedId}
                onSelect={() => {
                  setRevealed(null)
                  onSelect(chat.id)
                }}
              />
            ))}
            {threadRows}
          </>
        )}
        {!query && (working.length > 0 || snoozedThreads.length > 0 || archivedThreads.length > 0) && (
          <>
          <div className="min-h-[11px] flex-1" />
          <div className="pt-px pb-0.5">
          {!query && working.length > 0 && (
            <Section
              title="Working"
              count={working.length}
              open={workingOpen}
              onToggle={() => setWorkingOpen(!workingOpen)}
            >
              {working.map((thread) => (
                <SlimRow
                  key={thread.id}
                  thread={thread}
                  lit={thread.id === selectedId}
                  working
                  onSelect={() => {
                    onPoint(null)
                    setRevealed(null)
                    onSelect(thread.id)
                  }}
                  onPoint={onPoint}
                >
                  <ThreadStatus thread={thread} elapsed={elapsed} />
                </SlimRow>
              ))}
            </Section>
          )}
          {!query && (
            <Section
              title="Snoozed"
              count={snoozedThreads.length}
              open={snoozedOpen}
              onToggle={() => setSnoozedOpen(!snoozedOpen)}
            >
              {snoozedThreads.map((thread) => (
                <SlimRow
                  key={thread.title}
                  thread={thread}
                  lit={thread.title === revealed}
                  onPoint={onPoint}
                >
                  <span className="flex items-center gap-[3px]">
                    <AlarmClockIcon className="size-3.5" />
                    {thread.ago}
                  </span>
                </SlimRow>
              ))}
            </Section>
          )}
          {!query && (
            <Section
              title="Archived"
              count={archivedThreads.length}
              open={archivedOpen}
              onToggle={() => setArchivedOpen(!archivedOpen)}
            >
              {archivedThreads.map((thread) => (
                <SlimRow
                  key={thread.title}
                  thread={thread}
                  lit={thread.title === revealed}
                  onPoint={onPoint}
                >
                  {thread.ago}
                </SlimRow>
              ))}
            </Section>
          )}
          </div>
          </>
        )}
      </div>
      {jumps.top && (
        <JumpButton
          icon={ArrowUpIcon}
          label="Scroll to top"
          className="top-2.5"
          onClick={() => jump(false)}
        />
      )}
      {jumps.bottom && (
        <JumpButton
          icon={ArrowDownIcon}
          label="Scroll to bottom"
          className="bottom-2.5"
          onClick={() => jump(true)}
        />
      )}
      </div>
      <div className="border-t">
        <button
          type="button"
          onClick={() => setServersOpen(!serversOpen)}
          className="group flex h-[36px] w-full items-center gap-[7px] px-4 text-left text-muted-foreground hover:bg-background-accent-larger hover:text-foreground"
        >
          <StateRing />
          <span
            className={cn(
              "text-(length:--type-xs) font-medium",
              serversOpen && "text-foreground"
            )}
          >
            Servers
          </span>
          <span className="ml-auto text-(length:--type-xs) text-muted-stronger-foreground tabular-nums">
            {serversReach}
          </span>
          <Chevron open={serversOpen} />
        </button>
        {serversOpen && (
          <div>
            {servers.map((server) => (
              <ServerRow key={server.name} server={server} />
            ))}
          </div>
        )}
      </div>
      <div className="flex flex-col border-t px-[18px] py-[9px]">
        <div className="-mx-[7px] flex items-center gap-1">
          <button
            type="button"
            aria-label="you@motile.app"
            title="you@motile.app"
            className="ml-[3px] flex size-8 items-center justify-center rounded-md hover:bg-background-accent"
          >
            <span className="flex size-5 items-center justify-center rounded-full bg-background-accent text-(length:--type-xxs) font-semibold text-foreground">
              Y
            </span>
          </button>
          <FooterButton icon={SettingsIcon} label="Settings" />
          <FooterButton icon={ChartColumnIcon} label="Usage" />
          <span className="ml-auto" />
          <FooterButton icon={RefreshCwIcon} label="Check for updates" />
        </div>
      </div>
    </div>
  )
}

/** A round button over the rows with an arrow, which goes to their top or their bottom. */
function JumpButton({
  icon: Icon,
  label,
  className,
  onClick,
}: {
  icon: LucideIcon
  label: string
  className: string
  onClick: () => void
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={cn(
        "absolute left-1/2 flex size-8 -translate-x-1/2 items-center justify-center rounded-full border border-border-popover bg-popover text-foreground shadow-md hover:bg-border-popover",
        className
      )}
    >
      <Icon className="size-4" />
    </button>
  )
}

/** A message the search found a thread by, cut a little before what was searched for. */
type Found = { threadId: string; byUser: boolean; excerpt: string }

type Result =
  | { kind: "active"; thread: Thread; found?: Found }
  | { kind: "snoozed" | "archived"; thread: ShelvedThread }

const normalized = (search: string) => search.trim().split(/\s+/).join(" ")

const contains = (text: string, query: string) =>
  query !== "" && text.toLowerCase().includes(query.toLowerCase())

const words = (query: string) => query.toLowerCase().split(" ").filter(Boolean)

/** The servers search messages for a search with a word of three letters or more. */
const searchable = (query: string) => words(query).some((word) => word.length >= 3)

/** Every word of the search is in the text, in any order. */
const hasWords = (text: string, query: string) =>
  words(query).every((word) => text.toLowerCase().includes(word))

/** The threads found by their title, project or pull request, active before snoozed and archived, then the ones
 * found by a message. */
function searchResults(
  threads: Thread[],
  query: string,
  found: Found[]
): Result[] {
  if (!query) return []
  const named = (thread: Thread | ShelvedThread) =>
    [
      thread.title,
      thread.project.name,
      thread.pullRequest && `#${thread.pullRequest.number}`,
      thread.pullRequest?.title,
    ].some((name) => name && contains(name, query))
  const byMessage = threads.flatMap((thread) => {
    const message = found.find((one) => one.threadId === thread.id)
    return !named(thread) && message
      ? [{ kind: "active" as const, thread, found: message }]
      : []
  })
  return [
    ...threads
      .filter(named)
      .map((thread) => ({ kind: "active" as const, thread })),
    ...snoozedThreads
      .filter(named)
      .map((thread) => ({ kind: "snoozed" as const, thread })),
    ...archivedThreads
      .filter(named)
      .map((thread) => ({ kind: "archived" as const, thread })),
    ...byMessage,
  ]
}

/** Each thread's best message with the search in it: the user's before the agent's, then the latest. */
function searchMessages(threads: Thread[], query: string): Found[] {
  return threads.flatMap((thread) => {
    const messages = thread.items.flatMap((item) =>
      (item.kind === "user" || item.kind === "text") &&
      hasWords(item.text, query)
        ? [{ byUser: item.kind === "user", text: item.text }]
        : []
    )
    const best =
      messages.findLast((message) => message.byUser) ?? messages.at(-1)
    if (!best) return []
    return [
      {
        threadId: thread.id,
        byUser: best.byUser,
        excerpt: excerpt(best.text, query),
      },
    ]
  })
}

function excerpt(text: string, query: string) {
  const line = text.split(/\s+/).join(" ").trim()
  const places = words(query).map((word) => line.toLowerCase().indexOf(word))
  const found = Math.max(0, Math.min(...places))
  let start = Math.max(0, found - 24)
  if (start > 0) {
    const space = line.slice(start, found).indexOf(" ")
    if (space >= 0) start += space + 1
  }
  return (start > 0 ? "…" : "") + line.slice(start)
}

/** The text with each of the words set off. */
function Matched({
  text,
  words,
  className,
}: {
  text: string
  words: string[]
  className: string
}) {
  const escaped = words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
  const pieces = text.split(new RegExp(`(${escaped.join("|")})`, "i"))
  return pieces.map((piece, index) =>
    index % 2 === 1 ? (
      <span key={index} className={cn("text-foreground", className)}>
        {piece}
      </span>
    ) : (
      piece
    )
  )
}

/** What the search found, on two lines as tall whatever was found. */
function ResultRow({
  result,
  query,
  highlighted,
  elapsed,
  onOpen,
  onPoint,
}: {
  result: Result
  query: string
  highlighted: boolean
  elapsed: (since: number) => string
  onOpen: () => void
  onPoint: (row?: HTMLElement) => void
}) {
  const { thread } = result
  const shelved = result.kind !== "active"
  const found = result.kind === "active" ? result.found : undefined
  return (
    <button
      type="button"
      onClick={onOpen}
      onPointerEnter={(event) => onPoint(event.currentTarget)}
      onPointerLeave={() => onPoint()}
      className={cn(
        "mx-2 my-px flex w-[calc(100%-16px)] flex-col rounded-md px-2 pt-[5px] pb-[7px] text-left",
        highlighted && "bg-background-accent-larger"
      )}
    >
      <span className="flex h-[22px] w-full items-center gap-1.5">
        <ProjectIcon project={thread.project} size={14} />
        <span
          className={cn(
            "truncate text-(length:--type-sm) font-medium",
            highlighted ? "text-foreground" : "text-muted-foreground"
          )}
        >
          <Matched
            text={thread.title}
            words={words(query)}
            className="font-bold"
          />
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-1.5">
          {thread.pullRequest && (
            <PullRequest number={thread.pullRequest.number} quiet={shelved} />
          )}
          {result.kind === "active" ? (
            <ThreadStatus thread={result.thread} elapsed={elapsed} />
          ) : (
            <span className="text-(length:--type-xs) text-muted-stronger-foreground">
              {result.thread.ago}
            </span>
          )}
        </span>
      </span>
      <span className="h-[18px] w-full truncate text-(length:--type-xs) leading-[18px] text-muted-stronger-foreground">
        {found ? (
          <>
            <span className="font-medium text-muted-foreground">
              {found.byUser ? "You: " : "Agent: "}
            </span>
            <Matched
              text={found.excerpt}
              words={words(query).filter((word) => word.length >= 3)}
              className="font-semibold"
            />
          </>
        ) : (
          <span className="text-muted-foreground">{thread.project.name}</span>
        )}
      </span>
    </button>
  )
}

/** A thread works there, or an agent it started does, and nothing waits for the user. */
const isWorking = (thread: Thread) =>
  thread.status.kind === "working" ||
  thread.status.kind === "monitoring" ||
  thread.status.kind === "agents"

/** A shelf of the list: its line, laid out as a row, with its name lit only under the pointer, how
 * many threads it holds, always the quietest, a line and its chevron, then its rows. */
function Section({
  title,
  count,
  open,
  onToggle,
  children,
}: {
  title: string
  count: number
  open: boolean
  onToggle: () => void
  children: ReactNode
}) {
  return (
    <>
      <button
        type="button"
        onClick={onToggle}
        className="group mx-2 my-px flex h-8 w-[calc(100%-16px)] items-center gap-[7px] rounded-md px-2 text-left text-muted-foreground hover:bg-background-accent-larger hover:text-foreground"
      >
        <span className="text-(length:--type-xs) font-medium">{title}</span>
        <span className="text-(length:--type-xs) text-muted-strongest-foreground tabular-nums">
          {count}
        </span>
        <span className="mx-[3px] h-px flex-1 bg-border" />
        <Chevron open={open} />
      </button>
      {open && children}
    </>
  )
}

function Chevron({ open }: { open: boolean }) {
  const Icon = open ? ChevronDownIcon : ChevronRightIcon
  return (
    <Icon className="-mr-[3px] size-3 text-muted-stronger-foreground group-hover:text-muted-foreground" />
  )
}

/** A thread in one of those parts, on one line. A working one looks as an active one does, only smaller; the others are quiet. */
function SlimRow({
  thread,
  lit,
  working = false,
  onSelect,
  onPoint,
  children,
}: {
  thread: Thread | ShelvedThread
  lit: boolean
  working?: boolean
  onSelect?: () => void
  onPoint: (thread: Thread | ShelvedThread | null, row?: HTMLElement) => void
  children: ReactNode
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      onPointerEnter={(event) => onPoint(thread, event.currentTarget)}
      onPointerLeave={() => onPoint(null)}
      className={cn(
        "group mx-2 my-px flex h-8 w-[calc(100%-16px)] items-center gap-[7px] rounded-md px-2 text-left",
        lit
          ? "bg-background-accent-larger-stronger"
          : "hover:bg-background-accent-larger"
      )}
    >
      <ProjectIcon project={thread.project} size={16} />
      <span
        className={cn(
          "truncate text-(length:--type-sm) group-hover:text-foreground",
          working && "font-medium",
          lit ? "text-foreground" : "text-muted-foreground"
        )}
      >
        {thread.title}
      </span>
      <span className="ml-auto flex shrink-0 items-center gap-1.5 text-(length:--type-xs) text-muted-stronger-foreground">
        {thread.pullRequest && (
          <PullRequest number={thread.pullRequest.number} quiet={!working} />
        )}
        {children}
      </span>
    </button>
  )
}

/** A server's line, which opens what its machine does above it, until a click elsewhere or Esc. */
function ServerRow({ server }: { server: Server }) {
  const [open, setOpen] = useState(false)
  const row = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const close = (event: PointerEvent) => {
      if (row.current?.contains(event.target as Node)) return
      setOpen(false)
    }
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false)
    }
    document.addEventListener("pointerdown", close)
    document.addEventListener("keydown", escape)
    return () => {
      document.removeEventListener("pointerdown", close)
      document.removeEventListener("keydown", escape)
    }
  }, [open])

  return (
    <div ref={row} className="relative">
      <button
        type="button"
        onClick={() => setOpen(!open)}
        className={cn(
          "flex h-[36px] w-full items-center gap-[7px] px-4 text-left hover:bg-background-accent-larger",
          open && "bg-background-accent-larger"
        )}
      >
        <span className="flex w-4 shrink-0 justify-center text-success">
          <ServerMark server={server} />
        </span>
        <span className="text-(length:--type-xs) font-medium">{shortName(server)}</span>
        <span className="ml-auto text-(length:--type-xs) text-muted-stronger-foreground tabular-nums">
          {server.path} · {server.ms} ms
        </span>
      </button>
      {open && (
        <div className="absolute bottom-full left-2 z-40 mb-1.5">
          <ServerStatsCard server={server} />
        </div>
      )}
    </div>
  )
}

/** A server's state: a dot in a ring of its colour's tint, as wide as a shelf's symbol. */
function StateRing() {
  return (
    <span className="flex w-4 shrink-0 justify-center">
      <span className="flex size-3 items-center justify-center rounded-full border border-success/(--opacity-color-tint-chart-stronger)">
        <span className="size-1.5 rounded-full bg-success" />
      </span>
    </span>
  )
}

function FooterButton({
  icon: Icon,
  label,
}: {
  icon: LucideIcon
  label: string
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className="flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-background-accent hover:text-foreground"
    >
      <Icon className="size-4" />
    </button>
  )
}

function ThreadRow({
  thread,
  selected,
  elapsed,
  onSelect,
  onPoint,
}: {
  thread: Thread
  selected: boolean
  elapsed: (since: number) => string
  onSelect: () => void
  onPoint: (thread: Thread | null, row?: HTMLElement) => void
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      onPointerEnter={(event) => onPoint(thread, event.currentTarget)}
      onPointerLeave={() => onPoint(null)}
      className={cn(
        "group mx-2 my-px flex w-[calc(100%-16px)] flex-col rounded-md px-2 pt-[5px] pb-[7px] text-left",
        selected
          ? "bg-background-accent-larger-stronger"
          : "hover:bg-background-accent-larger"
      )}
    >
      <span className="flex h-5 w-full items-center gap-1.5 text-muted-foreground">
        <ProjectIcon project={thread.project} size={14} />
        <span className="text-(length:--type-xs) font-medium">{thread.project.name}</span>
        <span className="ml-auto">
          <ThreadStatus thread={thread} elapsed={elapsed} />
        </span>
      </span>
      <span
        className={cn(
          "w-full truncate pt-px pb-[5px] text-(length:--type-sm) font-medium group-hover:text-foreground",
          selected ? "text-foreground" : "text-muted-foreground"
        )}
      >
        {thread.title}
      </span>
      <span className="flex h-4 w-full items-center gap-1.5 text-muted-stronger-foreground">
        <span className="flex min-w-0 items-center gap-[3px] text-(length:--type-xs)">
          <GitBranchIcon className="size-3.5 shrink-0" />
          <span className="truncate">{thread.branch}</span>
        </span>
        <span className="ml-auto flex items-center gap-[9px]">
          {thread.pullRequest && (
            <PullRequest number={thread.pullRequest.number} />
          )}
          <span className="flex items-center gap-[3px] text-(length:--type-xs)">
            <ServerMark server={thread.server} />
            {shortName(thread.server)}
          </span>
          <AgentIcon agent={thread.agent} size={14} />
        </span>
      </span>
    </button>
  )
}

function ThreadStatus({
  thread,
  elapsed,
}: {
  thread: Thread
  elapsed: (since: number) => string
}) {
  const label =
    "flex items-center gap-[3px] text-(length:--type-xs) font-medium tabular-nums"
  switch (thread.status.kind) {
    case "approval":
      return (
        <span className={cn(label, "text-warning")}>
          <ShieldIcon className="size-3.5" />
          Approval
        </span>
      )
    case "working":
      return (
        <span className={cn(label, "text-process")}>
          <CircleDashedIcon className="size-3.5" />
          {elapsed(thread.status.since)}
        </span>
      )
    case "agents":
      return (
        <span className="flex items-center gap-[9px]">
          <span className={cn(label, "text-pending")}>
            <BotIcon className="size-3.5" />
            {thread.status.count}
          </span>
          <span className={cn(label, "text-process")}>
            <CircleDotDashedIcon className="size-3.5" />
            {elapsed(thread.status.since)}
          </span>
        </span>
      )
    case "monitoring":
      return (
        <span className={cn(label, "text-foreground")}>
          <EyeIcon className="size-3.5" />
          {elapsed(thread.status.since)}
        </span>
      )
    case "idle":
      return (
        <span className="text-(length:--type-xs) text-muted-stronger-foreground">
          {thread.status.ago}
        </span>
      )
  }
}

function PullRequest({
  number,
  quiet = false,
}: {
  number: number
  quiet?: boolean
}) {
  return (
    <span
      className={cn(
        "flex cursor-pointer items-center gap-[3px] text-(length:--type-xs) font-medium tabular-nums hover:underline",
        quiet ? "text-muted-stronger-foreground" : "text-success"
      )}
    >
      <GitPullRequestIcon className="size-3.5" />
      {number}
    </span>
  )
}
