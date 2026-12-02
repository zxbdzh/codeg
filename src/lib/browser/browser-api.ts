// 原生 HTML 预览属于当前桌面窗口，命令只交给本机 shell。
import { getShellTransport, isDesktop } from "@/lib/transport"

import type {
  Bounds,
  BrowserCapabilities,
  BrowserTabState,
  DocGuestState,
  DocMode,
  FrozenFrame,
} from "./types"

const UNAVAILABLE: BrowserCapabilities = { docGuest: false }
let capabilitiesPromise: Promise<BrowserCapabilities> | null = null
let resolvedCapabilities: BrowserCapabilities | null = null

export function browserCapabilities(): Promise<BrowserCapabilities> {
  if (!isDesktop()) return Promise.resolve(UNAVAILABLE)
  capabilitiesPromise ??= getShellTransport()
    .call<BrowserCapabilities>("browser_capabilities", {})
    .then((caps) => (resolvedCapabilities = caps))
    .catch(() => {
      capabilitiesPromise = null
      return UNAVAILABLE
    })
  return capabilitiesPromise
}

export function browserCapabilitiesSnapshot(): BrowserCapabilities | null {
  return resolvedCapabilities
}

export interface OpenDocGuestParams {
  tabId: string
  /** Absolute path of the HTML file. */
  path: string
  /** Directory to confine the document to (the owning workspace folder);
   *  null = the file's own directory. */
  root: string | null
  bounds: Bounds
  background?: boolean
}

export interface DocGuestOpenResult {
  state: BrowserTabState
  doc: DocGuestState
}

/** Show a local HTML file through a document guest (see the Rust
 *  `doc_guest` module): an embedded surface registered like a tab's, whose
 *  requests the backend answers from the file's folder. */
export function browserDocOpen(
  params: OpenDocGuestParams
): Promise<DocGuestOpenResult> {
  return getShellTransport().call<DocGuestOpenResult>("browser_doc_open", {
    tabId: params.tabId,
    path: params.path,
    root: params.root,
    bounds: params.bounds,
    background: params.background ?? false,
  })
}

/** Switch a document guest between safe and dynamic mode; the guest reloads
 *  so the new policy travels with the document. */
export function browserDocSetMode(
  tabId: string,
  mode: DocMode
): Promise<DocGuestState> {
  return getShellTransport().call<DocGuestState>("browser_doc_set_mode", {
    tabId,
    mode,
  })
}

export function browserDocState(tabId: string): Promise<DocGuestState> {
  return getShellTransport().call<DocGuestState>("browser_doc_state", {
    tabId,
  })
}

export function browserClose(tabId: string): Promise<void> {
  return getShellTransport().call<void>("browser_close", { tabId })
}

export function browserSetBounds(tabId: string, bounds: Bounds): Promise<void> {
  return getShellTransport().call<void>("browser_set_bounds", {
    tabId,
    bounds,
  })
}

/**
 * Show or hide a tab's surface. Hiding with `freeze` asks for the frame the
 * page shows at that moment, to paint in the placeholder while an overlay is
 * open over it; `null` when the platform cannot provide one in time.
 */
export function browserSetVisible(
  tabId: string,
  visible: boolean,
  handoffFocus = false,
  freeze = false
): Promise<FrozenFrame | null> {
  return getShellTransport()
    .call<FrozenFrame | null | undefined>("browser_set_visible", {
      tabId,
      visible,
      handoffFocus,
      freeze,
    })
    .then((frame) => frame ?? null)
}

/**
 * The frame a tab's surface shows right now, without touching its visibility.
 *
 * Taken BEFORE an overlay hide so the placeholder can paint the still while
 * the native view is still up and hiding it: hide first and the placeholder
 * is blank for the length of a round trip, which is seen as a flash. `null`
 * when there is no frame to be had — a hidden or windowed surface, or a
 * capture that did not come back in time.
 */
export function browserFreezeFrame(tabId: string): Promise<FrozenFrame | null> {
  return getShellTransport()
    .call<FrozenFrame | null | undefined>("browser_freeze_frame", { tabId })
    .then((frame) => frame ?? null)
}

export function browserReload(tabId: string): Promise<void> {
  return getShellTransport().call<void>("browser_reload", { tabId })
}
