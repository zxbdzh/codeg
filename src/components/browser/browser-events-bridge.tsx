"use client"

import { useEffect } from "react"
import {
  browserWorkspaceTabId,
  removeBrowserTabState,
  setBrowserTabNotice,
  setBrowserTabState,
  setDocGuestState,
} from "@/lib/browser/browser-tab-store"
import {
  BROWSER_CLOSED_EVENT,
  BROWSER_DOC_STATE_EVENT,
  BROWSER_NAVIGATION_BLOCKED_EVENT,
  BROWSER_STATE_EVENT,
  type BrowserClosedPayload,
  type BrowserNavigationBlockedPayload,
  type BrowserTabState,
  type DocGuestState,
} from "@/lib/browser/types"
import { getShellTransport, isDesktop } from "@/lib/transport"

export function BrowserEventsBridge() {
  useEffect(() => {
    if (!isDesktop()) return

    // 本地文档客体属于桌面 Shell，即使当前工作区连到远端也不订阅远端事件。
    const transport = getShellTransport()
    const subscriptions = [
      transport.subscribe<BrowserTabState>(
        BROWSER_STATE_EVENT,
        setBrowserTabState
      ),
      transport.subscribe<BrowserClosedPayload>(
        BROWSER_CLOSED_EVENT,
        ({ tabId }) => {
          removeBrowserTabState(browserWorkspaceTabId(tabId))
        }
      ),
      transport.subscribe<BrowserNavigationBlockedPayload>(
        BROWSER_NAVIGATION_BLOCKED_EVENT,
        ({ tabId, url, reason }) => {
          setBrowserTabNotice(browserWorkspaceTabId(tabId), {
            kind: "navigation-blocked",
            url,
            reason,
          })
        }
      ),
      transport.subscribe<DocGuestState>(
        BROWSER_DOC_STATE_EVENT,
        setDocGuestState
      ),
    ]
    let disposed = false
    const unsubscribers: Array<() => void> = []
    for (const subscription of subscriptions) {
      void subscription.then(
        (unsubscribe) => {
          if (disposed) unsubscribe()
          else unsubscribers.push(unsubscribe)
        },
        (error) =>
          console.warn("Failed to subscribe to HTML preview events", error)
      )
    }
    return () => {
      disposed = true
      unsubscribers.forEach((unsubscribe) => unsubscribe())
    }
  }, [])

  return null
}
