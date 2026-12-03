import { Archive, AudioLines, Box, Braces, Cuboid, File, Film, FolderGit2, Image, Layers, LayoutTemplate } from "lucide-react";

export const kinds = {
  model: { name: "模型", icon: Box },
  texture: { name: "纹理", icon: Image },
  material: { name: "材质", icon: Layers },
  project: { name: "引擎项目", icon: FolderGit2 },
  scene: { name: "场景", icon: LayoutTemplate },
  shader: { name: "着色器", icon: Braces },
  animation: { name: "动画", icon: Film },
  audio: { name: "音频", icon: AudioLines },
  package: { name: "资源包", icon: Archive },
  generic: { name: "其他", icon: File },
  other: { name: "其他", icon: Cuboid },
};
export function kindInfo(kind: string) {
  return kinds[kind as keyof typeof kinds] ?? { name: kind, icon: File };
}
export function pixelImage(width: unknown, height: unknown) {
  return [width, height].some(n => typeof n === "number" && n > 0 && n < 128);
}
export type Permission = 'commercial' | 'personal' | 'none' | 'unknown';
export interface License { type: string; statement: string; permission: Permission; purchased: boolean }
export interface Asset {
  id: number;
  name: string;
  kind: string;
  description: string;
  path: string;
  format: string;
  size_bytes: number;
  preview_url: string | null;
  tags: string[];
  rating: number | null;
  favorite: boolean;
  collections: string[];
  metadata: Record<string, unknown>;
  created_at: string | number;
  updated_at: string | number;
  license?: License | null;
  inherit_license?: boolean;
  license_source?: string | null;
  source?: string;
  comment?: string;
  tag_origins?: Record<string, string[]>;
  review_status?: string;
  project_id?: number | null;
  root_id?: string | null;
  missing?: boolean;
}
export interface NamedCount {
  name: string;
  count: number;
}
export interface TagCount extends NamedCount {
  collection_count: number;
}
export interface CollectionSummary extends NamedCount {
  license?: License | null;
  id: number;
  tags: string[];
  cover_count: number;
  primary_cover_id: number | null;
}
export interface CoverInfo {
  id: number;
  name: string;
  mime_type: string;
}
export interface CollectionDetail extends CollectionSummary {
  covers: CoverInfo[];
  member_types: Record<string, number>;
}
export interface Stats {
  total: number;
  favorites: number;
  types: Record<string, number>;
}
export interface SearchRequest {
  permission?: Permission;
  q?: string;
  kinds?: string[];
  tags_all?: string[];
  tags_any?: string[];
  tags_not?: string[];
  min_rating?: number;
  favorite?: boolean;
  collection?: string;
  collection_id?: number;
  root_id?: string;
  include_descendants?: boolean;
  sort?: string;
  page?: number;
  page_size?: number;
}
export interface SearchResult {
  items: Asset[];
  total: number;
  page: number;
  page_size: number;
}
export function thumbnailPoll(query: { state: { data?: SearchResult } }): number | false {
  return query.state.data?.items.some(a => a.kind === 'model' && ['glb','gltf'].includes(a.format) && !a.preview_url && a.metadata.status === 'available' && a.metadata.model_thumbnail !== 'failed') ? 3000 : false;
}
export interface RootInfo {
  package?: boolean;
  id: string;
  path: string;
  name?: string;
}
export interface SavedQuery {
  id: number;
  name: string;
  query: SearchRequest;
}
export function formatBytes(bytes: number) {
  if (!Number.isFinite(bytes)) return "—";
  if (bytes < 1024) return bytes + " B";
  if (bytes < 1024 ** 2) return (bytes / 1024).toFixed(1) + " KB";
  if (bytes < 1024 ** 3) return (bytes / 1024 ** 2).toFixed(1) + " MB";
  return (bytes / 1024 ** 3).toFixed(2) + " GB";
}
export function formatDate(input: string | number | undefined) {
  if (!input) return "—";
  const date = new Date(
    typeof input === "number" && input < 10 ** 12 ? input * 1000 : input,
  );
  return Number.isNaN(date.valueOf())
    ? String(input)
    : date.toLocaleDateString("zh-CN");
}
export class HttpError extends Error {
  constructor(public readonly status: number, message: string) {
    super(message);
  }
}
export async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  const headers = new Headers(init.headers);
  if (typeof init.body === "string" && !headers.has("Content-Type"))
    headers.set("Content-Type", "application/json");
  const response = await fetch(path, { ...init, headers });
  if (!response.ok) {
    const body = await response.text();
    let message = body;
    try {
      message = JSON.parse(body).error ?? body;
    } catch {
      /* Plain text response. */
    }
    throw new HttpError(response.status, message || `HTTP ${response.status}`);
  }
  if (response.status === 204) return undefined as T;
  return response.json() as Promise<T>;
}
export function tagsFrom(text: string) {
  return [
    ...new Set(
      text
        .split(/[,，\n]/)
        .map((tag) => tag.trim())
        .filter(Boolean),
    ),
  ];
}
