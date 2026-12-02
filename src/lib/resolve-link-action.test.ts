import { describe, expect, it, vi } from "vitest"

import { resolveLinkAction } from "./resolve-link-action"

const mode = vi.hoisted(() => ({ desktop: true, remote: false, server: "" }))
vi.mock("@/lib/transport", () => ({
  isDesktop: () => mode.desktop,
  isRemoteDesktopMode: () => mode.remote,
  getServerBaseUrl: () => mode.server,
}))

describe("resolveLinkAction", () => {
  it("classifies local paths for the file opener", () => {
    expect(resolveLinkAction("/repo/a.ts:12")).toEqual({
      kind: "file",
      target: { path: "/repo/a.ts", line: 12 },
    })
  })

  it.each(["mailto:a@example.com", "tel:+123456789"])(
    "routes %s to the OS handler",
    (url) => {
      expect(resolveLinkAction(url)).toMatchObject({ kind: "os-handler" })
    }
  )

  it.each(["vscode://file/x", "javascript:alert(1)", "src/main.rs"])(
    "rejects unsupported target %s",
    (url) => {
      expect(resolveLinkAction(url)).toMatchObject({
        kind: "reject",
        reason: "unsupported-scheme",
      })
    }
  )

  it("rejects empty input", () => {
    expect(resolveLinkAction("  ")).toMatchObject({
      kind: "reject",
      reason: "empty",
    })
  })

  it.each([
    [true, "https://192.168.1.9", "http://127.0.0.1:3000", "reject"],
    [true, "https://192.168.1.9", "http://192.168.1.8:3000", "reject"],
    [true, "https://192.168.1.9", "http://192.168.1.9:3000", "system"],
    [true, "http://127.0.0.1:4000", "//localhost:3000", "reject"],
    [true, "https://server.example.com", "https://example.com", "system"],
    [false, "https://server.example.com", "http://localhost:3000", "system"],
    [false, "http://localhost:4000", "http://127.0.0.1:3000", "system"],
    [
      false,
      "http://localhost:4000",
      "https://[::ffff:127.0.0.1]:3000",
      "system",
    ],
    [false, "https://server.example.com", "https://example.com", "system"],
  ] as const)(
    "uses safe link routing (remote desktop=%s, server=%s, URL=%s)",
    (desktop, server, url, kind) => {
      Object.assign(mode, { desktop, remote: desktop, server })
      try {
        const action = resolveLinkAction(url)
        expect(action.kind).toBe(kind)
        if (kind === "reject")
          expect(action).toMatchObject({ reason: "remote-address" })
      } finally {
        Object.assign(mode, { desktop: true, remote: false, server: "" })
      }
    }
  )

  it.each([
    ["https://example.com/x", "https://example.com/x"],
    ["http://localhost:3000/", "http://localhost:3000/"],
    ["//example.com/x", "https://example.com/x"],
  ])("routes %s to the system browser", (input, url) => {
    expect(resolveLinkAction(input)).toEqual({ kind: "system", url })
  })
})
