import { useEffect, useState, type CSSProperties } from 'react';
import { Box, X } from 'lucide-react';
import { AssetTile } from './widgets';
import { kindInfo, type Asset } from './types';
import type { MemberGroups } from './useCollectionMembers';

import { hasModelGlb, ModelGlbPreview } from './ModelGlbPreview';
type Actions = {
  open: (asset: Asset, multi: boolean, range: boolean) => void;
  toggle: (id: number) => void;
  favorite: (asset: Asset) => void;
};
export function CollectionMembers({ groups, go, columns, gap, view, selected, detailId, ...actions }: Actions & {
  groups: MemberGroups; go: (kind: string, page: number) => void; columns: number; gap: number; view: string; selected: number[]; detailId?: number;
}) {
  const [modelId, setModel] = useState<number | null>(null);
  useEffect(() => { if (detailId !== undefined) setModel(null); }, [detailId]);
  return <div className="member-groups" style={{ '--preview-columns': columns, '--preview-gap': `${gap}px` } as CSSProperties}>
    {groups.map(group => {
      const {kind, items, total, page, last} = group, type = kindInfo(kind);
      return <section key={kind} aria-label={type.name + '成员'}>
        <h3><type.icon size={17}/>{type.name}<small>{total}</small></h3>
        <div className={'member-grid' + (kind === 'audio' ? ' audio-grid' : '') + (view === 'list' || columns === 1 ? ' member-single-column' : '')}>
          {items.map(asset => {
            const canPreview = kind === 'model' && hasModelGlb(asset.format) && asset.metadata?.status !== 'missing';
            const active = canPreview && modelId === asset.id;
            return <AssetTile key={asset.id} asset={asset} selected={selected.includes(asset.id)} focused={detailId === asset.id} list={view === 'list'}
              open={(multi, range) => actions.open(asset,multi,range)} toggle={() => actions.toggle(asset.id)} favorite={() => actions.favorite(asset)}
              previewButton={canPreview && <button className="model-toggle" aria-label={`${active ? '关闭预览' : '预览模型'} ${asset.name}`} title={active ? '关闭预览' : '预览模型'} aria-pressed={active} onClick={() => setModel(active ? null : asset.id)}>{active ? <X size={16}/> : <Box size={16}/>}</button>}
              preview={active ? <section className="inline-model" aria-label="模型预览"><ModelGlbPreview assetId={asset.id} compact/></section> : undefined}/>;
          })}
        </div>
        {last > 1 && <nav className="pagination" aria-label={type.name + '分页'}>
          <button className="quiet-button" disabled={page === 1} onClick={() => go(kind,page-1)}>上一页</button><span>{page} / {last}</span>
          <button className="quiet-button" disabled={page >= last} onClick={() => go(kind,page+1)}>下一页</button>
        </nav>}
      </section>;
    })}
  </div>;
}
