"use client"

import { useCallback } from "react"
import { useTranslations } from "next-intl"
import { toast } from "sonner"

import { openInSystemBrowser, openWithOsHandler } from "@/lib/link-open"
import { resolveLinkAction, type LinkAction } from "@/lib/resolve-link-action"

export function isPrimaryModifier(event: {
  metaKey?: boolean
  ctrlKey?: boolean
}): boolean {
  const mac =
    typeof navigator !== "undefined" &&
    /Mac|iPhone|iPad/.test(navigator.platform)
  return mac ? Boolean(event.metaKey) : Boolean(event.ctrlKey)
}

export function useOpenUrlTarget() {
  const t = useTranslations("Folder.chat.linkSafety")
  return useCallback(
    (url: string): LinkAction => {
      const action = resolveLinkAction(url)
      // Web 模式必须在点击的同步调用栈中打开，避免浏览器拦截新标签页。
      switch (action.kind) {
        case "system":
          void openInSystemBrowser(action.url)
          break
        case "os-handler":
          void openWithOsHandler(action.url)
          break
        case "reject":
          if (action.reason === "remote-address") {
            toast.error(t("errorFailedLink"), {
              description: t("errorRemoteAddress"),
            })
          }
          break
        case "file":
          break
      }
      return action
    },
    [t]
  )
}
