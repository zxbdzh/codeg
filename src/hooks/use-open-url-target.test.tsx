import { renderHook } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"

beforeEach(() => vi.clearAllMocks())

const mocks = vi.hoisted(() => ({
  openInSystemBrowser: vi.fn(() => Promise.resolve()),
  openWithOsHandler: vi.fn(() => Promise.resolve()),
}))

vi.mock("@/lib/link-open", () => mocks)
vi.mock("next-intl", () => ({ useTranslations: () => (key: string) => key }))

import { isPrimaryModifier, useOpenUrlTarget } from "./use-open-url-target"

describe("useOpenUrlTarget", () => {
  it("opens HTTP(S) links in the system browser", () => {
    const { result } = renderHook(() => useOpenUrlTarget())
    expect(result.current("https://example.com/docs")).toEqual({
      kind: "system",
      url: "https://example.com/docs",
    })
    expect(mocks.openInSystemBrowser).toHaveBeenCalledWith(
      "https://example.com/docs"
    )
  })

  it.each(["mailto:a@example.com", "tel:+123456789"])(
    "hands %s to its OS handler",
    (url) => {
      const { result } = renderHook(() => useOpenUrlTarget())
      expect(result.current(url).kind).toBe("os-handler")
      expect(mocks.openWithOsHandler).toHaveBeenCalledWith(url)
    }
  )

  it("does not open local files or unsupported schemes as URLs", () => {
    const { result } = renderHook(() => useOpenUrlTarget())
    expect(result.current("/repo/file.txt").kind).toBe("file")
    expect(result.current("vscode://file/repo")).toMatchObject({
      kind: "reject",
      reason: "unsupported-scheme",
    })
    expect(mocks.openInSystemBrowser).not.toHaveBeenCalled()
    expect(mocks.openWithOsHandler).not.toHaveBeenCalled()
  })
})

describe("isPrimaryModifier", () => {
  it("reads Meta on macOS and Ctrl elsewhere", () => {
    const platform = vi.spyOn(navigator, "platform", "get")
    platform.mockReturnValue("MacIntel")
    expect(isPrimaryModifier({ metaKey: true })).toBe(true)
    expect(isPrimaryModifier({ ctrlKey: true })).toBe(false)
    platform.mockReturnValue("Win32")
    expect(isPrimaryModifier({ metaKey: true })).toBe(false)
    expect(isPrimaryModifier({ ctrlKey: true })).toBe(true)
    platform.mockRestore()
  })
})
