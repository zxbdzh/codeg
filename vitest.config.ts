import { defineConfig } from "vitest/config"
import react from "@vitejs/plugin-react"
import path from "node:path"

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      // The package ships an ESM file but its declared CJS main is absent.
      // Vite needs the concrete module when a real TerminalView is imported.
      "@xterm/addon-ligatures": path.resolve(
        __dirname,
        "./node_modules/@xterm/addon-ligatures/lib/addon-ligatures.mjs"
      ),
      "@": path.resolve(__dirname, "./src"),
    },
  },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["./src/test-setup.ts"],
    // Node 22+ 内置了 webstorage 全局。没给 --localstorage-file 时 `localStorage`
    // 的值是 undefined，但它仍挂在 globalThis 上作为自有属性，会遮蔽 jsdom 注入
    // 的实现（连 window.localStorage 一起变成 undefined），于是所有依赖
    // localStorage 的测试整片失败。关掉这个实验特性，让 jsdom 正常接管；
    // 老版本 Node 不认识该选项，因此按主版本号判断。
    execArgv:
      Number(process.versions.node.split(".")[0]) >= 22
        ? ["--no-experimental-webstorage"]
        : undefined,
    include: ["src/**/*.{test,spec}.{ts,tsx}"],
    exclude: ["node_modules", "out", ".next", "src-tauri"],
    coverage: {
      provider: "v8",
      reporter: ["text", "html"],
      include: ["src/**/*.{ts,tsx}"],
      exclude: [
        "node_modules/",
        ".next/**",
        "out/**",
        "src/test-setup.ts",
        "**/*.test.{ts,tsx}",
        "**/*.spec.{ts,tsx}",
        "**/*.config.*",
        "**/*.d.ts",
        "src-tauri/**",
      ],
    },
  },
})
