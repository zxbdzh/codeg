import { useSyncExternalStore } from "react"

import { browserClose } from "./browser-api"
import type {
  BrowserTabState,
  DocGuestState,
  NavigationBlockReason,
} from "./types"
import { buildFileTabId } from "@/lib/file-tab-id"
import { isDesktop } from "@/lib/transport"

type Listener = () => void

const states = new Map<string, BrowserTabState>()
const listeners = new Set<Listener>()

// Backend ids whose surface this document has asked the backend to create,
// each with the token of the claim that asked. The surface host consults it
// so a StrictMode double effect or a re-mount of the same tab never asks
// twice: the webview lives as long as the tab record, not as long as the host
// component. Released together with the state, which is what lets a suspended
// tab be brought back through the same host.
//
// The token exists because `browser_open_tab` is a round trip: by the time it
// answers, the tab may have been closed (claim released) or shown again
// (claim re-taken). A holder whose token is no longer the current one owns a
// surface nobody is going to use, and must close it — otherwise the native
// webview stays painted over the workspace with no tab behind it.
const createdSurfaces = new Map<string, number>()
let nextClaimToken = 0

/** Claim the right to create a surface; null when someone already holds it. */
export function claimSurfaceCreation(backendTabId: string): number | null {
  if (createdSurfaces.has(backendTabId)) return null
  nextClaimToken += 1
  createdSurfaces.set(backendTabId, nextClaimToken)
  return nextClaimToken
}

/** Whether `token` is still the live claim for this tab. */
export function surfaceClaimIsCurrent(
  backendTabId: string,
  token: number
): boolean {
  return createdSurfaces.get(backendTabId) === token
}

/** Whether anyone currently holds the claim for this tab. */
export function hasSurfaceClaim(backendTabId: string): boolean {
  return createdSurfaces.has(backendTabId)
}

export function forgetSurfaceCreation(backendTabId: string): void {
  createdSurfaces.delete(backendTabId)
}

// How each tab's latest `browser_open_tab` stands, keyed like the tab state:
// on its way, or refused. Kept here rather than in the host that asked,
// because the host on screen when the answer arrives need not be that one —
// the person can switch away and back while a remote tab's tunnel is still
// being opened, and a refusal heard only by the host that went away would
// leave the one now showing the tab with nothing to say. A refusal stays
// until the tab asks again.
export type BrowserCreateOutcome =
  | { kind: "pending" }
  | { kind: "failed"; error: unknown }

const createOutcomes = new Map<string, BrowserCreateOutcome>()

const CREATE_PENDING: BrowserCreateOutcome = { kind: "pending" }

export function markBrowserCreatePending(key: string): void {
  if (createOutcomes.get(key) === CREATE_PENDING) return
  createOutcomes.set(key, CREATE_PENDING)
  notify()
}

/** The create answered: with the error it was refused with, or none. */
export function settleBrowserCreate(
  key: string,
  refusal?: { error: unknown }
): void {
  if (refusal) createOutcomes.set(key, { kind: "failed", error: refusal.error })
  else if (!createOutcomes.delete(key)) return
  notify()
}

/** Forget a refusal, so the tab's next host asks again. */
export function clearBrowserCreateFailure(key: string): void {
  if (createOutcomes.get(key)?.kind !== "failed") return
  createOutcomes.delete(key)
  notify()
}

export function getBrowserCreateOutcome(
  key: string
): BrowserCreateOutcome | null {
  return createOutcomes.get(key) ?? null
}

export function useBrowserCreateOutcome(
  key: string | null
): BrowserCreateOutcome | null {
  return useSyncExternalStore(
    subscribeBrowserTabs,
    () => (key ? (createOutcomes.get(key) ?? null) : null),
    getServerSnapshot
  )
}

// One promise chain per backend tab id, so the create and destroy calls for
// an id happen in the order they were issued.
//
// A backend tab id is reused across generations: a suspended tab is released
// and, when the user comes back to it, created again under the SAME id. Both
// commands are round trips, and without this the backend could run them in
// either order — a close issued for generation 1 arriving after generation 2
// had registered would destroy the live surface and leave a tab that believes
// it is loaded showing nothing.
const surfaceOps = new Map<string, Promise<unknown>>()

export function runSurfaceOp<T>(
  backendTabId: string,
  op: () => Promise<T>
): Promise<T> {
  const previous = surfaceOps.get(backendTabId)
  // With nothing in flight the call goes out now — a decision to close a
  // surface should not wait for a microtask. Otherwise it queues, and runs
  // whether the previous op resolved or rejected: a failed close must not
  // stall every later operation on this tab.
  const next = previous ? previous.then(op, op) : op()
  const settled = next.then(
    () => {},
    () => {}
  )
  surfaceOps.set(backendTabId, settled)
  // Drop the chain once it drains, so a long session does not keep an entry
  // for every tab id it has ever seen.
  void settled.then(() => {
    if (surfaceOps.get(backendTabId) === settled) {
      surfaceOps.delete(backendTabId)
    }
  })
  return next
}

// How many of each tab's hosts are SHOWING its surface right now — told the
// backend "visible" and not taken it back. Not the same as mounted: the file
// column keeps its host mounted but CSS-hidden under a full-page route, while
// the transcript's side panel over that route shows the same tab. Whether a
// host may hide the page, or must leave it to the one showing it, is this.
const showingHosts = new Map<string, number>()

export function markBrowserHostShowing(key: string, showing: boolean): void {
  const count = (showingHosts.get(key) ?? 0) + (showing ? 1 : -1)
  if (count > 0) showingHosts.set(key, count)
  else showingHosts.delete(key)
}

export function browserHostsShowing(key: string): number {
  return showingHosts.get(key) ?? 0
}

function notify(): void {
  for (const listener of [...listeners]) listener()
}

/** Workspace tab id for a backend tab id. */
export function browserWorkspaceTabId(backendTabId: string): string {
  return buildFileTabId({ kind: "browser", id: backendTabId })
}

export function getBrowserTabState(
  workspaceTabId: string
): BrowserTabState | null {
  return states.get(workspaceTabId) ?? null
}

/** Replace a tab's state (identity changes only when the payload does). */
export function setBrowserTabState(state: BrowserTabState): void {
  const key = browserWorkspaceTabId(state.tabId)
  const previous = states.get(key)
  if (previous && shallowEqualState(previous, state)) return
  states.set(key, state)
  notify()
}

export function removeBrowserTabState(workspaceTabId: string): void {
  const hadNotice = notices.delete(workspaceTabId)
  const hadDoc = docStates.delete(workspaceTabId)
  showingHosts.delete(workspaceTabId)
  const hadCreate = createOutcomes.delete(workspaceTabId)
  if (states.delete(workspaceTabId) || hadNotice || hadDoc || hadCreate)
    notify()
}

// Mode and status of document guests (`browser://doc-state`), keyed like the
// tab state. Separate from it because it changes on its own schedule — the
// user's mode choice, a fall-back to safe mode — and carries no page state.
const docStates = new Map<string, DocGuestState>()

export function setDocGuestState(doc: DocGuestState): void {
  const key = browserWorkspaceTabId(doc.tabId)
  const previous = docStates.get(key)
  if (previous && JSON.stringify(previous) === JSON.stringify(doc)) return
  docStates.set(key, doc)
  notify()
}

export function getDocGuestState(workspaceTabId: string): DocGuestState | null {
  return docStates.get(workspaceTabId) ?? null
}

/** Live document-guest state for one tab, or null for a tab that is not a
 *  document (or before its first `browser://doc-state`). */
export function useDocGuestState(
  workspaceTabId: string | null
): DocGuestState | null {
  return useSyncExternalStore(
    subscribeBrowserTabs,
    () => (workspaceTabId ? (docStates.get(workspaceTabId) ?? null) : null),
    getServerSnapshot
  )
}

export function subscribeBrowserTabs(listener: Listener): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function getServerSnapshot(): null {
  return null
}

/** Live state for one tab, or null before its first `browser://state`. */
export function useBrowserTabState(
  workspaceTabId: string | null
): BrowserTabState | null {
  return useSyncExternalStore(
    subscribeBrowserTabs,
    () => (workspaceTabId ? (states.get(workspaceTabId) ?? null) : null),
    getServerSnapshot
  )
}

// 缓存与原生视图一起释放，并让关闭排在正在进行的视图操作之后。
export function releaseBrowserTab(workspaceTabId: string): void {
  removeBrowserTabState(workspaceTabId)
  const backendId = decodeURIComponent(workspaceTabId.slice("browser:".length))
  forgetSurfaceCreation(backendId)
  if (isDesktop()) {
    void runSurfaceOp(backendId, () => browserClose(backendId)).catch(() => {})
  }
}

export type BrowserTabNotice = {
  kind: "navigation-blocked"
  url: string
  reason: NavigationBlockReason
}

const notices = new Map<string, BrowserTabNotice>()

export function setBrowserTabNotice(
  workspaceTabId: string,
  notice: BrowserTabNotice | null
): void {
  if (notice) notices.set(workspaceTabId, notice)
  else if (!notices.delete(workspaceTabId)) return
  notify()
}

export function useBrowserTabNotice(
  workspaceTabId: string | null
): BrowserTabNotice | null {
  return useSyncExternalStore(
    subscribeBrowserTabs,
    () => (workspaceTabId ? (notices.get(workspaceTabId) ?? null) : null),
    getServerSnapshot
  )
}

export function resetBrowserTabStoreForTests(): void {
  states.clear()
  notices.clear()
  docStates.clear()
  listeners.clear()
  createdSurfaces.clear()
  surfaceOps.clear()
  showingHosts.clear()
  createOutcomes.clear()
}

function shallowEqualState(a: BrowserTabState, b: BrowserTabState): boolean {
  const keys = Object.keys(a) as (keyof BrowserTabState)[]
  if (keys.length !== Object.keys(b).length) return false
  for (const key of keys) {
    const x = a[key]
    const y = b[key]
    if (x === y) continue
    // Nested fields (`error`, `agentGrant`) are rebuilt by the deserializer
    // on every event, so identity says nothing about them; compare them
    // structurally. Deliberately by shape rather than by naming the fields:
    // the third one to be added would otherwise make every `browser://state`
    // look like a change, and a loading page emits a lot of them.
    if (x && y && typeof x === "object" && typeof y === "object") {
      if (JSON.stringify(x) === JSON.stringify(y)) continue
    }
    return false
  }
  return true
}
