import assert from "node:assert/strict"
import { execFileSync } from "node:child_process"
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import process from "node:process"
import test from "node:test"
import { assertAncestor, validateReleaseTag } from "./check-local-release.mjs"

const versions = {
  tauri: "0.50.2-local.1",
  package: "0.50.2-local.1",
  cargo: "0.50.2-local.1",
}

test("accepts matching local tag and package versions", () => {
  assert.doesNotThrow(() => validateReleaseTag("v0.50.2-local.1", versions))
})

test("rejects official tags", () => {
  assert.throws(() => validateReleaseTag("v0.50.2", versions), /must match/)
})

test("rejects a local tag that differs from the app version", () => {
  assert.throws(
    () => validateReleaseTag("v0.50.2-local.2", versions),
    /does not exactly match/
  )
})

test("rejects inconsistent package versions", () => {
  assert.throws(
    () =>
      validateReleaseTag("v0.50.2-local.1", { ...versions, cargo: "0.50.2" }),
    /versions differ/
  )
})

test("reads the Cargo package version with CRLF line endings", () => {
  const root = mkdtempSync(join(tmpdir(), "codeg-release-version-"))
  const project = join(root, "project")
  try {
    mkdirSync(join(project, "src-tauri"), { recursive: true })
    writeFileSync(
      join(project, "src-tauri/tauri.conf.json"),
      JSON.stringify({ version: versions.tauri })
    )
    writeFileSync(
      join(project, "package.json"),
      JSON.stringify({ version: versions.package })
    )
    writeFileSync(
      join(project, "src-tauri/Cargo.toml"),
      `[package]\r\nname = "codeg"\r\nversion = "${versions.cargo}"\r\n\r\n[lib]\r\nversion = "ignored"\r\n`
    )
    const script = fileURLToPath(
      new URL("./check-local-release.mjs", import.meta.url)
    )
    assert.match(
      execFileSync(process.execPath, [script, "--tag", "v0.50.2-local.1"], {
        cwd: project,
        encoding: "utf8",
      }),
      /Validated local release/
    )
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
})

test("requires the release commit to be an ancestor of local/core", () => {
  const repo = mkdtempSync(join(tmpdir(), "codeg-local-release-"))
  const git = (...args) =>
    execFileSync("git", args, { cwd: repo, stdio: "ignore" })
  try {
    git("init", "-q")
    git("config", "user.name", "Local Release Test")
    git("config", "user.email", "local-release-test@example.invalid")
    git("commit", "--allow-empty", "-qm", "release")
    const baseCommit = execFileSync("git", ["rev-parse", "HEAD"], {
      cwd: repo,
      encoding: "utf8",
    }).trim()
    git("branch", "local/core")
    assert.doesNotThrow(() =>
      assertAncestor(baseCommit, "refs/heads/local/core", repo)
    )

    git("checkout", "-q", "--orphan", "unrelated")
    git("commit", "--allow-empty", "-qm", "unrelated")
    const unrelatedCommit = execFileSync("git", ["rev-parse", "HEAD"], {
      cwd: repo,
      encoding: "utf8",
    }).trim()
    assert.throws(
      () => assertAncestor(unrelatedCommit, "refs/heads/local/core", repo),
      /not an ancestor/
    )
  } finally {
    rmSync(repo, { recursive: true, force: true })
  }
})
