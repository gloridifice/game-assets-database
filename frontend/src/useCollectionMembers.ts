import { useEffect, useState } from 'react';
import type { QueryFunctionContext } from '@tanstack/react-query';
import { useQueries, useQuery } from '@tanstack/react-query';
import { api, kinds, thumbnailPoll, type CollectionDetail, type SearchRequest, type SearchResult } from './types';

export function useCollectionDetail(id?: number) {
  return useQuery({
    queryKey: ['collections', 'detail', id], enabled: id !== undefined,
    queryFn: ({ signal }) => api<CollectionDetail>(`/api/collections/${id}`, { signal }), retry: false,
  });
}

export function useCollectionMembers(id: number | undefined, filters: SearchRequest, pageSize: number) {
  const detail = useCollectionDetail(id);
  const counts = detail.data?.member_types ?? {};
  const types = [...new Set([...Object.keys(kinds), ...Object.keys(counts)])]
    .filter(k => counts[k] > 0 && (!filters.kinds?.length || filters.kinds.includes(k)));
  // Paging is independent per section: 100 textures must not push the only sound off screen.
  const scope = JSON.stringify([id, filters]);
  const [paging, setPaging] = useState({ scope, pages: {} as Record<string, number> });
  const pages = paging.scope === scope ? paging.pages : {};
  function go(kind: string, page: number) {
    setPaging(prev => ({ scope, pages: { ...(prev.scope === scope ? prev.pages : {}), [kind]: page } }));
  }
  const results = useQueries({ queries: types.map(kind => {
    const body = { ...filters, kinds: [kind], collection_id: id, page: pages[kind] ?? 1, page_size: pageSize };
    return { queryKey: ['assets', body], staleTime: 1000, retry: false, refetchInterval: thumbnailPoll,
      queryFn: ({ signal }: QueryFunctionContext) => api<SearchResult>('/api/search', { method: 'POST', signal, body: JSON.stringify(body) }) };
  }) });
  const groups = types.map((kind, i) => {
    const result = results[i].data;
    return { kind, items: result?.items ?? [], total: result?.total ?? 0, page: pages[kind] ?? 1,
      last: Math.max(1, Math.ceil((result?.total ?? 0) / pageSize)), ready: !!result };
  });
  const outOfRange = groups.find(g => g.ready && g.page > g.last);
  const resetKind = outOfRange?.kind, resetPage = outOfRange?.last;
  useEffect(() => {
    if (resetKind && resetPage) setPaging(prev => ({ scope, pages: { ...(prev.scope === scope ? prev.pages : {}), [resetKind]: resetPage } }));
  }, [scope, resetKind, resetPage]);
  return { groups: groups.filter(g => g.total > 0), go, counts,
    pending: detail.isPending || results.some(r => r.isPending),
    error: detail.error?.message ?? results.find(r => r.error)?.error?.message ?? '',
    items: groups.flatMap(g => g.items), total: groups.reduce((sum, g) => sum + g.total, 0) };
}
export type MemberGroups = ReturnType<typeof useCollectionMembers>['groups'];
