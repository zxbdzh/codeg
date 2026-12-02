"use client"

import { useSyncExternalStore } from "react"

export type HtmlPreviewEngine = "guest" | "inline"

export interface BrowserPrefsSnapshot {
  terminalClickMenu: boolean
  htmlPreviewEngine: HtmlPreviewEngine
}

// 沿用已保存的键，浏览器移除后不改变已有的预览和终端偏好。
const TERMINAL_MENU_KEY = "browser:terminal-click-menu"
const HTML_PREVIEW_KEY = "browser:html-preview-engine"
const CHANGE_EVENT = "codeg:preview-and-terminal-prefs-changed"
const defaults: BrowserPrefsSnapshot = {
  terminalClickMenu: false,
  htmlPreviewEngine: "guest",
}
let cached: BrowserPrefsSnapshot | null = null

export function getBrowserPrefs(): BrowserPrefsSnapshot {
  if (cached) return cached
  try {
    return (cached = {
      terminalClickMenu: localStorage.getItem(TERMINAL_MENU_KEY) === "true",
      htmlPreviewEngine:
        localStorage.getItem(HTML_PREVIEW_KEY) === "inline"
          ? "inline"
          : "guest",
    })
  } catch {
    return defaults
  }
}

function write(key: string, value: string | null): void {
  if (typeof window === "undefined") return
  try {
    if (value === null) localStorage.removeItem(key)
    else localStorage.setItem(key, value)
  } catch {
    return
  }
  cached = null
  window.dispatchEvent(new Event(CHANGE_EVENT))
}

export function setBrowserTerminalClickMenu(enabled: boolean): void {
  write(TERMINAL_MENU_KEY, enabled ? "true" : null)
}

export function setBrowserHtmlPreviewEngine(engine: HtmlPreviewEngine): void {
  write(HTML_PREVIEW_KEY, engine === "inline" ? "inline" : null)
}

function subscribe(listener: () => void): () => void {
  const onStorage = (event: StorageEvent) => {
    if (
      event.key === null ||
      event.key === TERMINAL_MENU_KEY ||
      event.key === HTML_PREVIEW_KEY
    ) {
      cached = null
      listener()
    }
  }
  window.addEventListener(CHANGE_EVENT, listener)
  window.addEventListener("storage", onStorage)
  return () => {
    window.removeEventListener(CHANGE_EVENT, listener)
    window.removeEventListener("storage", onStorage)
  }
}

export function useBrowserPrefs(): BrowserPrefsSnapshot {
  return useSyncExternalStore(subscribe, getBrowserPrefs, () => defaults)
}

export function resetBrowserPrefsForTests(): void {
  write(TERMINAL_MENU_KEY, null)
  write(HTML_PREVIEW_KEY, null)
}
