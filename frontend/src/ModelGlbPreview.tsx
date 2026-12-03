import { lazy, Suspense } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './types';
import { Action } from './widgets';

const ModelPreview = lazy(() => import('./ModelPreview'));
const supported = new Set(['glb', 'gltf', 'fbx', 'obj', 'blend']);
export const hasModelGlb = (format: string) => supported.has(format.toLowerCase());

type ModelGlbStatus = {
  state: 'unavailable' | 'pending' | 'running' | 'ready' | 'failed';
  error?: string;
  revision?: string;
};

export function ModelGlbPreview({ assetId, compact = false }: { assetId: number; compact?: boolean }) {
  const client = useQueryClient();
  const path = `/api/assets/${assetId}/model-glb`;
  const queryKey = ['model-glb', assetId];
  const result = useQuery({
    queryKey,
    queryFn: ({ signal }) => api<ModelGlbStatus>(`${path}/status`, { signal }),
    refetchInterval: ({ state }) => ['pending', 'running'].includes(state.data?.state ?? '') ? 1500 : false,
  });
  const retry = useMutation({
    mutationFn: () => api<void>(`${path}/retry`, { method: 'POST' }),
    onSuccess: () => client.invalidateQueries({ queryKey }),
  });
  const status = result.data;
  if (status?.state === 'ready') {
    const url = `${path}?v=${encodeURIComponent(status.revision ?? '')}`;
    return <Suspense fallback={<p role="status">载入模型…</p>}>
      <ModelPreview url={url} compact={compact} />
    </Suspense>;
  }
  return <section aria-label="模型 GLB 状态" className="model-availability">
    {result.isError ? <p role="alert">无法读取模型状态：{result.error.message}</p>
      : status?.state === 'failed' ? <>
        <p role="alert"><strong>导入时转换失败</strong>{status.error ? `：${status.error}` : ''}</p>
        <Action label="重试转换" disabled={retry.isPending} onClick={() => retry.mutate()} />
      </> : status?.state === 'unavailable' ? <>
        <p role="status">暂无 GLB 预览；原始文件仍可下载。</p>
        <Action label="转换为 GLB" disabled={retry.isPending} onClick={() => retry.mutate()} />
      </> : <p role="status">{status ? '正在准备 GLB…' : '载入模型状态…'}</p>}
    {retry.isError && <p role="alert">{retry.error.message}</p>}
  </section>;
}
