import { createServerFn } from "@tanstack/react-start"
import {
  SignedOut,
  api,
  authUrl,
  devLogin,
  endSession,
  sessionToken,
  startSignIn,
} from "@/server/auth"

export type Device = {
  public_key: string
  kind: "server" | "client" | "gateway"
  name: string
  platform: string
  created_at: number
}

export type Account = {
  user: { email: string; name: string | null; picture: string | null }
  servers: Array<Device>
  clients: Array<Device>
  /** The account's gateway, which serves its agents' logins and its MCP servers to every server. One at most. */
  gateway: Device | null
  removed: Array<RemovedServer>
}

/** A server removed from the account, whose threads live on as copies on its other servers. */
export type RemovedServer = {
  public_key: string
  name: string
  platform: string
  removed_at: number
}

export type InstallCommand = {
  command: string
  // The same command for a Windows server, in PowerShell.
  windows_command?: string
  expires_at: number
}

type Me = {
  user: Account["user"] | null
  devices: Array<Device>
  removed: Array<RemovedServer>
  /** The servers deleted completely: no copy of their threads is kept anywhere. */
  deleted: Array<string>
}

/** The account of the person signed in, or `null`. */
export const getAccount = createServerFn().handler(
  async (): Promise<Account | null> => {
    const me = await api<Me>("GET", "/api/me").catch((error) => {
      if (error instanceof SignedOut) return null
      throw error
    })
    if (!me?.user) return null
    return {
      user: me.user,
      servers: me.devices.filter((device) => device.kind === "server"),
      clients: me.devices.filter((device) => device.kind === "client"),
      gateway: me.devices.find((device) => device.kind === "gateway") ?? null,
      removed: me.removed,
    }
  }
)

export const createInstallCommand = createServerFn({ method: "POST" }).handler(
  () => api<InstallCommand>("POST", "/api/enroll-tokens")
)

export const removeDevice = createServerFn({ method: "POST" })
  .inputValidator((publicKey: string) => publicKey)
  .handler(async ({ data: publicKey }) => {
    await api("DELETE", `/api/devices/${encodeURIComponent(publicKey)}`)
  })

/** Removes a server if it is still linked and drops every copy of its threads. */
export const deleteServerCompletely = createServerFn({ method: "POST" })
  .inputValidator((publicKey: string) => publicKey)
  .handler(async ({ data: publicKey }) => {
    await api("DELETE", `/api/servers/${encodeURIComponent(publicKey)}`)
  })

export const signOut = createServerFn({ method: "POST" }).handler(async () => {
  if (!sessionToken()) return
  await api("DELETE", "/api/sessions/current").catch(() => undefined)
  endSession()
})

export const getDevLogin = createServerFn().handler(() => devLogin)

/** Signs in without Google and returns where the browser finishes the sign-in. Only with `DEV_LOGIN=1`. */
export const devSignIn = createServerFn({ method: "POST" })
  .inputValidator((email: string) => email)
  .handler(async ({ data: email }) => {
    if (!devLogin) throw new Error("Not found")
    const { state, challenge } = startSignIn()
    const response = await fetch(`${authUrl}/api/dev/login`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ challenge, email, web: true }),
    })
    const body = await response.json()
    if (!response.ok) throw new Error(body.error ?? "Something went wrong.")
    return `/auth/callback?${new URLSearchParams({ code: body.code, state })}`
  })
