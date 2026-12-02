"use client"

import { useState } from "react"
import { Check, File, Globe, PanelsTopLeft, X } from "lucide-react"
import { useTranslations } from "next-intl"
import { AgentIcon } from "@/components/agent-icon"
import { ConversationStatusDot } from "@/components/conversations/conversation-status-dot"
import { Button } from "@/components/ui/button"
import {
  Drawer,
  DrawerContent,
  DrawerHeader,
  DrawerTitle,
} from "@/components/ui/drawer"
import type { TabItem } from "@/contexts/tab-context"
import { useTabActions, useTabStore } from "@/contexts/tab-context"
import { useWorkbenchRoute } from "@/contexts/workbench-route-context"
import {
  useWorkspaceActions,
  useWorkspaceFileTabs,
  useWorkspaceView,
} from "@/contexts/workspace-context"
import { useVisibleConversationTabs } from "@/stores/tab-store"
import { useAwaitingAnswer } from "@/hooks/use-conversation-attention"
import { useHistoryBackDismiss } from "@/hooks/use-history-back-dismiss"
import { cn } from "@/lib/utils"
import { BLANK_PAGE_URL } from "@/lib/browser/browser-url"
import { WAITING_FOREGROUND } from "./conversation-waiting-style"

/** 手机不挂载桌面 Tab 栏，用独立入口切换已打开内容，不依赖悬停或快捷键。 */
export function MobileTabSwitcher() {
  const t = useTranslations("Folder.mobileTabs")
  const tTabs = useTranslations("Folder.tabs")
  const tQuickActions = useTranslations("Folder.statusBar.quickActions")
  const [open, setOpen] = useState(false)
  const tabs = useVisibleConversationTabs()
  const activeTabId = useTabStore((state) => state.activeTabId)
  const { switchTab, closeTab } = useTabActions()
  const { fileTabs, activeFileTabId } = useWorkspaceFileTabs()
  const { mode, activePane } = useWorkspaceView()
  const {
    switchFileTab,
    closeFileTab,
    activateConversationPane,
    openBrowserTab,
  } = useWorkspaceActions()
  const { isConversations, openConversations } = useWorkbenchRoute()
  const conversationVisible =
    mode === "conversation" || activePane === "conversation"
  const count = tabs.length + fileTabs.length
  const openBrowser = () => {
    // 手机没有桌面标签栏的“+”，即使尚无文件标签也必须保留创建入口。
    openConversations()
    openBrowserTab(BLANK_PAGE_URL)
    setOpen(false)
  }
  useHistoryBackDismiss(open, () => setOpen(false))

  return (
    <Drawer
      open={open}
      onOpenChange={setOpen}
      swipeDirection="down"
      disablePointerDismissal={false}
    >
      <Button
        variant="ghost"
        size="icon"
        className="relative size-10 shrink-0 touch-manipulation"
        onClick={() => setOpen(true)}
        aria-label={t("open", { count })}
        title={t("title")}
        aria-haspopup="dialog"
        aria-expanded={open}
      >
        <PanelsTopLeft className="size-4" />
        {count > 0 && (
          <span className="absolute right-0.5 top-0.5 min-w-3.5 rounded bg-background px-0.5 text-[10px] leading-3.5 tabular-nums">
            {count > 99 ? "99+" : count}
          </span>
        )}
      </Button>
      <DrawerContent
        className="max-h-[80dvh] overflow-hidden p-0"
        closeButtonClassName="top-2 right-2 size-10"
      >
        <DrawerHeader className="shrink-0 border-b px-4 py-3">
          <DrawerTitle>{t("title")}</DrawerTitle>
        </DrawerHeader>
        <div className="min-h-0 min-w-0 overflow-y-auto overscroll-contain p-2">
          {count === 0 && (
            <p className="px-2 py-6 text-center text-sm text-muted-foreground">
              {t("empty")}
            </p>
          )}
          <button
            type="button"
            className="flex min-h-12 w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm touch-manipulation hover:bg-accent/60"
            onClick={openBrowser}
          >
            <Globe className="size-4 shrink-0" />
            <span className="min-w-0 flex-1">
              {tQuickActions("browserTab")}
            </span>
          </button>
          {tabs.length > 0 && (
            <div role="group" aria-label={t("conversations")}>
              <h3 className="px-2 py-2 text-xs font-medium text-muted-foreground">
                {t("conversations")}
              </h3>
              {tabs.map((tab) => (
                <ConversationTabRow
                  key={tab.id}
                  tab={tab}
                  selected={
                    isConversations &&
                    conversationVisible &&
                    tab.id === activeTabId
                  }
                  closeLabel={tTabs("closeConversationTab")}
                  onSelect={() => {
                    openConversations()
                    switchTab(tab.id)
                    activateConversationPane()
                    setOpen(false)
                  }}
                  onClose={() => closeTab(tab.id)}
                />
              ))}
            </div>
          )}
          {fileTabs.length > 0 && (
            <div role="group" aria-label={t("files")}>
              <h3 className="px-2 py-2 text-xs font-medium text-muted-foreground">
                {t("files")}
              </h3>
              {fileTabs.map((tab) => {
                const selected =
                  isConversations &&
                  !conversationVisible &&
                  tab.id === activeFileTabId
                return (
                  <div key={tab.id} className="flex min-w-0 items-center gap-1">
                    <button
                      type="button"
                      aria-current={selected ? "page" : undefined}
                      className={cn(
                        "flex min-h-12 min-w-0 flex-1 items-center gap-3 rounded-lg px-3 py-2 text-left text-sm touch-manipulation",
                        selected
                          ? "bg-accent text-accent-foreground"
                          : "hover:bg-accent/60"
                      )}
                      onClick={() => {
                        openConversations()
                        switchFileTab(tab.id)
                        setOpen(false)
                      }}
                    >
                      <File className="size-4 shrink-0" />
                      <span className="min-w-0 flex-1 truncate">
                        {tab.title}
                      </span>
                      {tab.kind === "file" && tab.isDirty && (
                        <span className="size-1.5 shrink-0 rounded-full bg-primary" />
                      )}
                      {selected && <Check className="size-4 shrink-0" />}
                    </button>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-11 shrink-0 touch-manipulation"
                      aria-label={`${tTabs("close")}: ${tab.title}`}
                      onClick={() => closeFileTab(tab.id)}
                    >
                      <X className="size-4" />
                    </Button>
                  </div>
                )
              })}
            </div>
          )}
        </div>
      </DrawerContent>
    </Drawer>
  )
}

function ConversationTabRow({
  tab,
  selected,
  closeLabel,
  onSelect,
  onClose,
}: {
  tab: TabItem
  selected: boolean
  closeLabel: string
  onSelect: () => void
  onClose: () => void
}) {
  const tSidebar = useTranslations("Folder.sidebar")
  // 手机没有悬停，桌面标签条和侧栏那种「紫点 + title 提示」在这里等于没有提示，
  // 所以把等待原因直接写成一行可见文案；判定仍走同一份 attention 数据。
  const awaiting = useAwaitingAnswer(tab.conversationId)
  const awaitingLabel = awaiting ? tSidebar(`statusAwaiting.${awaiting}`) : null
  return (
    <div className="flex min-w-0 items-center gap-1">
      <button
        type="button"
        aria-current={selected ? "page" : undefined}
        className={cn(
          "flex min-h-12 min-w-0 flex-1 items-center gap-3 rounded-lg px-3 py-2 text-left text-sm touch-manipulation",
          selected ? "bg-accent text-accent-foreground" : "hover:bg-accent/60"
        )}
        onClick={onSelect}
      >
        <AgentIcon agentType={tab.agentType} className="size-4 shrink-0" />
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="truncate">{tab.title}</span>
          {awaitingLabel && (
            // 种类落在 DOM 上，读屏和测试无需靠颜色区分三种等待。
            <span
              data-attention={awaiting ?? undefined}
              className={cn("truncate text-[11px]", WAITING_FOREGROUND)}
            >
              {awaitingLabel}
            </span>
          )}
        </span>
        {tab.status && (
          <ConversationStatusDot
            status={tab.status}
            attention={awaiting}
            title={awaitingLabel ?? undefined}
          />
        )}
        {selected && <Check className="size-4 shrink-0" />}
      </button>
      <Button
        variant="ghost"
        size="icon"
        className="size-11 shrink-0 touch-manipulation"
        aria-label={`${closeLabel}: ${tab.title}`}
        onClick={onClose}
      >
        <X className="size-4" />
      </Button>
    </div>
  )
}
