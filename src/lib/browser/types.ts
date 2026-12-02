// 与 Rust 的本地 HTML 预览协议保持一致。
/** 原生窗口逻辑像素；CSS 坐标须乘 devicePixelRatio，再除以窗口 DPI 缩放。 */
export interface Bounds {
  x: number
  y: number
  width: number
  height: number
}

export type BrowserErrorKind = "dns" | "tls" | "failed"

export interface BrowserErrorInfo {
  kind: BrowserErrorKind
  message: string
  url: string | null
}

export interface BrowserTabState {
  tabId: string
  ownerWindow: string
  /** Last committed URL ("" until the first document commits). */
  url: string
  /** URL the last navigation asked for. */
  requestedUrl: string
  title: string
  loading: boolean
  error: BrowserErrorInfo | null
}

export interface BrowserCapabilities {
  docGuest: boolean
}

export type DocMode = "safe" | "dynamic"

export type DocResetReason = "newer" | "changed"

/** Why a guest fell back to safe mode on its own: `path` (relative to the
 *  root) was found newer than the approval, or different from what had been
 *  served since it. */
export interface DocReset {
  path: string
  reason: DocResetReason
}

/** `browser://doc-state`: mode and status of one document guest. */
export interface DocGuestState {
  tabId: string
  mode: DocMode
  /** Absolute directory every request is confined to. */
  root: string
  /** Absolute path of the document. */
  entry: string
  /** The document's URL inside the guest. */
  url: string
  reset: DocReset | null
}

/** The last frame of a page, returned by a hide-with-freeze: the placeholder
 *  paints it while the surface is hidden under an overlay. */
export interface FrozenFrame {
  mime: string
  /** Base64 of the encoded image. */
  data: string
  width: number
  height: number
}

export interface BrowserClosedPayload {
  tabId: string
}

export const BROWSER_STATE_EVENT = "browser://state"
export const BROWSER_CLOSED_EVENT = "browser://closed"
export const BROWSER_NAVIGATION_BLOCKED_EVENT = "browser://navigation-blocked"
export const BROWSER_DOC_STATE_EVENT = "browser://doc-state"

export type NavigationBlockReason = "scheme" | "external" | "download"

/** `browser://navigation-blocked`: a top-level navigation a tab attempted
 *  was refused by policy; the tab itself is unchanged. */
export interface BrowserNavigationBlockedPayload {
  tabId: string
  url: string
  reason: NavigationBlockReason
}
