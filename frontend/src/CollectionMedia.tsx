import { useRef, useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { ImagePlus, Images } from "lucide-react";
import { Action, Art, Modal } from "./widgets";
import { AudioCard } from './AudioCard';
import {
  api,
  kindInfo,
  type CollectionDetail,
  type SearchResult,
} from "./types";

export const collectionPath = (id: number) => `/api/collections/${id}`;
export const coverPath = (id: number, cover: number) =>
  `${collectionPath(id)}/covers/${cover}`;

export function AssetPicker({
  record,
  cover,
  changed,
  close,
}: {
  record: CollectionDetail;
  cover?: boolean;
  changed: () => Promise<void>;
  close: () => void;
}) {
  const [name, setName] = useState("");
  const [page, setPage] = useState(1);
  const q = [
    cover &&
      "(format:png OR format:jpg OR format:jpeg OR format:webp) status:available",
    name.trim() && `name:${JSON.stringify(name.trim())}`,
  ]
    .filter(Boolean)
    .join(" ");
  const request = { q, sort: "name", page, page_size: 12 };
  const list = useQuery({
    queryKey: ["assets", request],
    queryFn: ({ signal }) =>
      api<SearchResult>("/api/search", {
        method: "POST",
        body: JSON.stringify(request),
        signal,
      }),
  });
  const select = useMutation({
    mutationFn: (assetId: number) =>
      cover
        ? api(`${collectionPath(record.id)}/covers/from-asset`, {
            method: "POST",
            body: JSON.stringify({ asset_id: assetId }),
          })
        : api(`${collectionPath(record.id)}/members/${assetId}`, {
            method: "PUT",
          }),
    onSuccess: async () => {
      await changed();
      close();
    },
  });
  const totalPages = Math.max(
    1,
    Math.ceil((list.data?.total ?? 0) / request.page_size),
  );
  return (
    <Modal title={cover ? "从库内选图" : "添加成员"} close={close}>
      <div className="structured-form">
        {cover && (
          <p>
            选择一张不超过 8 MiB 的 PNG、JPEG 或 WebP
            图片。合集会保存副本，不会把原资产加入成员。
          </p>
        )}
        <label>
          按资产名称查找
          <input
            autoFocus
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              setPage(1);
            }}
          />
        </label>
        {list.isPending ? (
          <p>正在读取资产…</p>
        ) : list.isError ? (
          <p role="alert">{list.error.message}</p>
        ) : list.data.items.length ? (
          <div className="collection-picker">
            {list.data.items.map((asset) => {
              const member = !cover && asset.collections.includes(record.name);
              if (!cover && asset.kind === 'audio') return <AudioCard key={asset.id} asset={asset}
                actions={<button disabled={select.isPending || member} aria-label={(member ? '已在合集中 ' : '添加成员 ') + asset.name} onClick={() => select.mutate(asset.id)}>{member ? '已添加' : '添加'}</button>}/>;
              return (
                <button
                  key={asset.id}
                  disabled={select.isPending || member}
                  onClick={() => select.mutate(asset.id)}
                >
                  <Art asset={asset} />
                  <span>
                    {asset.name}
                    <small>
                      {member ? "已在合集中" : kindInfo(asset.kind).name}
                    </small>
                  </span>
                </button>
              );
            })}
          </div>
        ) : (
          <p>没有符合条件的资产。</p>
        )}
        {totalPages > 1 && (
          <div className="pagination">
            <Action
              label="上一页"
              disabled={page === 1}
              onClick={() => setPage(page - 1)}
            />
            <span>
              {page} / {totalPages}
            </span>
            <Action
              label="下一页"
              disabled={page >= totalPages}
              onClick={() => setPage(page + 1)}
            />
          </div>
        )}
        {select.isError && (
          <p className="error" role="alert">
            {select.error.message}
          </p>
        )}
      </div>
    </Modal>
  );
}

export function CoverGallery({
  record,
  changed,
}: {
  record: CollectionDetail;
  changed: () => Promise<void>;
}) {
  const [picking, setPicking] = useState(false);
  const [previewId, setPreview] = useState<number | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const { covers, id } = record;
  const index = covers.findIndex((c) => c.id === previewId);
  const preview = covers[index];
  const base = `${collectionPath(id)}/covers`;
  const change = useMutation({
    mutationFn: (action: () => Promise<unknown>) => action(),
    onSettled: changed,
  });
  const move = (step: number) => {
    const ids = covers.map((c) => c.id);
    [ids[index], ids[index + step]] = [ids[index + step], ids[index]];
    change.mutate(() =>
      api(`${base}/order`, {
        method: "PUT",
        body: JSON.stringify({ cover_ids: ids }),
      }),
    );
  };
  const failure = change.isError && (
    <p className="error" role="alert">
      {change.error.message}
    </p>
  );
  return (
    <section className="collection-section" aria-label="合集封面">
      <div className="collection-toolbar">
        <h2>
          <Images size={18} />
          封面 <small>{covers.length}</small>
        </h2>
        <div className="collection-actions">
          <input
            type="file"
            multiple
            hidden
            ref={input}
            aria-label="选择封面文件"
            accept="image/png,image/jpeg,image/webp"
            onChange={(e) => {
              const files = Array.from(e.target.files ?? []);
              e.target.value = "";
              if (!files.length) return;
              change.mutate(async () => {
                for (const file of files) {
                  try {
                    await api(`${base}?name=${encodeURIComponent(file.name)}`, {
                      method: "POST",
                      body: file,
                    });
                  } catch (error) {
                    throw new Error(
                      `${file.name}：${error instanceof Error ? error.message : error}`,
                    );
                  }
                }
              });
            }}
          />
          <Action
            label="上传封面"
            disabled={change.isPending}
            onClick={() => input.current?.click()}
          />
          <Action
            label="从库内选图"
            disabled={change.isPending}
            onClick={() => setPicking(true)}
          />
        </div>
      </div>
      {covers.length ? (
        <>
          <ol className="cover-strip">
            {covers.map((cover, i) => (
              <li key={cover.id}>
                <button
                  aria-label={`查看封面 ${i + 1}：${cover.name}`}
                  disabled={change.isPending}
                  onClick={() => {
                    change.reset();
                    setPreview(cover.id);
                  }}
                >
                  <img loading="lazy" src={coverPath(id, cover.id)} alt="" />
                  <span>{i === 0 ? "主封面" : i + 1}</span>
                </button>
              </li>
            ))}
          </ol>
          <p>点击封面可查看、排序或移除。第一张显示在合集卡片上。</p>
        </>
      ) : (
        <p className="collection-placeholder">
          <ImagePlus size={20} />
          尚无封面。可上传 PNG、JPEG 或 WebP 图片（每张最多 8
          MiB），也可从资产库选图。
        </p>
      )}
      {change.isPending && <p role="status">正在保存封面…</p>}
      {!preview && failure}
      {picking && (
        <AssetPicker
          cover
          record={record}
          close={() => setPicking(false)}
          changed={changed}
        />
      )}
      {preview && (
        <Modal
          title={`封面 ${index + 1} / ${covers.length}`}
          close={() => setPreview(null)}
        >
          <div className="structured-form cover-view">
            <img alt={preview.name} src={coverPath(id, preview.id)} />
            <strong>{preview.name}</strong>
            <div className="collection-actions">
              <Action
                label="上一张"
                disabled={index === 0}
                onClick={() => setPreview(covers[index - 1].id)}
              />
              <Action
                label="下一张"
                disabled={index + 1 === covers.length}
                onClick={() => setPreview(covers[index + 1].id)}
              />
            </div>
            <div className="collection-actions">
              <Action
                label="前移封面"
                disabled={change.isPending || index === 0}
                onClick={() => move(-1)}
              />
              <Action
                label="后移封面"
                disabled={change.isPending || index + 1 === covers.length}
                onClick={() => move(1)}
              />
              <Action
                label="移除封面"
                disabled={change.isPending}
                onClick={() =>
                  change.mutate(
                    () => api(coverPath(id, preview.id), { method: "DELETE" }),
                    { onSuccess: () => setPreview(null) },
                  )
                }
              />
            </div>
            {failure}
          </div>
        </Modal>
      )}
    </section>
  );
}
