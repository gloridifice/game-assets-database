import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  Activity,
  Archive,
  ArrowDownUp,
  Bookmark,
  Boxes,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  Database,
  FolderGit2,
  Grid2X2,
  Heart,
  Layers,
  LayoutGrid,
  List,
  Menu,
  Pencil,
  Plus,
  Search,
  Settings2,
  SlidersHorizontal,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import { AdminViews, type AdminPage } from "./AdminViews";
import { ImportPanel } from "./ImportPanel";
import { Trash } from "./Trash";
import Inspector from "./Inspector";
import AssetGallery from "./AssetGallery";
import { CollectionMembers } from "./CollectionMembers";
import { useCollectionMembers } from "./useCollectionMembers";
import { permissions } from './LicenseFields';
import { CollectionDirectory, CollectionScope, type CollectionFilter } from "./Collections";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { BatchDialog, FilterDialog } from "./QueryDialogs";
import { Action, Empty, Modal } from "./widgets";
import { motion, useReducedMotion } from "motion/react";
import { SPRING_LAYOUT, SPRING_PRESS } from "../vendor/motion-ui/ease";
import { CatalogFilters } from "./CatalogFilters";
import { useCompactWorkspace, WorkspaceNavigation } from "./ui/Panels";
import { ListTools } from "./ui/ListTools";
import { GridPreviewButtons, useGridPreview } from "./ui/GridPreview";
import { SearchField } from "./ui/SearchField";
import { SegmentedControl } from "./ui/SegmentedControl";
import { WorkspaceHeading } from "./ui/WorkspaceHeading";
import {
  api,
  kindInfo,
  type Asset,
  thumbnailPoll,
  type TagCount,
  type RootInfo,
  type SavedQuery,
  type SearchRequest,
  type SearchResult,
  type Stats,
} from "./types";
import "./styles.css";

type Page = "library" | "favorites" | "collections" | "trash" | AdminPage;
const titles: Record<Page, string> = {
  library: "资产库",
  favorites: "我的收藏",
  collections: "资产合集",
  trash: "回收站",
  tags: "标签管理",
  projects: "引擎项目",
  index: "索引任务",
  settings: "设置",
};
const viewOptions = [
  { value: "grid", label: "网格视图", icon: <Grid2X2 size={16} /> },
  { value: "list", label: "列表视图", icon: <List size={16} /> },
] as const;
const pageSize = 36;
const initialStats: Stats = { total: 0, favorites: 0, types: {} };
const libraryViews = ["library", "favorites"];
function pageFromHash(): Page {
  const h = location.hash.slice(1).split("?")[0];
  return Object.hasOwn(titles, h) ? (h as Page) : "library";
}
function initialQuery(): SearchRequest {
  try {
    return JSON.parse(
      new URLSearchParams(location.hash.split("?")[1]).get("query") ?? "{}",
    );
  } catch {
    return {};
  }
}
function routeHash(page: Page, query: SearchRequest) {
  const entries = Object.entries(query).filter(
    ([, v]) => v !== undefined && v !== "" && (!Array.isArray(v) || v.length),
  );
  return (
    "#" +
    page +
    (entries.length
      ? "?query=" +
        encodeURIComponent(JSON.stringify(Object.fromEntries(entries)))
      : "")
  );
}
function lastName(path: string) {
  return (
    path
      .replace(/[\\/]+$/, "")
      .split(/[\\/]/)
      .pop() || path
  );
}
function NavRow({
  active,
  icon,
  children,
  count,
  onClick,
}: {
  active?: boolean;
  icon: ReactNode;
  children: ReactNode;
  count?: number;
  onClick: () => void;
}) {
  const reduce = useReducedMotion();
  return (
    <button
      className={"nav-row " + (active ? "current" : "")}
      aria-current={active ? "page" : undefined}
      onClick={onClick}
    >
      {active && (
        <motion.i
          aria-hidden="true"
          className="nav-active"
          layoutId={reduce ? undefined : "workspace-nav"}
          transition={SPRING_LAYOUT}
        />
      )}
      {icon}
      <span>{children}</span>
      {count !== undefined && <em>{count}</em>}
    </button>
  );
}

export default function App() {
  const reduce = useReducedMotion();
  const compact = useCompactWorkspace();
  const [page, setPage] = useState<Page>(pageFromHash),
    [query, setQuery] = useState<SearchRequest>(initialQuery),
    [text, setText] = useState(() => initialQuery().q ?? "");
  const [stats, setStats] = useState(initialStats);
  const client = useQueryClient();
  const [roots, setRoots] = useState<RootInfo[]>([]),
    [saved, setSaved] = useState<SavedQuery[]>([]),
    [tags, setTags] = useState<TagCount[]>([]),
    [collectionFilter, setCollectionFilter] = useState<CollectionFilter>({ q: "", tag: "" });
  const [view, setView] = useState(
    () => localStorage.getItem("asset-view") || "grid",
  );
  const [connected, setConnected] = useState(false),
    [revision, setRevision] = useState(0),
    [toast, setToast] = useState("");
  const [editingQuery, setEditingQuery] = useState<SavedQuery | null>(null);
  const [dialog, setDialog] = useState<
      "" | "import" | "filter" | "save" | "batch"
    >(""),
    [saveName, setSaveName] = useState(""),
    [saving, setSaving] = useState(false),
    [saveError, setSaveError] = useState("");
  const [detail, setDetail] = useState<Asset | null>(null),
    [selected, setSelected] = useState<number[]>([]),
    [rail, setRail] = useState(false),
    [collapseSaved, setCollapseSaved] = useState(false);
  const search = useRef<HTMLInputElement>(null),
    anchor = useRef<number | null>(null);
  const currentPage = query.page ?? 1,
    collectionId = page === "collections" ? query.collection_id : undefined,
    library = libraryViews.includes(page) || collectionId !== undefined,
    hasListTools = library || page === "collections",
    refresh = useCallback(async () => {
      setRevision((v) => v + 1);
      await Promise.all([
        client.invalidateQueries({ queryKey: ["assets"] }),
        client.invalidateQueries({ queryKey: ["collections"] }),
        client.invalidateQueries({ queryKey: ["trash"] }),
      ]);
    }, [client]);
  const preview = useGridPreview(collectionId !== undefined ? "members" :
    page === "collections" ? "directory" : page === "favorites" ? "favorites" : "library");
  const searchBody = {
    ...query,
    favorite: page === "favorites" ? true : query.favorite,
    page: currentPage,
    page_size: pageSize,
  };
  const result = useQuery({
    queryKey: ["assets", searchBody],
    refetchInterval: thumbnailPoll,
    enabled: library && collectionId === undefined,
    queryFn: ({ signal }) =>
      api<SearchResult>("/api/search", {
        method: "POST",
        signal,
        body: JSON.stringify(searchBody),
      }),
    staleTime: 1000,
    retry: false,
  });
  const members = useCollectionMembers(collectionId, query, pageSize);
  const data = collectionId !== undefined ? members : result.data ?? {
      items: [],
      total: 0,
      page: 1,
      page_size: pageSize,
    },
    loading = collectionId !== undefined ? members.pending : result.isPending,
    error = collectionId !== undefined ? members.error : result.error?.message ?? "";
  useEffect(() => {
    if (collectionId === undefined && result.data && !result.data.items.length && currentPage > 1)
      setQuery((q) => ({
        ...q,
        page: Math.max(1, Math.ceil(result.data!.total / pageSize)),
      }));
  }, [result.data, currentPage, collectionId]);
  function navigate(next: Page, newQuery: SearchRequest = {}) {
    if (
      (page === "collections" || next === "collections") &&
      (next !== page || newQuery.collection_id !== query.collection_id)
    ) {
      history.pushState(
        {
          fromCollectionList:
            page === "collections" &&
            collectionId === undefined &&
            next === "collections",
        },
        "",
        routeHash(next, newQuery),
      );
    }
    setPage(next);
    setQuery(newQuery);
    setText(newQuery.q || "");
    setDetail(null);
    setSelected([]);
    setRail(false);
  }
  function changeQuery(change: Partial<SearchRequest>) {
    const next = { ...query, ...change, page: change.page ?? 1 };
    setQuery(next);
    if ("q" in change) setText(next.q || "");
  }
  function browse(q: string) {
    navigate("library", { q });
  }
  function applySaved(s: SavedQuery) {
    const q = typeof s.query === "string" ? { q: s.query } : (s.query ?? {});
    navigate(
      q.collection_id ? "collections" : q.favorite ? "favorites" : "library",
      q,
    );
  }
  function openSave(existing: SavedQuery | null = null) {
    setRail(false);
    setEditingQuery(existing);
    setSaveName(existing?.name ?? "");
    setSaveError("");
    setDialog("save");
  }
  function clearFilters() {
    if (collectionId !== undefined)
      navigate("collections", { collection_id: collectionId });
    else navigate(page === "favorites" ? "favorites" : "library");
  }

  useEffect(() => {
    const restore = () => {
      const q = initialQuery();
      setPage(pageFromHash());
      setQuery(q);
      setText(q.q ?? "");
      setDetail(null);
      setSelected([]);
      setDialog("");
      setRail(false);
    };
    window.addEventListener("popstate", restore);
    return () => window.removeEventListener("popstate", restore);
  }, []);
  useEffect(() => {
    const hash = routeHash(page, query);
    if (location.hash !== hash) history.replaceState(history.state, "", hash);
  }, [page, query]);
  useEffect(() => {
    const timer = setTimeout(
      () =>
        setQuery((current) =>
          text === (current.q ?? "")
            ? current
            : { ...current, q: text, page: 1 },
        ),
      220,
    );
    return () => clearTimeout(timer);
  }, [text]);
  useEffect(() => {
    const ctrl = new AbortController();
    const opt = { signal: ctrl.signal };
    api<Stats>("/api/stats", opt)
      .then((s) => {
        setStats(s);
        setConnected(true);
      })
      .catch(() => {
        if (!ctrl.signal.aborted) setConnected(false);
      });
    api<RootInfo[]>("/api/roots", opt)
      .then(setRoots)
      .catch(() => {});
    api<SavedQuery[]>("/api/saved-queries", opt)
      .then(setSaved)
      .catch(() => {});
    api<TagCount[]>("/api/tags", opt)
      .then(setTags)
      .catch(() => {});
    return () => ctrl.abort();
  }, [revision]);
  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(""), 3200);
    return () => clearTimeout(timer);
  }, [toast]);
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (e.defaultPrevented || document.querySelector("dialog[open]")) return;
      if (e.key === "Escape" && !dialog) {
        setDetail(null);
        setSelected([]);
        setRail(false);
      }
      const input = (e.target as HTMLElement).closest(
        "input,textarea,select,[contenteditable=true]",
      );
      if (!library || dialog) return;
      if (
        ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") ||
        (e.key === "/" && !input)
      ) {
        e.preventDefault();
        search.current?.focus();
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a" && !input) {
        e.preventDefault();
        setSelected(data.items.map((a) => a.id));
      }
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [data.items, dialog, library]);
  function select(id: number) {
    setSelected((current) =>
      current.includes(id) ? current.filter((v) => v !== id) : [...current, id],
    );
    anchor.current = id;
  }
  function clickAsset(asset: Asset, multi: boolean, range: boolean) {
    if (range && anchor.current !== null) {
      const a = data.items.findIndex((v) => v.id === anchor.current),
        b = data.items.findIndex((v) => v.id === asset.id);
      if (a >= 0 && b >= 0) {
        setSelected((curr) => [
          ...new Set([
            ...curr,
            ...data.items
              .slice(Math.min(a, b), Math.max(a, b) + 1)
              .map((v) => v.id),
          ]),
        ]);
        return;
      }
    }
    if (multi) {
      select(asset.id);
      return;
    }
    anchor.current = asset.id;
    setDetail(asset);
  }
  function updated(next: Asset) {
    setDetail((curr) => (curr?.id === next.id ? next : curr));
    client.setQueriesData<SearchResult>({ queryKey: ["assets"] }, (curr) =>
      !curr
        ? curr
        : {
            ...curr,
            items: curr.items.map((a) => (a.id === next.id ? next : a)),
          },
    );
    refresh();
  }
  async function favorite(asset: Asset) {
    try {
      updated(
        await api<Asset>("/api/assets/" + asset.id, {
          method: "PATCH",
          body: JSON.stringify({ favorite: !asset.favorite }),
        }),
      );
    } catch (e) {
      setToast(String(e));
    }
  }
  async function openAsset(id: number) {
    try {
      setDetail(await api<Asset>("/api/assets/" + id));
    } catch (e) {
      setToast(String(e));
    }
  }
  async function save() {
    setSaving(true);
    setSaveError("");
    try {
      await api(
        "/api/saved-queries" + (editingQuery ? "/" + editingQuery.id : ""),
        {
          method: editingQuery ? "PATCH" : "POST",
          body: JSON.stringify({
            name: saveName.trim(),
            query: editingQuery?.query ?? {
              ...query,
              q: text,
              page: 1,
              favorite: page === "favorites" ? true : query.favorite,
            },
          }),
        },
      );
      setDialog("");
      refresh();
      setToast("检索已保存");
    } catch (e) {
      setSaveError(String(e));
    } finally {
      setSaving(false);
    }
  }
  async function deleteSaved(s: SavedQuery) {
    try {
      await api("/api/saved-queries/" + s.id, { method: "DELETE" });
      refresh();
      setToast("已移除保存的检索");
    } catch (e) {
      setToast(String(e));
    }
  }
  function switchView(val: string) {
    setView(val);
    localStorage.setItem("asset-view", val);
  }
  const emptyLibrary = !stats.total && collectionId === undefined;
  const criteriaCount =
    (query.kinds?.length || 0) +
    (query.tags_all?.length || 0) +
    (query.tags_any?.length || 0) +
    (query.tags_not?.length || 0) +
    Number(!!query.permission) +
    Number(!!query.min_rating) +
    Number(!!query.favorite) +
    Number(!!query.root_id) +
    Number(!!query.collection);
  const totalPages = Math.max(1, Math.ceil(data.total / pageSize));
  const root = roots.find((r) => r.id === query.root_id);
  const heading = library
    ? root?.name ||
      (root ? lastName(root.path) : query.collection) ||
      titles[page]
    : titles[page];
  const extraChips: { title: string; remove: () => void }[] = [];
  for (const [key, label] of [
    ["tags_all", "全部"],
    ["tags_any", "任一"],
    ["tags_not", "排除"],
  ] as const) {
    for (const tag of query[key] ?? [])
      extraChips.push({
        title: label + " · " + tag,
        remove: () =>
          changeQuery({ [key]: query[key]?.filter((t) => t !== tag) }),
      });
  }
  for (const kind of query.kinds ?? [])
    extraChips.push({
      title: kindInfo(kind).name,
      remove: () =>
        changeQuery({ kinds: query.kinds?.filter((k) => k !== kind) }),
    });
  if (query.permission) extraChips.push({title:permissions[query.permission], remove:()=>changeQuery({permission:undefined})});
  if (query.min_rating)
    extraChips.push({
      title: query.min_rating + " 星及以上",
      remove: () => changeQuery({ min_rating: undefined }),
    });
  if (query.favorite && page !== "favorites")
    extraChips.push({
      title: "仅收藏",
      remove: () => changeQuery({ favorite: undefined }),
    });
  if (root)
    extraChips.push({
      title: root.name || lastName(root.path),
      remove: () => changeQuery({ root_id: undefined }),
    });
  if (query.collection)
    extraChips.push({
      title: query.collection,
      remove: () => changeQuery({ collection: undefined }),
    });

  return (
    <div className="atlas-app">
      <WorkspaceNavigation open={rail} close={() => setRail(false)}>
        <div className="brand">
          <div className="brand-icon">
            <Boxes size={26} strokeWidth={1.65} />
          </div>
          <strong>
            Asset Atlas<span>游戏资产工作台</span>
          </strong>
          <button
            className="icon-button nav-dismiss"
            aria-label="关闭导航"
            onClick={() => setRail(false)}
          >
            <X size={17} />
          </button>
        </div>
        <nav className="navigation" aria-label="工作区页面">
          <div className="nav-section">
            <div className="nav-heading">工作区</div>
            <NavRow
              icon={<LayoutGrid />}
              active={page === "library" && !root && !query.collection}
              count={stats.total}
              onClick={() => navigate("library")}
            >
              全部资产
            </NavRow>
            <NavRow
              icon={<Heart />}
              active={page === "favorites"}
              count={stats.favorites}
              onClick={() => navigate("favorites")}
            >
              我的收藏
            </NavRow>
            <NavRow
              icon={<Layers />}
              active={page === "collections"}
              onClick={() => navigate("collections")}
            >
              资产合集
            </NavRow>
            <NavRow
              icon={<FolderGit2 />}
              active={page === "projects"}
              onClick={() => navigate("projects")}
            >
              引擎项目
            </NavRow>
            <NavRow icon={<Trash2 />} active={page === "trash"} onClick={() => navigate("trash")}>
              回收站
            </NavRow>
          </div>
          <div className="nav-section">
            <div className="nav-heading">
              <button
                aria-expanded={!collapseSaved}
                onClick={() => setCollapseSaved(!collapseSaved)}
              >
                已存检索 {collapseSaved ? <ChevronRight /> : <ChevronDown />}
              </button>
              <button
                title="保存当前检索"
                aria-label="保存当前检索"
                onClick={() => openSave()}
              >
                <Plus />
              </button>
            </div>
            {!collapseSaved &&
              (saved.length ? (
                saved.map((s) => (
                  <div className="saved-row" key={s.id}>
                    <NavRow icon={<Bookmark />} onClick={() => applySaved(s)}>
                      {s.name}
                    </NavRow>
                    <button
                      title="重命名检索"
                      aria-label="重命名检索"
                      className="icon-button"
                      onClick={() => openSave(s)}
                    >
                      <Pencil size={12} />
                    </button>
                    <button
                      title="移除检索"
                      className="icon-button"
                      onClick={() => deleteSaved(s)}
                    >
                      <X size={13} />
                    </button>
                  </div>
                ))
              ) : (
                <button className="nav-muted" onClick={() => openSave()}>
                  <Bookmark size={14} /> 保存当前检索
                </button>
              ))}
          </div>
          <div className="nav-section">
            <div className="nav-heading">管理</div>
            <NavRow
              icon={<Tag />}
              active={page === "tags"}
              onClick={() => navigate("tags")}
            >
              标签管理
            </NavRow>
            <NavRow
              icon={<Activity />}
              active={page === "index"}
              onClick={() => navigate("index")}
            >
              索引任务
            </NavRow>
          </div>
        </nav>
        <div className="sidebar-bottom">
          <NavRow
            icon={<Settings2 />}
            active={page === "settings"}
            onClick={() => navigate("settings")}
          >
            设置
          </NavRow>
        </div>
      </WorkspaceNavigation>
      <div className="app-main">
        <header className="topbar">
          <div className="breadcrumb">
            <button
              className="icon-button menu-toggle"
              aria-label="打开导航"
              aria-expanded={rail}
              aria-haspopup="dialog"
              onClick={() => setRail(!rail)}
            >
              <Menu size={19} />
            </button>
            <span className="crumb-home">
              <Database size={16} />
              本地工作区
            </span>
            <ChevronRight className="crumb-divider" size={13} />
            <strong>{titles[page]}</strong>
          </div>
          <div className="top-actions">
            <span className={"connection " + (connected ? "online" : "")}>
              <i />
              {connected ? "已连接" : "连接中"}
            </span>
            {compact && hasListTools && <ListTools />}
            {library && (
              <motion.button
                className="primary-btn import-btn"
                whileTap={reduce ? undefined : { scale: 0.97 }}
                transition={SPRING_PRESS}
                onClick={() => setDialog("import")}
              >
                <Plus size={16} />
                导入资产
              </motion.button>
            )}
          </div>
        </header>
        <div className={hasListTools && !compact ? "workspace with-list-tools" : "workspace"}>
          {library ? (
            <main className="catalog">
              <CollectionScope
                id={collectionId}
                tags={tags}
                changed={refresh}
                back={() =>
                  history.state?.fromCollectionList
                    ? history.back()
                    : navigate("collections")
                }
              >
                {collectionId === undefined && (
                  <WorkspaceHeading
                    atlas
                    title={heading}
                    kicker={
                      page === "favorites" ? "FAVORITES" : "ASSET CATALOG"
                    }
                  >
                    {page === "favorites"
                      ? "已收藏 "
                      : root
                        ? "当前目录已索引 "
                        : query.collection
                          ? "合集中共 "
                          : "已索引 "}
                    <strong>
                      {(page === "favorites"
                        ? stats.favorites
                        : root || query.collection
                          ? data.total
                          : stats.total
                      ).toLocaleString()}
                    </strong>{" "}
                    项资产
                    {page === "library" && !root && !query.collection && (
                      <span className="cover-meta">
                        {roots.length} 个资源目录
                      </span>
                    )}
                  </WorkspaceHeading>
                )}
                <div className="search-bar">
                  <SearchField
                    inputRef={search}
                    value={text}
                    onChange={setText}
                  />
                  <button
                    className={
                      "filter-button " + (criteriaCount ? "applied" : "")
                    }
                    onClick={() => setDialog("filter")}
                  >
                    <SlidersHorizontal size={16} />
                    <span>筛选</span>
                    {criteriaCount > 0 && <em>{criteriaCount}</em>}
                  </button>
                  <button
                    className="square-button"
                    title="保存当前检索"
                    aria-label="保存当前检索"
                    onClick={() => openSave()}
                  >
                    <Bookmark size={16} />
                  </button>
                </div>
                <CatalogFilters
                  key={page}
                  value={query.kinds}
                  stats={collectionId === undefined ? stats : {total: Object.values(members.counts).reduce((a,b) => a+b,0), types: members.counts, favorites: 0}}
                  onChange={(kinds) => changeQuery({ kinds })}
                />
                {extraChips.length > 0 && (
                  <div className="active-chips">
                    {extraChips.map((chip, i) => (
                      <button
                        title={"移除筛选：" + chip.title}
                        onClick={chip.remove}
                        key={i}
                      >
                        {chip.title}
                        <X size={11} />
                      </button>
                    ))}
                    <button onClick={clearFilters}>清除</button>
                  </div>
                )}
                <div className="list-toolbar" ref={preview.toolbarRef}>
                  <div className="result-actions">
                    {selected.length ? (
                      <>
                        <button
                          className="icon-button"
                          aria-label="清空选择"
                          onClick={() => setSelected([])}
                        >
                          <X size={15} />
                        </button>
                        <strong>已选 {selected.length} 项</strong>
                        <button
                          className="text-button"
                          onClick={() => setDialog("batch")}
                        >
                          <Pencil size={13} /> 批量编辑
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          className="all-checkbox"
                          aria-label="选择本页所有资产"
                          disabled={!data.items.length}
                          title="选择本页所有资产"
                          onClick={() =>
                            setSelected(data.items.map((a) => a.id))
                          }
                        />
                        <strong>
                          {loading
                            ? "正在检索…"
                            : data.total.toLocaleString() + " 项资产"}
                        </strong>
                      </>
                    )}
                    {view === "grid" && <GridPreviewButtons shrink={preview.shrink} enlarge={preview.enlarge} />}
                  </div>
                  <div className="view-options">
                    <label className="sort">
                      <ArrowDownUp size={14} />
                      <select
                        aria-label="排序方式"
                        value={query.sort ?? "updated"}
                        onChange={(e) => changeQuery({ sort: e.target.value })}
                      >
                        <option value="updated">最近更新</option>
                        <option value="relevance">相关度</option>
                        <option value="name">名称排序</option>
                        <option value="rating">最高评级</option>
                        <option value="created">最近添加</option>
                        <option value="size">文件大小</option>
                      </select>
                      <ChevronDown size={11} />
                    </label>
                    <SegmentedControl
                      label="浏览视图"
                      value={view}
                      onChange={switchView}
                      options={viewOptions}
                      iconsOnly
                    />
                  </div>
                </div>
                {error ? (
                  <Empty icon={<CircleAlert />} heading="检索失败">
                    <p role="alert">{error}</p>
                    <Action label="重试" onClick={refresh} />
                  </Empty>
                ) : !data.items.length &&
                  !loading &&
                  collectionId !== undefined &&
                  !text &&
                  !criteriaCount ? (
                  <Empty icon={<Layers />} heading="还没有成员资产">
                    <p>点击「添加成员」从资产库选择。封面不会作为成员显示。</p>
                  </Empty>
                ) : !data.items.length && !loading ? (
                  <Empty
                    icon={emptyLibrary ? <Archive /> : <Search />}
                    heading={
                      emptyLibrary ? "导入第一个资产目录" : "没有符合条件的资产"
                    }
                  >
                    <p>
                      {emptyLibrary
                        ? "选取本地目录，索引模型、纹理与游戏项目。"
                        : "试试其他关键词，或调整当前筛选条件。"}
                    </p>
                    <Action
                      primary
                      label={emptyLibrary ? "导入资产" : "清除筛选"}
                      onClick={
                        emptyLibrary ? () => setDialog("import") : clearFilters
                      }
                    />
                  </Empty>
                ) : collectionId !== undefined ? (
                  <CollectionMembers key={collectionId} groups={members.groups} go={members.go} columns={preview.columns} gap={preview.gap} view={view} detailId={detail?.id}
                    selected={selected} open={clickAsset} toggle={select} favorite={favorite}/>
                ) : (
                  <AssetGallery
                    items={data.items}
                    detailId={detail?.id}
                    selected={selected}
                    layout={preview}
                    view={view}
                    open={clickAsset}
                    toggle={select}
                    favorite={favorite}
                  />
                )}
                {collectionId === undefined && totalPages > 1 && (
                  <div className="pagination">
                    <button
                      className="quiet-button"
                      disabled={currentPage <= 1}
                      onClick={() => changeQuery({ page: currentPage - 1 })}
                    >
                      <ChevronLeft size={14} />
                      上一页
                    </button>
                    <span>
                      {currentPage} / {totalPages}
                    </span>
                    <button
                      className="quiet-button"
                      disabled={currentPage >= totalPages}
                      onClick={() => changeQuery({ page: currentPage + 1 })}
                    >
                      下一页
                      <ChevronRight size={14} />
                    </button>
                  </div>
                )}
              </CollectionScope>
            </main>
          ) : page === "collections" ? (
            <main className="admin-wrap">
              <CollectionDirectory
                tags={tags}
                changed={refresh}
                filter={collectionFilter}
                setFilter={setCollectionFilter}
                preview={preview}
                open={(id) => navigate("collections", { collection_id: id })}
              />
            </main>
          ) : page === "trash" ? (
            <main className="admin-wrap"><Trash changed={refresh} /></main>
          ) : (
            <main className="admin-wrap">
              <AdminViews
                page={page as AdminPage}
                onBrowse={browse}
                onImport={() => setDialog("import")}
                onChanged={refresh}
              />
            </main>
          )}
          {!compact && hasListTools && <ListTools />}
          {library && detail && (
            <Inspector
              key={detail.id}
              asset={detail}
              onClose={() => setDetail(null)}
              onChanged={updated}
              onDeleted={() => {
                setDetail(null);
                setSelected((ids) => ids.filter((v) => v !== detail.id));
                refresh();
              }}
              onNavigate={openAsset}
              onTag={(tag) => {
                navigate("library", { tags_all: [tag] });
              }}
              onNotify={setToast}
            />
          )}
        </div>
      </div>
      {dialog === "import" && (
        <ImportPanel
          onClose={() => setDialog("")}
          onImported={(cid) => {
            if (cid !== undefined) navigate("collections", { collection_id: cid });
            else navigate("index");
            refresh();
          }}
        />
      )}
      {dialog === "filter" && (
        <FilterDialog
          query={{ ...query, q: text }}
          tags={tags}
          close={() => setDialog("")}
          onApply={(q) => {
            setQuery(
              collectionId === undefined
                ? q
                : { ...q, collection_id: collectionId },
            );
            setText(q.q ?? "");
            setDialog("");
          }}
        />
      )}
      {dialog === "batch" && (
        <BatchDialog
          ids={selected}
          close={() => setDialog("")}
          onDone={() => {
            setDialog("");
            setSelected([]);
            setDetail(null);
            refresh();
            setToast("批量编辑已保存");
          }}
        />
      )}
      {dialog === "save" && (
        <Modal
          title={editingQuery ? "重命名检索" : "保存检索"}
          close={() => setDialog("")}
        >
          <form
            className="structured-form"
            onSubmit={(e) => {
              e.preventDefault();
              void save();
            }}
          >
            <label>
              检索名称
              <input
                autoFocus
                required
                value={saveName}
                onChange={(e) => setSaveName(e.target.value)}
                placeholder="例如：高评分环境模型"
              />
            </label>
            {saveError && <p className="error">{saveError}</p>}
            <div className="dialog-actions">
              <Action label="取消" onClick={() => setDialog("")} />
              <button
                className="primary-btn"
                disabled={!saveName.trim() || saving}
              >
                <Bookmark size={14} />
                保存
              </button>
            </div>
          </form>
        </Modal>
      )}
      {toast && (
        <div className="toast" role="status">
          <CircleCheck size={17} />
          {toast}
          <button aria-label="关闭提示" onClick={() => setToast("")}>
            <X size={14} />
          </button>
        </div>
      )}
    </div>
  );
}
