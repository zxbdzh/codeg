/**
 * Codeg 自有会话模式的档位 id。
 *
 * 必须与 `src-tauri/src/acp/codeg_mode.rs` 的 `CODEG_MODES` 同名同序：
 * 后端负责审批、文件围栏与提示词注入，前端只负责把这张表渲染成选项。
 * 新增档位时两边一起改，并补上 i18n 的 `codegMode<Id>` 文案。
 */
export const CODEG_MODE_IDS = ["standard", "unrestricted"] as const

export type CodegModeId = (typeof CODEG_MODE_IDS)[number]

/** 标准档在持久化里存 `null`，与后端 `normalize` 的约定一致；未知 id 也按标准档。 */
export function toStoredCodegMode(id: string): CodegModeId | null {
  if (id === "standard") return null
  return (CODEG_MODE_IDS as readonly string[]).includes(id)
    ? (id as CodegModeId)
    : null
}
