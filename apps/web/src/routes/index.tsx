import { createFileRoute, redirect } from "@tanstack/react-router"
import { LaptopIcon, ServerIcon } from "lucide-react"
import { getAccount } from "@/lib/account"
import { cn } from "@/lib/utils"
import { AccountMenu } from "@/components/account-menu"
import { AddServer } from "@/components/add-server"
import { DeviceList, RemovedServerList } from "@/components/device-list"
import { Header } from "@/components/header"
import { ThemeToggle } from "@/components/theme-toggle"
import { buttonVariants } from "@/components/ui/button"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty"

export const Route = createFileRoute("/")({
  loader: async () => {
    const account = await getAccount()
    if (!account) throw redirect({ to: "/sign-in" })
    return account
  },
  component: Account,
})

function Account() {
  const account = Route.useLoaderData()

  return (
    <div className="pb-16">
      <Header>
        <ThemeToggle />
        <AccountMenu user={account.user} />
      </Header>
      <main className="mx-auto flex w-full max-w-2xl flex-col gap-12 px-4 pt-8 sm:px-6">
        <section className="flex flex-col gap-4">
          <div className="flex flex-col items-start gap-3 sm:flex-row sm:items-end sm:justify-between sm:gap-4">
            <Heading
              title="Servers"
              description="The machines your agents run on."
            />
            <AddServer servers={account.servers} />
          </div>
          {account.servers.length > 0 ? (
            <DeviceList devices={account.servers} />
          ) : (
            <Empty className="border">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <ServerIcon />
                </EmptyMedia>
                <EmptyTitle>No servers yet</EmptyTitle>
                <EmptyDescription>
                  Add a Mac, a Linux machine or a Windows PC and your clients
                  can start threads on it.
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          )}
          {account.removed.length > 0 && (
            <RemovedServerList servers={account.removed} />
          )}
        </section>
        {account.gateway && (
          <section className="flex flex-col gap-4">
            <Heading
              title="Gateway"
              description="Shares your agent provider accounts and MCP servers with every server."
            />
            <DeviceList devices={[account.gateway]} />
          </section>
        )}
        <section className="flex flex-col gap-4">
          <Heading
            title="Clients"
            description="The devices you use Motile on."
          />
          {account.clients.length > 0 ? (
            <DeviceList devices={account.clients} />
          ) : (
            <Empty className="border">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <LaptopIcon />
                </EmptyMedia>
                <EmptyTitle>No clients yet</EmptyTitle>
                <EmptyDescription>
                  Sign in to Motile on your Mac and it shows up here.
                </EmptyDescription>
              </EmptyHeader>
              <EmptyContent>
                <a
                  href="https://github.com/motileapp/motile/releases/latest/download/Motile.zip"
                  className={cn(buttonVariants({ variant: "outline" }))}
                >
                  Download for macOS
                </a>
              </EmptyContent>
            </Empty>
          )}
        </section>
      </main>
    </div>
  )
}

function Heading({
  title,
  description,
}: {
  title: string
  description: string
}) {
  return (
    <div className="flex flex-col gap-1 px-2">
      <h2 className="text-lg font-medium tracking-tight">{title}</h2>
      <p className="text-sm text-muted-foreground">{description}</p>
    </div>
  )
}
