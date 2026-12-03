import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Badge, type BadgeProps } from "@astryxdesign/core/Badge";
import { Button } from "@astryxdesign/core/Button";
import { ArrowLeft, Check, ChevronDown, Copy, Download, Images, Layers, ListChecks, ScrollText, Search, Trash2, X } from "lucide-react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { EASE_OUT, SPRING_LAYOUT } from "../vendor/motion-ui/ease";
import { Action, Empty, Modal } from "./widgets";
import { WorkspaceHeading } from "./ui/WorkspaceHeading";
import { GridPreviewButtons, type useGridPreview } from "./ui/GridPreview";
import {
  AssetPicker,
  CoverGallery,
  collectionPath,
  coverPath,
} from "./CollectionMedia";
import {
  api,
  tagsFrom,
  type CollectionSummary,
  type Permission,
  type TagCount,
} from "./types";
import { useCollectionDetail } from './useCollectionMembers';
import { LicenseFields, LicenseStatement, PermissionFilter, licenseTypeLabel, permissions, unknownLicense } from "./LicenseFields";
import "./collections.css";

type Shared = { tags: TagCount[]; changed: () => Promise<void> };
export type CollectionFilter = { q: string; tag: string; permission?: Permission };

function CollectionEditor({
  record,
  tags,
  close,
  saved,
  deleted,
}: {
  record?: CollectionSummary;
  tags: TagCount[];
  close: () => void;
  saved: () => void;
  deleted?: () => void;
}) {
  const [name, setName] = useState(record?.name ?? "");
  const [labels, setLabels] = useState(record?.tags.join(", ") ?? "");
  const [license,setLicense] = useState(record?.license ?? unknownLicense);
  const [confirm, setConfirm] = useState(false);
  const mutation = useMutation({
    mutationFn: (remove: boolean) =>
      remove
        ? api(collectionPath(record!.id), { method: "DELETE" })
        : api(record ? collectionPath(record.id) : "/api/collections", {
            method: record ? "PUT" : "POST",
            body: JSON.stringify({ name: name.trim(), tags: tagsFrom(labels), license }),
          }),
    onSuccess: (_data, remove) => (remove ? deleted?.() : saved()),
  });
  return (
    <Modal
      title={confirm ? "移到回收站" : record ? "编辑合集" : "新建合集"}
      close={close}
    >
      <form
        className="structured-form"
        onSubmit={(e) => {
          e.preventDefault();
          mutation.mutate(confirm);
        }}
      >
        {confirm ? (
          <p>将「{record!.name}」和仅属于该合集的在库资产移到回收站？不会删除磁盘文件。</p>
        ) : (
          <>
            <label>
              合集名称
              <input
                autoFocus
                required
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            <label>
              合集标签
              <input
                list="collection-tag-options"
                value={labels}
                onChange={(e) => setLabels(e.target.value)}
                placeholder="多个标签用逗号分隔"
              />
            </label>
            <LicenseFields value={license} change={setLicense}/>
            <datalist id="collection-tag-options">
              {tags.map((t) => (
                <option key={t.name} value={t.name} />
              ))}
            </datalist>
            <p>
              合集与资产共用标签词库。这里的标签只标记合集，不会添加到成员资产。
            </p>
          </>
        )}
        {mutation.isError && (
          <p role="alert" className="error">
            {mutation.error.message}
          </p>
        )}
        <div className="dialog-actions">
          {record && !confirm && (
            <button
              type="button"
              className="text-button"
              onClick={() => setConfirm(true)}
            >
              移到回收站
            </button>
          )}
          <Action label="取消" onClick={close} />
          <button
            className="primary-btn"
            disabled={!name.trim() || mutation.isPending}
          >
            {confirm ? "确认移入" : "保存合集"}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function Tags({ items }: { items: string[] }) {
  return (
    <span className="collection-tags">
      {items.map((tag) => (
        <span key={tag}>{tag}</span>
      ))}
    </span>
  );
}

function CollectionCover({ id, primary_cover_id, cover_count }: CollectionSummary) {
  const [failed, setFailed] = useState(false);
  return (
    <span className="collection-art">
      {primary_cover_id !== null && !failed ? (
        <img loading="lazy" alt="" src={coverPath(id, primary_cover_id)} onError={() => setFailed(true)} />
      ) : <Layers size={30} aria-hidden="true" />}
      {cover_count > 1 && (
        <small><Images size={13} aria-hidden="true" />{cover_count} 张封面</small>
      )}
    </span>
  );
}

function CollectionGrid({ items, columns, gap, open, picks, toggle }: {
  items: CollectionSummary[];
  columns: number;
  gap: number;
  open: (id: number) => void;
  picks: ReadonlyMap<number, string> | null;
  toggle: (item: CollectionSummary) => void;
}) {
  const ref = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    const grid = ref.current!;
    if (columns === 1) return;
    const cards = Array.from(grid.children) as HTMLLIElement[];
    grid.dataset.packed = "";

    const pack = () => {
      const heights = cards.map(card => card.getBoundingClientRect().height);
      const step = (grid.getBoundingClientRect().width + gap) / columns;
      const bottom = Array<number>(columns).fill(0);
      cards.forEach((card, index) => {
        // Keep sorted DOM/tab order. Place each whole card in the shortest column.
        const column = bottom.indexOf(Math.min(...bottom));
        card.style.insetInlineStart = `${column * step}px`;
        card.style.insetBlockStart = `${bottom[column]}px`;
        bottom[column] += heights[index] + gap;
      });
      grid.style.blockSize = `${Math.max(0, Math.max(...bottom) - gap)}px`;
    };
    pack();
    const observer = new ResizeObserver(pack);
    cards.forEach(card => observer.observe(card, { box: "border-box" }));
    return () => {
      observer.disconnect();
      delete grid.dataset.packed;
      grid.style.removeProperty("block-size");
    };
  }, [items, columns, gap]);

  return (
    <ul className="collection-grid" ref={ref} style={{
      "--collection-columns": columns,
      "--collection-gap": `${gap}px`,
    } as CSSProperties}>
      {items.map(c => (
        <li key={c.id}>
          <button
            type="button"
            className="collection-card"
            aria-label={`${picks ? "选择合集" : "进入合集"} ${c.name}`}
            aria-pressed={picks?.has(c.id)}
            onClick={() => picks ? toggle(c) : open(c.id)}
          >
            <CollectionCover key={c.primary_cover_id} {...c} />
            <span className="collection-card-body">
              <strong>{c.name}{picks?.has(c.id) && <Check size={16} aria-hidden="true" />}</strong>
              <small>{c.count} 项资产</small>
              <Tags items={c.tags} />
            </span>
          </button>
        </li>
      ))}
    </ul>
  );
}

export function CollectionDirectory({
  tags,
  changed,
  filter,
  setFilter,
  preview,
  open,
}: Shared & {
  filter: CollectionFilter;
  setFilter: (value: CollectionFilter) => void;
  preview: ReturnType<typeof useGridPreview>;
  open: (id: number) => void;
}) {
  const [creating, setCreating] = useState(false);
  const [picks, setPicks] = useState<Map<number, string> | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [feedback, setFeedback] = useState("");
  const toolbar = useRef<HTMLElement>(null);
  const section = useRef<HTMLElement>(null);
  const restoreFocus = useRef(false);
  const picking = picks !== null;
  const count = picks?.size ?? 0;
  const reduce = useReducedMotion();
  const move = useMutation({
    mutationFn: (collections: number[]) => api("/api/trash/move", {
      method: "POST", body: JSON.stringify({ collections }),
    }),
    onSuccess: async (_data, ids) => {
      setConfirm(false);
      setPicks(null);
      restoreFocus.current = true;
      setFeedback(`已将 ${ids.length} 个合集移到回收站`);
      await changed();
    },
  });
  useLayoutEffect(() => {
    if (!restoreFocus.current) return;
    restoreFocus.current = false;
    (picking ? section.current?.querySelector<HTMLButtonElement>(".collection-card") ?? toolbar.current?.querySelector<HTMLButtonElement>('[data-pick-toggle]')
      : toolbar.current?.querySelector<HTMLButtonElement>('[data-pick-toggle]'))?.focus({ preventScroll: true });
  }, [picking]);
  useEffect(() => {
    if (!picking || confirm) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      restoreFocus.current = true;
      setPicks(null);
      setFeedback("");
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [picking, confirm]);
  function toggle(item: CollectionSummary) {
    setFeedback("");
    setPicks(current => {
      if (!current) return current;
      const next = new Map(current);
      if (!next.delete(item.id)) next.set(item.id, item.name);
      return next;
    });
  }
  async function copy() {
    if (!picks?.size) return;
    try {
      await navigator.clipboard.writeText(Array.from(picks, ([id, name]) =>
        `${name.replace(/[\r\n\u2028\u2029]+/g, " ")}（ID: ${id}）`).join("\n"));
      setFeedback(`已复制 ${picks.size} 个合集`);
    } catch {
      setFeedback("无法写入剪贴板，请检查浏览器权限后重试。");
    }
  }
  const list = useQuery({
    queryKey: ["collections", "list", filter],
    queryFn: ({ signal }) =>
      api<CollectionSummary[]>(
        "/api/collections?" + new URLSearchParams({q:filter.q,tag:filter.tag,...(filter.permission ? {permission: filter.permission} : {})}),
        { signal },
      ),
  });
  const filtered = !!(filter.q || filter.tag || filter.permission);
  const clear = () => setFilter({ q: "", tag: "" });
  return (
    <section className="ad-page collection-directory">
      <WorkspaceHeading
        kicker="COLLECTIONS"
        title="资产合集"
        action={
          <Action primary label="新建合集" onClick={() => setCreating(true)} />
        }
      >
        选择一个合集，查看封面和成员资产。
      </WorkspaceHeading>
      <section ref={section} className="collection-section" aria-label="合集选择">
        <div className="collection-toolbar" ref={preview.toolbarRef}>
          <div className="collection-search-tools">
            <label className="ad-search">
              <Search size={16} />
              <input
                aria-label="搜索合集"
                placeholder="搜索合集名称"
                value={filter.q}
                onChange={(e) => setFilter({ ...filter, q: e.target.value })}
              />
            </label>
            <GridPreviewButtons shrink={preview.shrink} enlarge={preview.enlarge} />
          </div>
          <div className="collection-actions">
            <select
              aria-label="按合集标签筛选"
              value={filter.tag}
              onChange={(e) => setFilter({ ...filter, tag: e.target.value })}
            >
              <option value="">全部合集标签</option>
              {tags
                .filter((t) => t.collection_count > 0 || t.name === filter.tag)
                .map((t) => (
                  <option key={t.name}>{t.name}</option>
                ))}
            </select>
            <PermissionFilter value={filter.permission} change={permission=>setFilter({...filter,permission})}/>
            {filtered && <Action label="清除筛选" onClick={clear} />}
          </div>
        </div>
        {list.isPending ? (
          <p>正在读取合集…</p>
        ) : list.isError ? (
          <p className="error" role="alert">
            {list.error.message}
          </p>
        ) : !list.data.length ? (
          <Empty
            icon={<Layers />}
            heading={filtered ? "没有匹配的合集" : "还没有资产合集"}
          >
            {!filtered && <p>先新建合集，之后可以随时添加封面和成员。</p>}
          </Empty>
        ) : (
          <CollectionGrid items={list.data} columns={preview.columns} gap={preview.gap} open={open} picks={picks} toggle={toggle} />
        )}
      </section>
      <motion.section className="collection-picks" ref={toolbar} role="group" aria-label="合集多选"
        layout={reduce ? false : "position"} transition={SPRING_LAYOUT}>
        <p className="collection-pick-status" role="status">{feedback || (picking ? `已选 ${count} 个合集` : "")}</p>
        <footer>
          {picking && <>
            <Button size="sm" label="复制" icon={<Copy size={16} />} isDisabled={!count} onClick={() => void copy()} />
            <Button size="sm" label="回收" icon={<Trash2 size={16} />} isDisabled={!count} onClick={() => { move.reset(); setConfirm(true); }} />
          </>}
          <Button key="picker" data-pick-toggle size="sm" variant={picking ? "ghost" : "secondary"}
            label={picking ? "取消" : "多选合集"} aria-pressed={picking}
            icon={picking ? <X size={16} /> : <ListChecks size={16} />}
            onClick={() => {
              restoreFocus.current = true;
              setPicks(picking ? null : new Map());
              setFeedback("");
            }} />
        </footer>
      </motion.section>
      {confirm && <Modal title="移到回收站" close={() => { if (!move.isPending) setConfirm(false); }}>
        <p>将 {count} 个合集和仅属于单个合集且没有其他合集成员关系的资产移到回收站？属于多个合集的资产不会移动，磁盘文件不会删除。</p>
        {move.isError && <p role="alert" className="error">{move.error.message}</p>}
        <footer className="dialog-actions">
          <Button label="返回多选" isDisabled={move.isPending} onClick={() => setConfirm(false)} />
          <Button label="确认移入" variant="destructive" isLoading={move.isPending}
            onClick={() => picks && move.mutate([...picks.keys()])} />
        </footer>
      </Modal>}
      {creating && (
        <CollectionEditor
          tags={tags}
          close={() => setCreating(false)}
          saved={() => {
            clear();
            setCreating(false);
            void changed();
          }}
        />
      )}
    </section>
  );
}

export function CollectionScope({
  id,
  back,
  children,
  ...shared
}: Shared & {
  id?: number;
  back: () => void;
  children: ReactNode;
}) {
  if (id === undefined) return <>{children}</>;
  return (
    <CollectionPage key={id} id={id} back={back} {...shared}>
      {children}
    </CollectionPage>
  );
}
const permissionVariants: Record<Permission, BadgeProps["variant"]> = {
  commercial: "success",
  personal: "warning",
  none: "error",
  unknown: "neutral",
};

// Motion UI Collapsible, with an Astryx trigger and an inert closing panel.
function CollectionLicenseDetails({ license }: Pick<CollectionSummary, "license">) {
  const [open, setOpen] = useState(false);
  const panelId = useId();
  const reduce = useReducedMotion();
  const permission = license?.permission ?? "unknown";
  const statement = license?.statement ?? "";
  const hasStatement = Boolean(statement.trim());

  return (
    <>
      <header className="collection-license-summary">
        <section className="collection-license-meta">
          <Badge label={licenseTypeLabel(license?.type ?? "Unknown")} />
          <Badge label={permissions[permission]} variant={permissionVariants[permission]} />
          {license?.purchased && <Badge label="已购商用授权" />}
        </section>
        {hasStatement && (
          <Button
            variant="ghost"
            size="sm"
            className="collection-license-toggle"
            label={open ? "收起声明" : "查看完整声明"}
            aria-expanded={open}
            aria-controls={panelId}
            icon={
              <motion.span
                aria-hidden="true"
                className="collection-license-chevron"
                initial={false}
                animate={{ rotate: open ? 180 : 0 }}
                transition={reduce ? { duration: 0 } : SPRING_LAYOUT}
              >
                <ChevronDown size={16} />
              </motion.span>
            }
            onClick={() => setOpen(!open)}
          />
        )}
      </header>
      {hasStatement ? (
        <section id={panelId} className="collection-license-panel" inert={!open}>
          <AnimatePresence initial={false}>
            {open && (
              <motion.section
                className="collection-license-reveal"
                initial={reduce ? false : { height: 0 }}
                animate={{ height: "auto" }}
                exit={{ height: 0, transition: { duration: reduce ? 0 : 0.18, ease: EASE_OUT } }}
                transition={reduce ? { duration: 0 } : SPRING_LAYOUT}
              >
                <LicenseStatement statement={statement} />
              </motion.section>
            )}
          </AnimatePresence>
        </section>
      ) : <LicenseStatement />}
    </>
  );
}

function CollectionLicense({ id, license }: Pick<CollectionSummary, "id" | "license">) {
  return (
    <section className="collection-section collection-license" aria-labelledby="collection-license-heading">
      <div className="collection-toolbar">
        <h2 id="collection-license-heading">
          <ScrollText size={16} aria-hidden="true" />
          许可证与声明
        </h2>
        <Button
          variant="secondary"
          size="sm"
          icon={<Download size={16} aria-hidden="true" />}
          label="下载合集及声明"
          href={`${collectionPath(id)}/download`}
          download
        />
      </div>
      <CollectionLicenseDetails key={license?.statement} license={license} />
    </section>
  );
}

function CollectionPage({
  id,
  back,
  tags,
  changed,
  children,
}: Shared & {
  id: number;
  back: () => void;
  children: ReactNode;
}) {
  const [editing, setEditing] = useState(false);
  const [picking, setPicking] = useState(false);
  const detail = useCollectionDetail(id);
  const record = detail.data;
  return (
    <>
      <button className="text-button collection-back" onClick={back}>
        <ArrowLeft size={16} />
        返回合集选择页
      </button>
      {!record ? (
        <p role="status">
          {detail.isError ? detail.error.message : "正在读取合集…"}
        </p>
      ) : (
        <>
          <WorkspaceHeading
            kicker="ASSET COLLECTION"
            title={record.name}
            action={
              <Action label="编辑合集" onClick={() => setEditing(true)} />
            }
          >
            {record.count} 项成员资产 · {record.cover_count} 张封面{" "}
            <Tags items={record.tags} />
          </WorkspaceHeading>
          <CollectionLicense id={id} license={record.license} />
          <CoverGallery record={record} changed={changed} />
          <div className="collection-toolbar collection-members">
            <h2>成员资产</h2>
            <Action label="添加成员" onClick={() => setPicking(true)} />
          </div>
          {children}
          {picking && (
            <AssetPicker
              record={record}
              changed={changed}
              close={() => setPicking(false)}
            />
          )}
          {editing && (
            <CollectionEditor
              record={record}
              tags={tags}
              close={() => setEditing(false)}
              saved={() => {
                setEditing(false);
                void changed();
              }}
              deleted={() => {
                back();
                void changed();
              }}
            />
          )}
        </>
      )}
    </>
  );
}
