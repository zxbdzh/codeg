import { hostnameOf, isRemoteHostName } from "@/lib/browser/browser-url"
import { classifyLinkTarget, type LocalFileTarget } from "@/lib/link-classify"
import { getServerBaseUrl, isRemoteDesktopMode } from "@/lib/transport"

export type LinkAction =
  | { kind: "file"; target: LocalFileTarget }
  | { kind: "os-handler"; url: string; protocol: string }
  | {
      kind: "reject"
      reason: "empty" | "unsupported-scheme" | "remote-address"
      url: string
    }
  | { kind: "system"; url: string }

export function resolveLinkAction(rawUrl: string): LinkAction {
  const classified = classifyLinkTarget(rawUrl)
  switch (classified.kind) {
    case "empty":
      return { kind: "reject", reason: "empty", url: rawUrl }
    case "file":
      return { kind: "file", target: classified.target }
    case "os-handler":
      return {
        kind: "os-handler",
        url: classified.url,
        protocol: classified.protocol,
      }
    case "unsupported":
      return { kind: "reject", reason: "unsupported-scheme", url: rawUrl }
    case "http": {
      const { url, parsed } = classified
      // 远端桌面需要防止误开本机地址；普通 Web 的显式链接由当前浏览器打开。
      const remoteAddress =
        isRemoteDesktopMode() &&
        isRemoteHostName(parsed.hostname, hostnameOf(getServerBaseUrl()))
      return remoteAddress
        ? { kind: "reject", reason: "remote-address", url }
        : { kind: "system", url }
    }
  }
}
