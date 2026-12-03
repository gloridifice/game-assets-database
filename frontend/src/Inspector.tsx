import { useEffect, useId, useState } from "react";
import {
  ArrowDownToLine,
  Check,
  ChevronRight,
  Copy,
  ExternalLink,
  File,
  Heart,
  Link,
  ListTree,
  Pencil,
  Save,
  Star,
  Trash2,
  X,
  ZoomIn,
} from "lucide-react";
import {
  api,
  formatBytes,
  formatDate,
  kindInfo,
  tagsFrom,
  type Asset,
} from "./types";
import {LicenseDetails, LicenseFields, unknownLicense} from './LicenseFields';
import { Action, Art, Modal } from "./widgets";
import { moveToTrash } from "./trashApi";
import { DockedPanel } from "./ui/Panels";
import { AudioCard, pauseAssetAudio } from './AudioCard';
import { SegmentedControl } from "./ui/SegmentedControl";
import { CodePreview, TexturePreview } from "./MediaPreview";

import { hasModelGlb, ModelGlbPreview } from './ModelGlbPreview';

const detailTabs = [
  { value: "details", label: "概览" },
  { value: "files", label: "文件" },
  { value: "relations", label: "关联" },
] as const;

type FileRow = {
  id?: number;
  name?: string;
  path: string;
  relative_path?: string;
  size_bytes?: number;
  role?: string;
  missing?: boolean;
};
type Relation = {
  id?: number;
  source_id?: number;
  target_id?: number;
  asset_id?: number;
  kind?: string;
  relation?: string;
  name?: string;
  path?: string;
};
const metaNames: Record<string, string> = {
  width: "宽度",
  height: "高度",
  engine: "引擎",
  version: "版本",
  channels: "声道",
  duration: "时长",
  sample_rate: "采样率",
  triangles: "三角形",
  vertices: "顶点",
  meshes: "网格",
  materials: "材质",
  size: "大小",
  extension: "扩展名",
};
const metaText = (value: unknown) =>
  typeof value === "object" ? JSON.stringify(value) : String(value ?? "—");
export default function Inspector({
  asset,
  onClose,
  onChanged,
  onDeleted,
  onNavigate,
  onTag,
  onNotify,
}: {
  asset: Asset;
  onClose: () => void;
  onChanged: (asset: Asset) => void;
  onDeleted: () => void;
  onNavigate: (id: number) => void;
  onTag: (tag: string) => void;
  onNotify: (text: string) => void;
}) {
  const panelId = useId();
  const [tab, setTab] = useState("details");
  const [editing, setEditing] = useState(false),
    [busy, setBusy] = useState(false),
    [error, setError] = useState(""),
    [remove, setRemove] = useState(false),
    [zoom, setZoom] = useState(false),
    [copied, setCopied] = useState(false);
  const [name, setName] = useState(""),
    [description, setDescription] = useState(""),
    [tags, setTags] = useState(""),
    [collections, setCollections] = useState(""),
    [license, setLicense] = useState(unknownLicense),
    [inherit, setInherit] = useState(true),
    [licenseSource, setLicenseSource] = useState(''),
    [source, setSource] = useState(""),
    [comment, setComment] = useState(""),
    [reviewStatus, setReviewStatus] = useState("");
  const [files, setFiles] = useState<FileRow[]>([]),
    [relations, setRelations] = useState<Relation[]>([]),
    [code, setCode] = useState("");
  const raw = "/api/assets/" + asset.id + "/file",
    fmt = asset.format.toLowerCase().replace(/^\./, "");
  const model = asset.kind === 'model' && hasModelGlb(fmt) && asset.metadata.status !== 'missing',
    audio = asset.kind === "audio",
    shader =
      asset.kind === "shader" ||
      [
        "gd",
        "lua",
        "cs",
        "js",
        "mjs",
        "ts",
        "wgsl",
        "hlsl",
        "glsl",
        "shader",
        "compute",
        "frag",
        "vert",
        "py",
        "cpp",
        "rs",
      ].includes(fmt),
    fileImage =
      asset.kind === "texture" &&
      ["jpg", "jpeg", "webp", "png", "bmp", "gif", "avif", "svg"].includes(fmt);
  useEffect(() => {
    setName(asset.name);
    setDescription(asset.description || "");
    setTags(
      (asset.tag_origins
        ? asset.tags.filter((tag) =>
            asset.tag_origins?.[tag]?.includes("manual"),
          )
        : asset.tags
      ).join(", "),
    );
    setCollections(asset.collections.join("\n"));
    setLicense(asset.license ?? unknownLicense);
    setInherit(asset.inherit_license !== false);
    setLicenseSource(asset.license_source ?? '');
    setSource(String(asset.metadata.source ?? ""));
    setComment(String(asset.metadata.rating_comment ?? ""));
    setReviewStatus(String(asset.metadata.review_status ?? ""));
  }, [asset]);
  useEffect(() => {
    pauseAssetAudio();
    setTab("details");
    setEditing(false);
    setZoom(false);
    setRemove(false);
    setError("");
    setCopied(false);
  }, [asset.id]);
  useEffect(() => {
    const ctrl = new AbortController();
    setFiles([]);
    setRelations([]);
    setCode("");
    const options = { signal: ctrl.signal };
    if (tab === "files")
      api<FileRow[]>("/api/assets/" + asset.id + "/files", options)
        .then(setFiles)
        .catch((e) => {
          if (!ctrl.signal.aborted) setError(e.message);
        });
    if (tab === "relations")
      api<Relation[]>("/api/assets/" + asset.id + "/relations", options)
        .then(setRelations)
        .catch((e) => {
          if (!ctrl.signal.aborted) setError(e.message);
        });
    if (shader && tab === "details")
      fetch(raw, options)
        .then(async (r) => {
          if (!r.ok) throw Error(await r.text());
          setCode((await r.text()).slice(0, 24000));
        })
        .catch((e) => {
          if (!ctrl.signal.aborted) setError(e.message);
        });
    return () => ctrl.abort();
  }, [asset.id, tab, raw, shader]);
  async function patch(values: Partial<Asset>) {
    setBusy(true);
    setError("");
    try {
      const next = await api<Asset>("/api/assets/" + asset.id, {
        method: "PATCH",
        body: JSON.stringify(values),
      });
      onChanged(next);
      setEditing(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function del() {
    setBusy(true);
    setError("");
    try {
      await moveToTrash({ assets: [asset.id] });
      onDeleted();
      onNotify("资产已移到回收站");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
      setRemove(false);
    }
  }
  return (
    <DockedPanel side="right" label="资产详情" close={onClose}>
      <div className="inspect-top">
        <span>
          <ListTree size={17} /> 资产详情
        </span>
        <button
          className="icon-button"
          onClick={onClose}
          aria-label="关闭资产详情"
        >
          <X size={18} />
        </button>
      </div>
      <div className="inspect-scroll">
        <section className="inspect-heading">
          <small>
            {kindInfo(asset.kind).name} <ChevronRight size={12} />{" "}
            <b>{fmt.toUpperCase()}</b>
          </small>
          <h2>{asset.name}</h2>
        </section>
        <div className="inspect-tabs">
          <SegmentedControl
            label="详情页签"
            panelId={panelId}
            options={detailTabs}
            value={tab}
            onChange={(value) => {
              setTab(value);
              setError("");
            }}
          />
        </div>
        <div role="tabpanel" id={panelId} aria-labelledby={`${panelId}-${tab}`}>
          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
          {tab === "details" && (
            <>
              {model ? (
                <section className="model-preview" aria-label="模型预览">
                  <ModelGlbPreview assetId={asset.id} />
                </section>
              ) : audio ? (
                <div className="inspect-audio">
                  <AudioCard key={asset.id} asset={asset} />
                </div>
              ) : shader ? (
                <CodePreview text={code || "正在读取…"} />
              ) : (
                <div
                  className={"inspect-preview " + (fileImage ? "checker" : "")}
                >
                  <Art asset={asset} />
                  {fileImage && (
                    <button
                      className="zoom-btn"
                      title="查看原图"
                      onClick={() => setZoom(true)}
                    >
                      <ZoomIn size={16} />
                    </button>
                  )}
                </div>
              )}
              <div className="rating-row">
                <div>
                  <small>人工评级</small>
                  <div className="stars">
                    {[1, 2, 3, 4, 5].map((n) => (
                      <button
                        key={n}
                        title={n + " 星（再次点击可清除）"}
                        aria-label={n + " 星"}
                        disabled={busy}
                        onClick={() =>
                          patch({ rating: asset.rating === n ? 0 : n })
                        }
                      >
                        <Star
                          size={20}
                          fill={
                            (asset.rating || 0) >= n ? "currentColor" : "none"
                          }
                        />
                      </button>
                    ))}
                  </div>
                </div>
                <button
                  className={"fav-detail " + (asset.favorite ? "active" : "")}
                  title="切换收藏"
                  disabled={busy}
                  onClick={() => patch({ favorite: !asset.favorite })}
                >
                  <Heart
                    size={18}
                    fill={asset.favorite ? "currentColor" : "none"}
                  />
                </button>
              </div>
              {editing ? (
                <form
                  className="inspect-edit"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void patch({
                      name: name.trim(),
                      description,
                      tags: tagsFrom(tags),
                      collections:
                        collections === asset.collections.join("\n")
                          ? undefined
                          : collections
                              .split("\n")
                              .map((s) => s.trim())
                              .filter(Boolean),
                      license: inherit ? undefined : license,
                      inherit_license: inherit,
                      license_source: licenseSource !== (asset.license_source ?? '') ? licenseSource : undefined,
                      source,
                      comment,
                      review_status: reviewStatus,
                    });
                  }}
                >
                  <label>
                    资产名称
                    <input
                      required
                      value={name}
                      onChange={(e) => setName(e.target.value)}
                    />
                  </label>
                  <label>
                    描述
                    <textarea
                      value={description}
                      onChange={(e) => setDescription(e.target.value)}
                    />
                  </label>
                  <label>
                    标签 <small>逗号分隔</small>
                    <input
                      value={tags}
                      onChange={(e) => setTags(e.target.value)}
                    />
                  </label>
                  <label>
                    资产合集 <small>每行一个合集名称</small>
                    <textarea
                      rows={2}
                      value={collections}
                      onChange={(e) => setCollections(e.target.value)}
                    />
                  </label>
                  <label>授权来源合集<select value={licenseSource} onChange={e => setLicenseSource(e.target.value)}>
                    <option value="">未指定</option>{collections.split('\n').map(s=>s.trim()).filter(Boolean).map(s=><option key={s}>{s}</option>)}
                  </select></label>
                  <label>资产授权<select value={inherit?'inherit':'override'} onChange={e => setInherit(e.target.value==='inherit')}><option value="inherit">继承来源合集</option><option value="override">覆盖合集授权</option></select></label>
                  {!inherit && <LicenseFields value={license} change={setLicense}/>} 
                  <label>
                    来源
                    <input
                      value={source}
                      onChange={(e) => setSource(e.target.value)}
                    />
                  </label>
                  <label>
                    审核状态
                    <select
                      value={reviewStatus}
                      onChange={(e) => setReviewStatus(e.target.value)}
                    >
                      <option value="">待审核</option>
                      <option value="approved">已通过</option>
                      <option value="needs_review">需复核</option>
                      <option value="rejected">已退回</option>
                    </select>
                  </label>
                  <label>
                    评级备注
                    <textarea
                      value={comment}
                      onChange={(e) => setComment(e.target.value)}
                    />
                  </label>
                  <div className="dialog-actions">
                    <button
                      type="button"
                      className="quiet-button"
                      onClick={() => setEditing(false)}
                    >
                      取消
                    </button>
                    <button
                      className="primary-btn"
                      disabled={busy || !name.trim()}
                    >
                      <Save size={15} />
                      保存
                    </button>
                  </div>
                </form>
              ) : (
                <>
                  <section className="inspect-block">
                    <div className="section-title">
                      <h3>编目信息</h3>
                      <button
                        className="text-button"
                        onClick={() => setEditing(true)}
                      >
                        <Pencil size={13} />
                        编辑
                      </button>
                    </div>
                    {asset.description && <p>{asset.description}</p>}
                    <LicenseDetails license={asset.license}/>
                    <div className="tag-chips">
                      {asset.tags.length ? (
                        asset.tags.map((tag) => (
                          <button
                            key={tag}
                            title={(asset.tag_origins?.[tag] ?? []).join(", ")}
                            onClick={() => onTag(tag)}
                          >
                            {tag}
                          </button>
                        ))
                      ) : (
                        <button onClick={() => setEditing(true)}>
                          ＋ 添加标签
                        </button>
                      )}
                    </div>
                    <dl className="meta">
                      {Object.entries({
                        授权方式: asset.inherit_license !== false ? `继承 · ${asset.license_source || '未指定来源合集'}` : '资产单独授权',
                        旧许可备注: String(asset.metadata.license ?? ""),
                        来源: String(asset.metadata.source ?? ""),
                        审核状态:
                          (
                            {
                              approved: "已通过",
                              needs_review: "需复核",
                              rejected: "已退回",
                            } as Record<string, string>
                          )[String(asset.metadata.review_status)] || "",
                        评级备注: String(asset.metadata.rating_comment ?? ""),
                        资产合集: asset.collections.join("、"),
                      })
                        .filter(([, v]) => v)
                        .map(([k, v]) => (
                          <div key={k}>
                            <dt>{k}</dt>
                            <dd>{v}</dd>
                          </div>
                        ))}
                    </dl>
                  </section>
                  <section className="inspect-block">
                    <div className="section-title">
                      <h3>文件信息</h3>
                    </div>
                    <dl className="meta">
                      {Object.entries({
                        文件大小: formatBytes(asset.size_bytes),
                        索引时间: formatDate(asset.created_at),
                        更新时间: formatDate(asset.updated_at),
                        ...Object.fromEntries(
                          Object.entries(asset.metadata || {})
                            .filter(
                              ([k]) =>
                                ![
                                  "rating_comment",
                                  "license",
                                  "source",
                                  "review_status",
                                ].includes(k),
                            )
                            .map(([k, v]) => [metaNames[k] || k, metaText(v)]),
                        ),
                      }).map(([k, v]) => (
                        <div key={k}>
                          <dt>{k}</dt>
                          <dd>{v}</dd>
                        </div>
                      ))}
                    </dl>
                    <div className="path-line">
                      <code>{asset.path}</code>
                      <button
                        className="icon-button"
                        title="复制路径"
                        onClick={async () => {
                          try {
                            await navigator.clipboard.writeText(asset.path);
                            setCopied(true);
                          } catch (e) {
                            setError(String(e));
                          }
                        }}
                      >
                        {copied ? <Check size={15} /> : <Copy size={15} />}
                      </button>
                    </div>
                  </section>
                  <div className="inspect-links">
                    <a href={`/api/assets/${asset.id}/download`} download><ArrowDownToLine size={15}/> 下载资产及声明</a>
                    <a href={raw + "?download=true"} download>
                      <ArrowDownToLine size={15} /> 下载原文件
                    </a>
                    <button
                      className="icon-button danger"
                      aria-label="移到回收站"
                      onClick={() => setRemove(true)}
                    >
                      <Trash2 size={15} />
                    </button>
                  </div>
                </>
              )}
            </>
          )}
          {tab === "files" && (
            <section className="inspect-block">
              <h3>资产文件 · {files.length}</h3>
              {files.map((file, index) => (
                <a
                  className="related-row"
                  key={file.id ?? index}
                  href={
                    raw +
                    "?download=true&path=" +
                    encodeURIComponent(file.relative_path ?? file.path)
                  }
                  download
                >
                  <File size={18} />
                  <span>
                    {file.name || file.relative_path || file.path}
                    <small>
                      {file.missing ? "文件缺失 · " : ""}
                      {file.role}{" "}
                      {file.size_bytes != null && formatBytes(file.size_bytes)}
                    </small>
                  </span>
                  <ArrowDownToLine size={15} />
                </a>
              ))}
              {!files.length && <p>暂无文件记录</p>}
            </section>
          )}
          {tab === "relations" && (
            <section className="inspect-block">
              <h3>资产关联 · {relations.length}</h3>
              {relations.map((item, index) => {
                const outgoing = item.source_id === asset.id;
                const id = outgoing
                  ? item.target_id
                  : (item.source_id ?? item.asset_id);
                return (
                  <button
                    key={index}
                    className="related-row"
                    disabled={!id}
                    onClick={() => id && onNavigate(id)}
                  >
                    <Link size={16} />
                    <span>
                      {item.name ?? item.path ?? "资产 #" + id}
                      <small>
                        {outgoing ? "出向" : "入向"} ·{" "}
                        {(
                          {
                            contains: "包含",
                            references: "引用",
                            depends_on: "依赖",
                            uses: "使用",
                            variant_of: "变体",
                          } as Record<string, string>
                        )[item.kind ?? ""] ||
                          item.kind ||
                          item.relation}
                      </small>
                    </span>
                    <ExternalLink size={13} />
                  </button>
                );
              })}
              {!relations.length && <p>暂无已识别的依赖或引用</p>}
            </section>
          )}
        </div>
      </div>
      {zoom && (
        <TexturePreview
          name={asset.name}
          url={raw}
          onClose={() => setZoom(false)}
        />
      )}
      {remove && (
        <Modal title="移到回收站？" close={() => { if (!busy) setRemove(false); }}>
          <p>「{asset.name}」将从资产库隐藏，可在回收站还原。不会删除磁盘文件。</p>
          <div className="dialog-actions">
            <Action label="取消" onClick={() => setRemove(false)} />
            <Action label="确认移入" primary disabled={busy} onClick={del} />
          </div>
        </Modal>
      )}
    </DockedPanel>
  );
}
