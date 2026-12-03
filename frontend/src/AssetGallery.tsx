import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { useWindowVirtualizer } from "@tanstack/react-virtual";
import { type Asset } from "./types";
import { AssetTile } from "./widgets";

interface Props {
  items: Asset[];
  selected: number[];
  detailId?: number;
  layout: { width: number; narrow: boolean; columns: number; gap: number };
  view: string;
  open: (asset: Asset, multi: boolean, range: boolean) => void;
  toggle: (id: number) => void;
  favorite: (asset: Asset) => void;
}
export default function AssetGallery({
  items,
  selected,
  detailId,
  layout,
  view,
  open,
  toggle,
  favorite,
}: Props) {
  const container = useRef<HTMLDivElement>(null);
  const [margin, setMargin] = useState(0);
  useLayoutEffect(() => {
    const el = container.current;
    if (!el) return;
    const measure = () => setMargin(el.getBoundingClientRect().top + window.scrollY);
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    if (el.parentElement) observer.observe(el.parentElement);
    window.addEventListener("resize", measure);
    measure();
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, []);
  const { width, narrow } = layout;
  const list = view === "list";
  const gap = list ? 5 : layout.gap;
  const columns = list ? 1 : layout.columns;
  const columnWidth = (width - (columns - 1) * gap) / columns;
  const height = list
    ? 64
    : Math.ceil(columnWidth / (narrow ? 1.4 : 1.65)) + (narrow ? 59 : 71) + gap;
  // Keep the search order in a mixed grid. Reserve enough columns for the scrubber;
  // narrow screens and list view give each audio card its own line.
  const audioSpan = narrow || list ? columns : Math.min(columns, Math.ceil((320 + gap) / (columnWidth + gap)));
  const rows = useMemo(() => {
    const packed: Asset[][] = [];
    let used = columns;
    for (const asset of items) {
      const span = asset.kind === 'audio' ? audioSpan : 1;
      if (used + span > columns) { packed.push([]); used = 0; }
      packed[packed.length - 1].push(asset);
      used += span;
    }
    return packed;
  }, [items, columns, audioSpan]);
  const virtualized = rows.length > 12;
  const virtual = useWindowVirtualizer({
    enabled: virtualized,
    count: rows.length,
    estimateSize: i => {
      const row = rows[i];
      const base = row.every(a => a.kind === 'audio') ? 66 + gap : height;
      return base + (row.some(a => a.description?.trim()) ? 44 : 0);
    },
    overscan: 3,
    scrollMargin: margin,
  });
  useEffect(() => virtual.measure(), [virtual, height, rows]);
  const row = (index: number) => (
    <div
      className={"catalog-row " + (list ? "catalog-row-list" : "")}
      style={{
        gridTemplateColumns: "repeat(" + columns + ", minmax(0,1fr))",
        gap,
        '--audio-span': audioSpan,
      } as CSSProperties}
    >
      {rows[index].map((asset) => (
        <AssetTile
          key={asset.id}
          asset={asset}
          focused={detailId === asset.id}
          selected={selected.includes(asset.id)}
          list={list}
          open={(m, r) => open(asset, m, r)}
          toggle={() => toggle(asset.id)}
          favorite={() => favorite(asset)}
        />
      ))}
    </div>
  );
  return (
    <div ref={container} className="gallery-viewport">
      {!virtualized ? (
        <div key="static" className="catalog-rows" style={{ gap }}>
          {rows.map((_, i) => (
            <div key={i}>{row(i)}</div>
          ))}
        </div>
      ) : (
        <div key="virtual" style={{ height: virtual.getTotalSize(), position: "relative" }}>
          {virtual.getVirtualItems().map((item) => (
            <div
              key={item.key}
              data-index={item.index}
              ref={virtual.measureElement}
              style={{
                position: "absolute",
                left: 0,
                top: 0,
                width: "100%",
                transform:
                  "translateY(" + (item.start - margin) + "px)",
                paddingBottom: gap,
              }}
            >
              {row(item.index)}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
