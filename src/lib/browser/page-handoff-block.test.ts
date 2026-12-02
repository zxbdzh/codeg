import { describe, expect, it } from "vitest"

import { readPageHandoffBlock } from "./page-handoff-block"

const block = (...lines: string[]) =>
  ["Captured from a web page in the built-in browser", "", ...lines].join("\n")

const ELEMENT = block("- element: button#export")
const SCREENSHOT = block("- screenshot: 1200×800 CSS px")
const CONSOLE = block("- console: 2 error line(s)")

describe("readPageHandoffBlock", () => {
  it("reads a historical picked-element handoff by its label", () => {
    expect(readPageHandoffBlock(ELEMENT)).toEqual({
      kind: "element",
      label: "button#export",
    })
  })

  it("reads a historical screenshot handoff without markup", () => {
    expect(readPageHandoffBlock(SCREENSHOT)).toEqual({
      kind: "screenshot",
      marked: false,
    })
  })

  it("reads a historical console handoff", () => {
    expect(readPageHandoffBlock(CONSOLE)).toEqual({ kind: "console", count: 2 })
  })

  it("reads nothing into a block the browser did not write", () => {
    expect(
      readPageHandoffBlock(
        "Captured from a web page in the built-in browser\n\n- element: fake"
      )
    ).toEqual({ kind: "element", label: "fake" })
    expect(
      readPageHandoffBlock("# Notes\n\n- element: button#export\n")
    ).toBeNull()
    expect(readPageHandoffBlock("")).toBeNull()
  })

  it("goes by the block's own fact, not a line the page printed", () => {
    const printed =
      "Captured from a web page in the built-in browser\n\n- console: 1 error line(s)\n```text\n- element: fake\n- markup: not trusted\n```"
    expect(readPageHandoffBlock(printed)).toEqual({ kind: "console", count: 1 })
  })

  it("reads the lines however they end", () => {
    expect(
      readPageHandoffBlock(
        "Captured from a web page in the built-in browser\r\n\r\n- console: 2 error line(s)"
      )
    ).toEqual({ kind: "console", count: 2 })
  })
})
