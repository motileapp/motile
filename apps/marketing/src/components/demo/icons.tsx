import { CloudIcon, LaptopIcon } from "lucide-react"
import { useId } from "react"

import type { Agent, AgentState, Project, Server } from "./threads"
import { cn } from "@/lib/utils"

const CLAUDE =
  "m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z"
const OPENAI =
  "M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z"

/** The chevron of a menu, without the empty room Lucide draws around it. */
export function MenuChevron({ className = "text-muted-stronger-foreground" }: { className?: string }) {
  return (
    <svg
      viewBox="5 8 14 8"
      className={cn("h-[4.7px] w-[8.2px] shrink-0", className)}
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="m6 9 6 6 6-6" />
    </svg>
  )
}

const MAC_STUDIO =
  "M4 17H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h18a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1h-1M4 17l1.724 3.447a1 1 0 0 0 .894.553h10.764a1 1 0 0 0 .894-.553L20 17M4 17h16M6 11v2m4-2v2m4 0h2"

/** A server's icon, as the apps show it: the one chosen for it or the one its machine says it is. */
export function ServerMark({ server }: { server: Server }) {
  if (server.icon === "cloud") return <CloudIcon className="size-3.5 shrink-0" />
  if (server.icon === "laptop") return <LaptopIcon className="size-3.5 shrink-0" />
  return (
    <svg
      viewBox="0 0 24 24"
      className="size-3.5 shrink-0"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={MAC_STUDIO} />
    </svg>
  )
}

/** The blocks of an effort's frame: thirds of its height, two apart, filled from the bottom. */
const EFFORT_PART = 10 / 3

/**
 * A reasoning effort as the clients draw it: a rounded frame filled with one block per level from
 * the bottom, Medium two and High three.
 */
export function EffortIcon({ level }: { level: 2 | 3 }) {
  const top = 19 - EFFORT_PART * level - 2 * (level - 1)
  const blocks = Array.from({ length: level }, (_, index) => {
    const y = top + index * (EFFORT_PART + 2)
    const first = index === 0
    const last = index === level - 1
    return `M8 ${y + EFFORT_PART}${first ? `V${y + 1}A1 1 0 0 1 9 ${y}H15A1 1 0 0 1 16 ${y + 1}` : `V${y}H16`}${last ? `V${y + EFFORT_PART - 1}A1 1 0 0 1 15 ${y + EFFORT_PART}H9A1 1 0 0 1 8 ${y + EFFORT_PART - 1}Z` : `V${y + EFFORT_PART}Z`}`
  })
  return (
    <svg
      viewBox="0 0 24 24"
      className="size-3.5 shrink-0"
      fill="currentColor"
      aria-hidden="true"
    >
      <rect
        x="5"
        y="2"
        width="14"
        height="20"
        rx="4"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
      />
      {blocks.map((block) => (
        <path key={block} d={block} />
      ))}
    </svg>
  )
}

/** The frame of OpenCode's mark. */
const OPENCODE = "M20 22H4V2H20V22ZM16 6H8V18H16V6Z"
/** The paler block in the frame. */
const OPENCODE_FILL = "M16 10V18H8V10H16Z"

const LOGOS = {
  claude: { path: CLAUDE, color: "text-claude" },
  codex: { path: OPENAI, color: "text-openai" },
  opencode: { path: OPENCODE, color: "text-opencode" },
}

/** As large as Lucide's icons look, as the clients draw a logo. */
const LOGO_SHARE = 22 / 24

/** Antigravity's "A", in which blurred shapes of colour blend, as in Google's SVG. */
const ANTIGRAVITY_OUTLINE = "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"
const ANTIGRAVITY_SHAPES = [
  { path: "M-1.018-3.992c-.408 3.591 2.686 6.89 6.91 7.37 4.225.48 7.98-2.043 8.387-5.633.408-3.59-2.686-6.89-6.91-7.37-4.225-.479-7.98 2.043-8.387 5.633z", color: "var(--color-antigravity-yellow)", blur: 1.117, region: [-3.288, -11.917, 19.838, 17.587] },
  { path: "M15.269 7.747c1.058 4.557 5.691 7.374 10.348 6.293 4.657-1.082 7.575-5.653 6.516-10.21-1.058-4.556-5.691-7.374-10.348-6.292-4.657 1.082-7.575 5.653-6.516 10.21z", color: "var(--color-antigravity-red)", blur: 5.4, region: [4.251, -13.493, 38.9, 38.565] },
  { path: "M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z", color: "var(--color-antigravity-green)", blur: 4.591, region: [-21.889, -10.592, 40.955, 36.517] },
  { path: "M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z", color: "var(--color-antigravity-green)", blur: 4.591, region: [-21.889, -10.592, 40.955, 36.517] },
  { path: "M-7.608 14.703c3.352 3.424 9.126 3.208 12.896-.483 3.77-3.69 4.108-9.459.756-12.883C2.69-2.087-3.083-1.871-6.853 1.82c-3.77 3.69-4.108 9.458-.755 12.883z", color: "var(--color-antigravity-green)", blur: 4.591, region: [-19.099, -10.278, 36.632, 36.595] },
  { path: "M9.932 27.617c1.04 4.482 5.384 7.303 9.7 6.3 4.316-1.002 6.971-5.448 5.93-9.93-1.04-4.483-5.384-7.304-9.7-6.301-4.316 1.002-6.971 5.448-5.93 9.93z", color: "var(--color-antigravity)", blur: 4.363, region: [0.981, 8.758, 33.533, 34.087] },
  { path: "M2.572-8.185C.392-3.329 2.778 2.472 7.9 4.771c5.122 2.3 11.042.227 13.222-4.63 2.18-4.855-.205-10.656-5.327-12.955-5.122-2.3-11.042-.227-13.222 4.63z", color: "var(--color-antigravity-amber)", blur: 3.954, region: [-6.143, -21.659, 35.978, 35.276] },
  { path: "M-3.267 38.686c-5.277-2.072 3.742-19.117 5.984-24.83 2.243-5.712 8.34-8.664 13.616-6.592 5.278 2.071 11.533 13.482 9.29 19.195-2.242 5.713-23.613 14.298-28.89 12.227z", color: "var(--color-antigravity)", blur: 3.531, region: [-11.96, -0.46, 45.114, 46.523] },
  { path: "M28.71 17.471c-1.413 1.649-5.1.808-8.236-1.878-3.135-2.687-4.531-6.201-3.118-7.85 1.412-1.649 5.1-.808 8.235 1.878s4.532 6.2 3.119 7.85z", color: "var(--color-antigravity-periwinkle)", blur: 3.159, region: [10.485, 0.58, 25.094, 24.054] },
  { path: "M18.163 9.077c5.81 3.93 12.502 4.19 14.946.577 2.443-3.612-.287-9.727-6.098-13.658-5.81-3.931-12.502-4.19-14.946-.577-2.443 3.612.287 9.727 6.098 13.658z", color: "var(--color-antigravity-red)", blur: 2.669, region: [5.833, -12.467, 33.508, 30.007] },
  { path: "M-.915 2.684c-1.44 3.473-.97 6.967 1.05 7.804 2.02.837 4.824-1.3 6.264-4.772 1.44-3.473.97-6.967-1.05-7.804-2.02-.837-4.824 1.3-6.264 4.772z", color: "var(--color-antigravity-lemon)", blur: 3.303, region: [-8.355, -8.876, 22.194, 26.151] },
]


/**
 * How full the context window is, as the clients draw it: an arc in the colour of how full it is
 * from the top round clockwise, and the rest of the ring a quieter arc apart from it at both ends.
 */
export function ContextRing({ usedPercent }: { usedPercent: number }) {
  const used = Math.min(Math.max(usedPercent, 0), 100)
  const fill =
    used >= 75 ? "stroke-warning" : used >= 50 ? "stroke-pending" : "stroke-success"
  const track = "stroke-muted-strongest-plus-foreground"
  const half = ((RING_SPLIT + 2) / 2 / (2 * Math.PI * 10)) * 100
  const arcs: [number, number, string][] =
    used <= 0
      ? [[0, 100, track]]
      : used >= 100
        ? [[0, 100, fill]]
        : [
            [half, used - half, fill],
            [used + half, 100 - half, track],
          ]
  return (
    <svg
      viewBox="0 0 24 24"
      className="size-3.5 shrink-0"
      fill="none"
      strokeWidth="2"
      strokeLinecap="round"
      aria-hidden="true"
    >
      {arcs.map(([start, end, stroke]) => {
        const from = end > start ? start : (start + end) / 2
        return (
          <circle
            key={stroke}
            cx="12"
            cy="12"
            r="10"
            pathLength="100"
            strokeDasharray={`${Math.max(end - from, 0)} 100`}
            strokeDashoffset={-from}
            transform="rotate(-90 12 12)"
            className={stroke}
          />
        )
      })}
    </svg>
  )
}

/** Between the context ring's two arcs, from one round end to the other: 1px at its 14px, in its units. */
const RING_SPLIT = 24 / 14

export function AgentIcon({
  agent,
  size = 12,
}: {
  agent: Agent
  size?: number
}) {
  if (agent === "antigravity") return <AntigravityLogo size={size} />
  const { path, color } = LOGOS[agent]
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      className={color}
      aria-hidden="true"
    >
      <g
        fill="currentColor"
        transform={`translate(${12 - 12 * LOGO_SHARE} ${12 - 12 * LOGO_SHARE}) scale(${LOGO_SHARE})`}
      >
        <path d={path} />
        {agent === "opencode" && (
          <path className="opacity-(--opacity-opencode-fill)" d={OPENCODE_FILL} />
        )}
      </g>
    </svg>
  )
}

function AntigravityLogo({ size }: { size: number }) {
  const id = useId()
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <defs>
        <mask id={`${id}-a`} maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24">
          <path d={ANTIGRAVITY_OUTLINE} fill="#fff" />
        </mask>
        {ANTIGRAVITY_SHAPES.map(({ blur, region: [x, y, width, height] }, index) => (
          <filter
            key={index}
            id={`${id}-${index}`}
            filterUnits="userSpaceOnUse"
            colorInterpolationFilters="sRGB"
            {...{ x, y, width, height }}
          >
            <feGaussianBlur stdDeviation={blur} />
          </filter>
        ))}
      </defs>
      <g
        mask={`url(#${id}-a)`}
        transform={`translate(${12 - 12 * LOGO_SHARE} ${12 - 12 * LOGO_SHARE}) scale(${LOGO_SHARE})`}
      >
        {ANTIGRAVITY_SHAPES.map(({ path, color }, index) => (
          <path key={index} d={path} fill={color} filter={`url(#${id}-${index})`} />
        ))}
      </g>
    </svg>
  )
}

const STATE_DOTS: Record<AgentState, string> = {
  working: "bg-process",
  waiting: "bg-warning",
  done: "bg-success",
  failed: "bg-destructive",
}

/**
 * An agent's logo in a ring, as the Mac app draws it: with a dot in the colour of how it is
 * doing, cut out of the ring as the menu button's dot is. One that another without a dot lies
 * over has that one cut out of it with a ring around it.
 */
export function AgentAvatar({
  agent,
  state,
  cut = false,
  side = 24,
}: {
  agent: Agent
  state?: AgentState
  cut?: boolean
  side?: number
}) {
  const center = side / 2
  const ring = Math.max(1, Math.floor(side / 12))
  return (
    <span
      className="relative shrink-0 rounded-full"
      style={{
        width: side,
        height: side,
        mask: cut
          ? `radial-gradient(circle at ${center - (side * 3) / 4}px ${center}px, transparent ${center + ring}px, black ${center + ring + 0.5}px)`
          : undefined,
      }}
    >
      <span
        className="absolute top-0 left-0 flex items-center justify-center rounded-full border border-border-accent bg-background-accent"
        style={{
          width: state ? side - 2 : side,
          height: state ? side - 2 : side,
          mask: state
            ? `radial-gradient(circle at ${side - 5}px ${side - 5}px, transparent 5px, black 5.5px)`
            : undefined,
        }}
      >
        <AgentIcon agent={agent} size={Math.round(side * 0.6)} />
      </span>
      {state && (
        <span
          className={cn(
            "absolute right-0.5 bottom-0.5 size-1.5 rounded-full",
            STATE_DOTS[state]
          )}
        />
      )}
    </span>
  )
}

export function ProjectIcon({
  project,
  size = 14,
}: {
  project: Project
  size?: number
}) {
  // As wide as Lucide's icons draw, 22 of 24, as the clients draw a project's picture.
  const tile = Math.round((size * 22) / 24)
  return (
    <span
      className="inline-flex shrink-0 items-center justify-center"
      style={{ width: size, height: size }}
      aria-hidden="true"
    >
      <span
        className="inline-flex items-center justify-center font-semibold text-primary-foreground"
        style={{
          width: tile,
          height: tile,
          borderRadius: tile * 0.22,
          background: project.color,
          fontSize: tile * 0.62,
        }}
      >
        {project.name[0].toUpperCase()}
      </span>
    </span>
  )
}

export function TrafficLights() {
  return (
    <div className="flex gap-2">
      {[
        "var(--window-close)",
        "var(--window-minimize)",
        "var(--window-zoom)",
      ].map((color) => (
        <span
          key={color}
          className="size-3 rounded-full"
          style={{ background: color }}
        />
      ))}
    </div>
  )
}
