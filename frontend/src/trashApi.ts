import { api, HttpError } from "./types";

export type TrashSelection = { assets?: number[]; collections?: number[] };

export async function moveToTrash(selection: TrashSelection): Promise<void> {
  try {
    await api<void>("/api/trash/move", { method: "POST", body: JSON.stringify(selection) });
  } catch (error) {
    if (!(error instanceof HttpError) || error.status !== 404) throw error;
    // Older servers serve the same UI but lack both Trash routes.
    const trash = await fetch("/api/trash", { method: "HEAD", signal: AbortSignal.timeout(5000) })
      .catch(() => undefined);
    if (trash?.status === 404) {
      throw new Error("当前后端不支持回收站。请更新并重启后端，然后刷新页面。");
    }
    if (trash?.ok) {
      throw new Error("部分选中记录已不在库中，本次未移动任何记录。请刷新页面后重新选择。");
    }
    throw new Error("无法确认回收站是否可用。请检查服务后重试。");
  }
}
