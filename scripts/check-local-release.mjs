#!/usr/bin/env node

import { execFileSync } from "node:child_process"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { pathToFileURL } from "node:url"
import process from "node:process"

export function validateReleaseTag(tag, versions) {
  if (!/^v\d+\.\d+\.\d+-local\.\d+$/.test(tag)) {
    throw new Error("tag must match v<major>.<minor>.<patch>-local.<number>")
  }
  if (new Set(Object.values(versions)).size !== 1) {
    throw new Error(
      "tauri.conf.json, package.json, and Cargo.toml versions differ"
    )
  }
  if (`v${versions.tauri}` !== tag) {
    throw new Error("tag does not exactly match the application version")
  }
}

export function assertAncestor(commit, baseRef, cwd = process.cwd()) {
  if (!/^[0-9a-f]{40,64}$/i.test(commit)) {
    throw new Error("release commit must be a full Git SHA")
  }
  try {
    execFileSync("git", ["merge-base", "--is-ancestor", commit, baseRef], {
      cwd,
      stdio: "ignore",
    })
  } catch {
    throw new Error(`release commit is not an ancestor of ${baseRef}`)
  }
}

function readVersions() {
  const tauri = JSON.parse(
    readFileSync("src-tauri/tauri.conf.json", "utf8")
  ).version
  const packageJson = JSON.parse(readFileSync("package.json", "utf8")).version
  const cargo = readFileSync("src-tauri/Cargo.toml", "utf8")
  const cargoVersion = cargo.match(
    /^\[package\]\r?\n(?:(?!^\[)[\s\S])*?^version\s*=\s*"([^"]+)"\s*$/m
  )?.[1]
  if (!cargoVersion)
    throw new Error("could not read [package].version from Cargo.toml")
  return { tauri, package: packageJson, cargo: cargoVersion }
}

function main(argv) {
  let tag
  let ancestor
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--tag" && argv[i + 1]) tag = argv[++i]
    else if (argv[i] === "--assert-ancestor" && argv[i + 1])
      ancestor = argv[++i]
    else throw new Error(`unknown or incomplete argument: ${argv[i]}`)
  }
  if (!tag) throw new Error("--tag is required")
  validateReleaseTag(tag, readVersions())
  if (ancestor) assertAncestor(ancestor, "origin/local/core")
  console.log(
    `Validated local release ${tag}${ancestor ? " and local/core ancestry" : ""}`
  )
}

if (
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href === import.meta.url
) {
  try {
    main(process.argv.slice(2))
  } catch (error) {
    console.error(`[local-release-check] ${error.message}`)
    process.exitCode = 1
  }
}
