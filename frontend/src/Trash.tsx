import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button } from "@astryxdesign/core/Button";
import { CheckboxInput } from "@astryxdesign/core/CheckboxInput";
import { RotateCcw, Trash2 } from "lucide-react";
import { WorkspaceHeading } from "./ui/WorkspaceHeading";
import { Empty, Modal } from "./widgets";
import { api } from "./types";

type Selection = { assets?: number[]; collections?: number[] };
type Item = { kind: "asset" | "collection"; id: number; name: string; moved_at: string; cause: number | null };
type TrashList = { items: Item[]; pending: { selection: Selection } | null };
type Preview = {
  token: string;
  files: { path: string; action: "managed" | "indexed" | "protected" | "missing"; reason: string }[];
  cover_count: number;
  retry_include_indexed_originals: boolean | null;
};

const select = (item: Item): Selection => item.kind === "asset" ? { assets: [item.id] } : { collections: [item.id] };
const post = <T,>(path: string, value: unknown) => api<T>(`/api/trash/${path}`, { method: "POST", body: JSON.stringify(value) });

function PurgeDialog({ selection, items, close, changed }: {
  selection: Selection;
  items: Item[];
  close: () => void;
  changed: () => void;
}) {
  const client = useQueryClient();
  const [external, setExternal] = useState(false);
  const preview = useMutation({ mutationFn: () => post<Preview>("purge/preview", selection) });
  const plan = preview.data;
  const purge = useMutation({
    mutationFn: (current: Preview) => post("purge", { selection, token: current.token, include_indexed_originals: external }),
    onSuccess: changed,
    onError: () => void client.invalidateQueries({ queryKey: ["trash"] }),
  });
  const retryChoice = plan?.retry_include_indexed_originals;
  return (
    <Modal title="永久删除：检查影响范围" close={() => { if (!purge.isPending) close(); }}>
      <p>仅删除选中的编目记录及其适用文件。删除合集不会同时永久删除成员。此操作无法撤销。</p>
      {items.length > 0 && <p>选中：{items.map(item => `${item.name}（ID: ${item.id}）`).join("、")}</p>}
      {!plan ? (
        <p>先生成预览，查看文件路径、共享文件和会保留的原件。</p>
      ) : <>
        <p>将删除 {(selection.assets?.length ?? 0) + (selection.collections?.length ?? 0)} 项记录及 {plan.cover_count} 张合集封面。</p>
        {plan.files.length > 0 ? (
          <ul className="trash-file-list" aria-label="受影响的文件">
            {plan.files.map(file => (
              <li key={file.path}>
                <code>{file.path}</code>
                <small>{file.action === "managed" ? "托管文件 · 将删除"
                  : file.action === "indexed" ? (external ? "索引原件 · 将删除" : "索引原件 · 将保留")
                  : file.action === "missing" ? "文件已不存在" : `受保护 · ${file.reason}`}</small>
              </li>
            ))}
          </ul>
        ) : <p>没有要删除的磁盘文件。</p>}
        {(plan.files.some(f => f.action === "indexed") || retryChoice === true) && (
          <CheckboxInput label="也永久删除列出的索引原件" description="默认保留磁盘上的索引原件。"
            value={external} onChange={setExternal} isDisabled={purge.isPending || retryChoice === false} />
        )}
        {retryChoice === true && <p>重试此操作需要重新确认原件删除选项。</p>}
      </>}
      {(purge.error || preview.error) && <p role="alert" className="error">{(purge.error || preview.error)?.message}</p>}
      <footer className="dialog-actions">
        <Button label="取消" isDisabled={purge.isPending} onClick={close} />
        {(!plan || purge.isError || preview.isError) && (
          <Button label={plan ? "刷新预览" : "生成预览"} isLoading={preview.isPending} onClick={() => {
            purge.reset();
            setExternal(false);
            preview.mutate();
          }} />
        )}
        {plan && <Button variant="destructive" label="确认永久删除" isLoading={purge.isPending}
          isDisabled={preview.isPending || purge.isError || (retryChoice === true && !external)} onClick={() => purge.mutate(plan)} />}
      </footer>
    </Modal>
  );
}

export function Trash({ changed }: { changed: () => Promise<void> }) {
  const [purging, setPurging] = useState<Selection | null>(null);
  const [feedback, setFeedback] = useState("");
  const list = useQuery({
    queryKey: ["trash"],
    queryFn: ({ signal }) => api<TrashList>("/api/trash", { signal }),
  });
  const restore = useMutation({
    mutationFn: (item: Item) => post("restore", select(item)),
    onSuccess: async (_data, item) => {
      setFeedback(`已还原「${item.name}」`);
      await changed();
    },
  });
  return (
    <section className="ad-page">
      <WorkspaceHeading kicker="TRASH" title="回收站">
        还原资产或合集，或检查文件后永久删除。
      </WorkspaceHeading>
      {feedback && <p role="status">{feedback}</p>}
      {restore.isError && <p className="error" role="alert">{restore.error.message}</p>}
      {list.isPending ? <p role="status">正在读取回收站…</p> : list.isError ? <p role="alert" className="error">{list.error.message}</p> : <>
        {list.data.pending && <section className="trash-row">
          <p>有一次永久删除尚未完成。查看最新预览后可继续。</p>
          <Button label="继续永久删除" onClick={() => setPurging(list.data.pending!.selection)} />
        </section>}
        {list.data.items.length === 0 ? <Empty icon={<Trash2 />} heading="回收站为空"><p>移入回收站的记录会显示在这里。</p></Empty> : (
          <ul className="trash-list" aria-label="回收站记录">
            {list.data.items.map(item => (
              <li className="trash-row" key={`${item.kind}-${item.id}`}>
                <section>
                  <strong>{item.name}</strong>
                  <small>{item.kind === "collection" ? "合集" : "资产"} · ID: {item.id}
                    {item.cause !== null && ` · 随合集 #${item.cause} 移入`}
                    {` · ${new Date(item.moved_at).toLocaleString()}`}</small>
                </section>
                <footer>
                  <Button size="sm" label="还原" icon={<RotateCcw size={15} />} isDisabled={restore.isPending}
                    aria-label={`还原 ${item.name}`} onClick={() => { setFeedback(""); restore.mutate(item); }} />
                  <Button size="sm" label="永久删除" variant="ghost" isDisabled={!!list.data.pending}
                    aria-label={`永久删除 ${item.name}`} onClick={() => setPurging(select(item))} />
                </footer>
              </li>
            ))}
          </ul>
        )}
      </>}
      {purging && <PurgeDialog selection={purging} items={list.data?.items.filter(item => (
        item.kind === "asset" ? purging.assets : purging.collections
      )?.includes(item.id)) ?? []} close={() => setPurging(null)} changed={() => {
        setPurging(null);
        setFeedback("已永久删除选中的记录");
        void changed();
      }} />}
    </section>
  );
}
