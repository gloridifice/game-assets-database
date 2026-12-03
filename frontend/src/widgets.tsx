import { useEffect, useState, type ReactNode } from "react";
import { Check, Star, Heart } from "lucide-react";
import { useQueryClient } from '@tanstack/react-query';
import { DialogFrame } from "./ui/Panels";
import { AudioCard } from './AudioCard';
import { Button } from "@astryxdesign/core/Button";
import { kindInfo, formatBytes, pixelImage, type Asset } from "./types";

export function Action({
  label,
  onClick,
  primary = false,
  disabled = false,
}: {
  label: string;
  onClick: () => void;
  primary?: boolean;
  disabled?: boolean;
}) {
  return (
    <Button
      label={label}
      variant={primary ? "primary" : "secondary"}
      className={"atlas-action " + (primary ? "primary" : "")}
      onClick={onClick}
      isDisabled={disabled}
    />
  );
}

export function Modal({
  title,
  children,
  close,
}: {
  title: string;
  children: ReactNode;
  close: () => void;
}) {
  return (
    <DialogFrame title={title} close={close}>
      {children}
    </DialogFrame>
  );
}

function Fallback({ asset }: { asset: Asset }) {
  const Icon = kindInfo(asset.kind).icon;
  return (
    <div className={"file-graphic file-graphic-" + asset.kind}>
      <Icon strokeWidth={1.15} />
    </div>
  );
}
export function Art({ asset }: { asset: Asset }) {
  const client = useQueryClient();
  const [broken, setBroken] = useState(false);
  useEffect(() => setBroken(false), [asset.preview_url, asset.updated_at]);
  return (
    <div className="asset-art">
      {asset.preview_url && !broken ? (
        <img
          className={pixelImage(asset.metadata?.width, asset.metadata?.height) ? 'pixel-image' : undefined}
          src={asset.preview_url}
          alt=""
          loading="lazy"
          onError={() => {
            setBroken(true);
            if (asset.kind === 'model' && asset.preview_url?.startsWith(`/api/assets/${asset.id}/thumbnail?v=`)) {
              void client.invalidateQueries({queryKey:['assets']});
            }
          }}
        />
      ) : (
        <Fallback asset={asset} />
      )}
    </div>
  );
}

export function AssetTile({
  asset,
  selected,
  focused,
  open,
  toggle,
  favorite,
  list,
  preview,
  previewButton,
}: {
  asset: Asset;
  selected: boolean;
  focused: boolean;
  open: (multi: boolean, range: boolean) => void;
  toggle: () => void;
  favorite: () => void;
  list: boolean;
  preview?: ReactNode;
  previewButton?: ReactNode;
}) {
  const description = asset.description?.trim();
  if (asset.kind === 'audio') return <AudioCard asset={asset} description={description} onName={open} highlighted={selected || focused} actions={<>
    <button aria-label={(selected ? '取消选择 ' : '多选 ') + asset.name} aria-pressed={selected} onClick={toggle}><Check size={14}/></button>
    <button aria-label={(asset.favorite ? '取消收藏 ' : '收藏 ') + asset.name} aria-pressed={asset.favorite} onClick={favorite}><Heart size={14} fill={asset.favorite ? 'currentColor' : 'none'}/></button>
  </>}/>;
  const type = kindInfo(asset.kind);
  const fmt = (asset.format || asset.path.split(".").pop() || "")
    .replace(/^\./, "")
    .toUpperCase();
  return (
    <article
      className={
        "asset-tile " +
        (list ? "as-row " : "") +
        (selected ? "is-selected " : "") +
        (focused ? "is-focused" : "")
      }
    >
      <button
        className="tile-hit"
        aria-label={"查看 " + asset.name}
        onClick={(event) =>
          open(event.ctrlKey || event.metaKey, event.shiftKey)
        }
        onKeyDown={(event) => {
          if (event.key === " ") {
            event.preventDefault();
            toggle();
          }
        }}
      />
      <div className="tile-preview">
        {preview ?? <Art asset={asset} />}
        {previewButton}
        {!list && !preview && (
          <>
            <span className="format-chip">{fmt}</span>
            <span className="tile-id" aria-hidden="true">
              #{String(asset.id).padStart(4, "0")}
            </span>
          </>
        )}
      </div>
      <button
        className={"select-asset " + (selected ? "on" : "")}
        aria-label={(selected ? "取消选择 " : "多选 ") + asset.name}
        aria-pressed={selected}
        onClick={toggle}
      >
        {selected && <Check size={13} />}
      </button>
      {asset.metadata?.status === "missing" && (
        <span className="missing-badge">文件缺失</span>
      )}
      <div className="tile-body">
        <div className="tile-title" title={asset.name}>
          {asset.name}
        </div>
        <div className="tile-sub">
          <span className="tile-kind"><type.icon size={13} />{type.name}</span>
          <span>{list ? fmt : formatBytes(asset.size_bytes)}</span>
        </div>
        {description && <p className="card-description">{description}</p>}
      </div>
      {list && (
        <div className="row-tags">
          {asset.tags.slice(0, 2).map((tag) => (
            <span key={tag}>{tag}</span>
          ))}
        </div>
      )}
      {list && (
        <span className="row-size">{formatBytes(asset.size_bytes)}</span>
      )}
      {list && (
        <span className="row-rating">
          <Star size={14} fill={asset.rating ? "currentColor" : "none"} />
          {asset.rating || "—"}
        </span>
      )}
      <button
        className={"tile-fav " + (asset.favorite ? "is-fav" : "")}
        onClick={favorite}
        title={asset.favorite ? "取消收藏" : "收藏资产"}
        aria-label={(asset.favorite ? "取消收藏 " : "收藏 ") + asset.name}
      >
        <Heart size={15} fill={asset.favorite ? "currentColor" : "none"} />
      </button>
    </article>
  );
}
export function Empty({
  icon,
  heading,
  children,
}: {
  icon: ReactNode;
  heading: string;
  children: ReactNode;
}) {
  return (
    <section className="empty">
      <span className="empty-icon">{icon}</span>
      <h2>{heading}</h2>
      {children}
    </section>
  );
}
