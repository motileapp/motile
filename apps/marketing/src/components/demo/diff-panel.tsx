import {
  ChevronDownIcon,
  ChevronRightIcon,
  DiffIcon,
  FileTextIcon,
  FoldVerticalIcon,
  PlusIcon,
  RotateCwIcon,
  SearchIcon,
  SquareArrowOutUpRightIcon,
  UnfoldVerticalIcon,
  XIcon,
} from "lucide-react"
import { useState } from "react"
import { parseDiff, type DiffFile } from "./diff"
import { highlight } from "./highlight"
import { MenuChevron } from "./icons"
import { folderOf, LineCounts, nameOf } from "./transcript"
import { cn } from "@/lib/utils"

/** The right panel with one tab open, the thread's uncommitted changes. */
export function DiffPanel({
  diff,
  pastWindowButtons,
  onClose,
}: {
  diff: string
  pastWindowButtons: boolean
  onClose: () => void
}) {
  const files = parseDiff(diff)
  const [closed, setClosed] = useState<string[]>([])
  const allClosed = closed.length >= files.length
  const added = files.reduce((sum, file) => sum + file.added, 0)
  const removed = files.reduce((sum, file) => sum + file.removed, 0)
  const toggle = (path: string) =>
    setClosed(
      closed.includes(path)
        ? closed.filter((one) => one !== path)
        : [...closed, path]
    )

  return (
    <div className="flex h-full min-w-0 flex-col">
      <div
        className={cn(
          "flex h-[52px] shrink-0 items-center gap-0.5 pr-[74px]",
          pastWindowButtons ? "pl-[116px]" : "pl-2.5"
        )}
      >
        <span className="flex h-8 items-center gap-1.5 rounded-md bg-background-accent-stronger pr-0.5 pl-[9px] text-(length:--type-xs) font-medium">
          <DiffIcon className="size-3.5" />
          Diff
          <button
            type="button"
            onClick={onClose}
            aria-label="Close"
            className="flex size-7 items-center justify-center rounded-sm text-muted-foreground hover:bg-background-accent-strongest hover:text-foreground"
          >
            <XIcon className="size-3" />
          </button>
        </span>
        <span className="flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-background-accent hover:text-foreground">
          <PlusIcon className="size-4" />
        </span>
      </div>
      <div className="flex h-10 shrink-0 items-center gap-0.5 border-t border-b px-1">
        <span className="flex h-8 items-center gap-1.5 rounded-md px-[11px] text-(length:--type-xs) font-medium text-muted-foreground hover:bg-background-accent hover:text-foreground">
          Uncommitted
          <MenuChevron />
        </span>
        {files.length > 0 && (
          <span className="ml-1">
            <LineCounts added={added} removed={removed} />
          </span>
        )}
        {files.length > 0 && (
          <span className="ml-auto flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-background-accent hover:text-foreground">
            <SearchIcon className="size-4" />
          </span>
        )}
        {files.length > 1 && (
          <button
            type="button"
            onClick={() =>
              setClosed(allClosed ? [] : files.map((file) => file.path))
            }
            aria-label={allClosed ? "Open every file" : "Close every file"}
            className="flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-background-accent hover:text-foreground"
          >
            {allClosed ? (
              <UnfoldVerticalIcon className="size-4" />
            ) : (
              <FoldVerticalIcon className="size-4" />
            )}
          </button>
        )}
        <span
          className={cn(
            "flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-background-accent hover:text-foreground",
            files.length === 0 && "ml-auto"
          )}
        >
          <RotateCwIcon className="size-4" />
        </span>
      </div>
      {files.length === 0 ? (
        <p className="m-auto text-(length:--type-xs) text-muted-foreground">
          Everything is committed.
        </p>
      ) : (
        <div className="min-h-0 flex-1 overflow-auto pb-16">
          {files.map((file, index) => (
            <File
              key={file.path}
              file={file}
              first={index === 0}
              closed={closed.includes(file.path)}
              onToggle={() => toggle(file.path)}
            />
          ))}
        </div>
      )}
    </div>
  )
}

const LINE_FILLS = {
  added: "bg-success/(--opacity-color-tint)",
  removed: "bg-destructive/(--opacity-color-tint)",
  note: "bg-background-secondary text-muted-foreground",
  unchanged: "",
}

function File({
  file,
  first,
  closed,
  onToggle,
}: {
  file: DiffFile
  first: boolean
  closed: boolean
  onToggle: () => void
}) {
  return (
    <div className={cn(!first && "mt-3")}>
      <button
        type="button"
        onClick={onToggle}
        className={cn(
          "flex h-[34px] w-full items-center border-b bg-background-secondary pr-1.5 text-left text-(length:--type-xs) hover:bg-background-secondary-accent",
          !first && "border-t"
        )}
      >
        <span className="flex w-7 justify-center text-muted-stronger-foreground">
          {closed ? (
            <ChevronRightIcon className="size-3" />
          ) : (
            <ChevronDownIcon className="size-3" />
          )}
        </span>
        <FileTextIcon className="mr-2 size-3.5 shrink-0 text-muted-foreground" />
        <span className="truncate">
          <span className="text-muted-foreground">{folderOf(file.path)}</span>
          <span className="font-medium">{nameOf(file.path)}</span>
          {file.isNew && (
            <span className="ml-3 text-(length:--type-xs) font-medium text-success">
              New
            </span>
          )}
        </span>
        <span className="mr-1 ml-auto pl-2.5">
          <LineCounts added={file.added} removed={file.removed} />
        </span>
        <span className="flex size-7 items-center justify-center">
          <span className="flex size-6 items-center justify-center rounded-sm text-muted-foreground hover:bg-background-secondary-accent-stronger hover:text-foreground">
            <SquareArrowOutUpRightIcon className="size-3" />
          </span>
        </span>
      </button>
      {!closed && (
        <div className="min-w-max font-mono text-(length:--type-xs) leading-[18px]">
          {file.lines.map((line, index) => (
            <div key={index} className={cn("flex", LINE_FILLS[line.kind])}>
              <span className="w-9 shrink-0 pr-1.5 text-right text-(length:--type-xs) text-muted-stronger-foreground tabular-nums select-none">
                {line.old}
              </span>
              <span className="w-9 shrink-0 pr-1.5 text-right text-(length:--type-xs) text-muted-stronger-foreground tabular-nums select-none">
                {line.new}
              </span>
              <span className="pr-3 pl-2 whitespace-pre">
                {line.kind === "note" ? line.text : highlight(line.text)}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
