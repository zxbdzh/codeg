import { act, fireEvent, render, screen, within } from "@testing-library/react"
import { NextIntlClientProvider } from "next-intl"
import { useEffect, type PropsWithChildren } from "react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import {
  AcpConnectionsProvider,
  StaticConnectionStoreProvider,
  useAcpActions,
  useConnectionStore,
} from "@/contexts/acp-connections-context"
import type { ConnectionStoreApi } from "@/contexts/acp-connections-context"
import type { TabItem } from "@/contexts/tab-context"
import en from "@/i18n/messages/en.json"
import type { EventEnvelope } from "@/lib/types"
import type { EventStream } from "@/lib/transport/types"
import { MobileTabSwitcher } from "./mobile-tab-switcher"

const state = vi.hoisted(() => ({
  tabs: [] as TabItem[],
  activeTabId: "one",
  activePane: "conversation",
  fileTabs: [{ id: "file", title: "README.md", kind: "file", isDirty: true }],
  switchTab: vi.fn(),
  closeTab: vi.fn(),
  openConversations: vi.fn(),
  openBrowserTab: vi.fn(),
  activateConversationPane: vi.fn(),
  switchFileTab: vi.fn(),
  closeFileTab: vi.fn(),
  // conversationId -> 阻塞中的提示种类，模拟连接停在用户决策上
  awaiting: new Map<number, "permission" | "question" | "plan">(),
}))

const attach = vi.hoisted(() => vi.fn<EventStream["attach"]>())

vi.mock("@/lib/platform", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/platform")>()),
  getEventStream: () => ({ attach }),
}))
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  acpGetAgentStatus: vi.fn(async () => ({
    agent_type: "claude_code",
    enabled: true,
    available: true,
    installed_version: "1.0.0",
    host_tools_agent_mode: false,
    is_acp_adapter: true,
  })),
  acpFindConnectionForConversation: vi.fn(async () => null),
  acpConnect: vi.fn(async () => "test-connection"),
  acpDisconnect: vi.fn(async () => {}),
  acpTouchConnection: vi.fn(async () => true),
  acpGetSessionSnapshot: vi.fn(async () => null),
}))

vi.mock("@/contexts/active-folder-context", () => ({
  useActiveFolder: () => ({ activeFolder: { path: "/tmp/x", name: "x" } }),
}))

const attentionListeners = new Set<() => void>()
const fixtureStore: ConnectionStoreApi = {
  getConnection: () => undefined,
  getConnectPending: () => undefined,
  getConnectError: () => undefined,
  getActiveKey: () => null,
  subscribeKey: () => () => {},
  subscribeActiveKey: () => () => {},
  getAttention: () => state.awaiting,
  subscribeAttention: (listener) => {
    attentionListeners.add(listener)
    return () => attentionListeners.delete(listener)
  },
}

function notifyAttention() {
  attentionListeners.forEach((listener) => listener())
}

vi.mock("@/components/agent-icon", () => ({ AgentIcon: () => null }))
vi.mock("@/stores/tab-store", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/stores/tab-store")>()),
  useVisibleConversationTabs: () => state.tabs,
}))
vi.mock("@/contexts/tab-context", () => ({
  useTabStore: (select: (value: { activeTabId: string }) => unknown) =>
    select(state),
  useTabActions: () => ({
    switchTab: state.switchTab,
    closeTab: state.closeTab,
  }),
}))
vi.mock("@/contexts/workbench-route-context", () => ({
  useWorkbenchRoute: () => ({
    isConversations: true,
    openConversations: state.openConversations,
  }),
}))
vi.mock("@/contexts/workspace-context", () => ({
  useWorkspaceView: () => ({ mode: "fusion", activePane: state.activePane }),
  useWorkspaceFileTabs: () => ({
    fileTabs: state.fileTabs,
    activeFileTabId: state.fileTabs[0]?.id ?? null,
  }),
  useWorkspaceActions: () => state,
}))

function TestProviders({ children }: PropsWithChildren) {
  return (
    <NextIntlClientProvider locale="en" messages={en}>
      <StaticConnectionStoreProvider store={fixtureStore}>
        {children}
      </StaticConnectionStoreProvider>
    </NextIntlClientProvider>
  )
}

function setup() {
  render(
    <TestProviders>
      <MobileTabSwitcher />
    </TestProviders>
  )
  fireEvent.click(
    screen.getByRole("button", {
      name: `Switch tabs (${state.tabs.length + state.fileTabs.length})`,
    })
  )
}

describe("mobile open tabs", () => {
  beforeEach(() => {
    vi.clearAllMocks()
    attach.mockReturnValue({
      subscriptionId: "test-subscription",
      detach: vi.fn(),
    })
    state.awaiting.clear()
    attentionListeners.clear()
    state.activePane = "conversation"
    state.fileTabs = [
      { id: "file", title: "README.md", kind: "file", isDirty: true },
    ]
    state.tabs = ["one", "two"].map((id) => ({
      id,
      kind: "conversation",
      folderId: 1,
      conversationId: id === "one" ? 1 : 2,
      agentType: "codex",
      title: `Chat ${id}`,
      isPinned: true,
      // 等待与普通状态可以共存，有状态的会话行才会渲染圆点。
      status: id === "one" ? "in_progress" : "pending_review",
    }))
  })

  it("switches conversations directly without closing either conversation", () => {
    setup()
    expect(screen.getByRole("button", { name: "Chat one" })).toHaveAttribute(
      "aria-current",
      "page"
    )
    fireEvent.click(screen.getByRole("button", { name: "Chat two" }))
    expect(state.openConversations).toHaveBeenCalledOnce()
    expect(state.switchTab).toHaveBeenCalledExactlyOnceWith("two")
    expect(state.activateConversationPane).toHaveBeenCalledOnce()
    expect(state.closeTab).not.toHaveBeenCalled()
  })

  it("closes an explicit tab without switching it", () => {
    setup()
    fireEvent.click(
      screen.getByRole("button", { name: "Close conversation tab: Chat two" })
    )
    expect(state.closeTab).toHaveBeenCalledExactlyOnceWith("two")
    expect(state.switchTab).not.toHaveBeenCalled()
  })

  it("opens files through the existing workspace action", () => {
    setup()
    fireEvent.click(screen.getByRole("button", { name: "README.md" }))
    expect(state.switchFileTab).toHaveBeenCalledExactlyOnceWith("file")
    expect(state.closeFileTab).not.toHaveBeenCalled()
  })

  it("marks the active file rather than the hidden conversation", () => {
    state.activePane = "files"
    setup()
    expect(screen.getByRole("button", { name: "README.md" })).toHaveAttribute(
      "aria-current",
      "page"
    )
    expect(
      screen.getByRole("button", { name: "Chat one" })
    ).not.toHaveAttribute("aria-current")
  })

  it("uses the existing file close guard instead of switching the file", () => {
    setup()
    fireEvent.click(screen.getByRole("button", { name: "Close: README.md" }))
    expect(state.closeFileTab).toHaveBeenCalledExactlyOnceWith("file")
    expect(state.switchFileTab).not.toHaveBeenCalled()
  })

  it.each([false, true])(
    "opens a browser without existing file tabs (empty workspace: %s)",
    (emptyWorkspace) => {
      state.fileTabs = []
      if (emptyWorkspace) state.tabs = []
      setup()

      fireEvent.click(screen.getByRole("button", { name: "Open browser tab" }))

      expect(state.openConversations).toHaveBeenCalledOnce()
      expect(state.openBrowserTab).toHaveBeenCalledExactlyOnceWith(
        "about:blank"
      )
      expect(state.openConversations.mock.invocationCallOrder[0]).toBeLessThan(
        state.openBrowserTab.mock.invocationCallOrder[0]
      )
      expect(
        screen.getByRole("button", {
          name: `Switch tabs (${state.tabs.length})`,
        })
      ).toHaveAttribute("aria-expanded", "false")
      expect(state.closeTab).not.toHaveBeenCalled()
      expect(state.closeFileTab).not.toHaveBeenCalled()
    }
  )

  it.each([
    ["question", "Needs your answer"],
    ["permission", "Needs your permission"],
    ["plan", "Needs your approval"],
  ] as const)(
    "在抽屉里直接写明会话在等你（%s），而不是只留一个颜色点",
    (kind, label) => {
      state.awaiting.set(2, kind)
      setup()

      const row = within(screen.getByRole("button", { name: /^Chat two/ }))
      const waitingLabel = row.getByText(label)
      expect(waitingLabel).toHaveAttribute("data-attention", kind)
      expect(waitingLabel).toHaveClass(
        "text-violet-700",
        "dark:text-violet-300"
      )
      const waitingDot = row.getByTitle(label)
      expect(waitingDot).toHaveAttribute("data-attention", kind)
      expect(waitingDot).toHaveClass("bg-violet-500", "dark:bg-violet-400")
      expect(waitingDot).not.toHaveClass("bg-blue-500")
    }
  )

  it("普通运行和普通未读保持原有状态色，不显示等待文案", () => {
    setup()

    const running = screen.getByRole("button", { name: "Chat one" })
    const unread = screen.getByRole("button", { name: "Chat two" })
    expect(running.querySelector("span[aria-hidden=true]")).toHaveClass(
      "bg-yellow-400"
    )
    expect(unread.querySelector("span[aria-hidden=true]")).toHaveClass(
      "bg-blue-500"
    )
    expect(running.querySelector("[data-attention]")).toBeNull()
    expect(unread.querySelector("[data-attention]")).toBeNull()
  })

  it("会话处理完后等待标记随之消失", () => {
    state.awaiting.set(2, "question")
    render(
      <TestProviders>
        <MobileTabSwitcher />
      </TestProviders>
    )
    fireEvent.click(
      screen.getByRole("button", {
        name: `Switch tabs (${state.tabs.length + state.fileTabs.length})`,
      })
    )
    expect(screen.getByText("Needs your answer")).toBeTruthy()

    state.awaiting.delete(2)
    act(notifyAttention)
    expect(screen.queryByText("Needs your answer")).toBeNull()
  })

  it("真实连接进入错误状态后仍保留权限请求，但不再标记为待处理", async () => {
    const captured = {
      actions: null as ReturnType<typeof useAcpActions> | null,
      store: null as ReturnType<typeof useConnectionStore> | null,
    }
    function Probe() {
      const actions = useAcpActions()
      const store = useConnectionStore()
      useEffect(() => {
        captured.actions = actions
        captured.store = store
      }, [actions, store])
      return null
    }

    render(
      <NextIntlClientProvider locale="en" messages={en}>
        <AcpConnectionsProvider>
          <Probe />
          <MobileTabSwitcher />
        </AcpConnectionsProvider>
      </NextIntlClientProvider>
    )
    fireEvent.click(
      screen.getByRole("button", {
        name: `Switch tabs (${state.tabs.length + state.fileTabs.length})`,
      })
    )

    await act(async () => {
      await captured.actions!.connect(
        "conv-2-claude_code-42",
        "claude_code",
        "/tmp/x",
        "session-2",
        2
      )
    })
    const handlers = attach.mock.lastCall?.[2]
    expect(handlers).toBeDefined()
    if (!handlers) throw new Error("expected ACP event handlers")

    act(() => {
      handlers.onEvent({
        seq: 1,
        connection_id: "test-connection",
        type: "permission_request",
        request_id: "permission-2",
        tool_call: { toolCallId: "tool-2" },
        options: [],
      } as EventEnvelope)
    })
    const conversationButton = screen.getByRole("button", { name: /^Chat two/ })
    const row = within(conversationButton)
    expect(row.getByText("Needs your permission")).toHaveAttribute(
      "data-attention",
      "permission"
    )
    expect(row.getByText("Needs your permission")).toHaveClass(
      "text-violet-700",
      "dark:text-violet-300"
    )

    act(() => {
      handlers.onEvent({
        seq: 2,
        connection_id: "test-connection",
        type: "status_changed",
        status: "error",
      } as EventEnvelope)
    })

    expect(
      captured.store!.getConnection("conv-2-claude_code-42")
    ).toMatchObject({
      status: "error",
      pendingPermission: { request_id: "permission-2" },
    })
    expect(conversationButton.querySelector("[data-attention]")).toBeNull()
    expect(
      conversationButton.querySelector("span[aria-hidden=true]")
    ).toHaveClass("bg-blue-500")
    expect(conversationButton).not.toHaveClass("text-violet-700")
  })

  it("长标题下等待文案仍在，关闭按钮仍可点", () => {
    state.awaiting.set(1, "plan")
    state.tabs = state.tabs.map((tab) =>
      tab.id === "one"
        ? {
            ...tab,
            title: "修复 QuickPane 扩展面板的裁切与键盘遮挡问题".repeat(3),
          }
        : tab
    )
    setup()

    expect(screen.getByText("Needs your approval")).toBeTruthy()
    fireEvent.click(
      screen.getByRole("button", {
        name: /Close conversation tab: 修复 QuickPane/,
      })
    )
    expect(state.closeTab).toHaveBeenCalledWith("one")
    expect(state.switchTab).not.toHaveBeenCalled()
  })
})
