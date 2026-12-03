import { useState } from "react";
import { Filter } from "lucide-react";
import {LicenseFields, PermissionFilter, unknownLicense} from './LicenseFields';
import RuleBuilder from "./RuleBuilder";
import { Action, Modal } from "./widgets";
import {
  api,
  kinds,
  tagsFrom,
  type NamedCount,
  type SearchRequest,
} from "./types";

export function FilterDialog({
  query,
  tags,
  onApply,
  close,
}: {
  query: SearchRequest;
  tags: NamedCount[];
  onApply: (query: SearchRequest) => void;
  close: () => void;
}) {
  const [draft, setDraft] = useState(query),
    [all, setAll] = useState(query.tags_all?.join(", ") ?? ""),
    [any, setAny] = useState(query.tags_any?.join(", ") ?? ""),
    [exclude, setExclude] = useState(query.tags_not?.join(", ") ?? "");
  const [text, setText] = useState(query.q ?? "");
  const choices = Object.entries(kinds).filter(([key]) => key !== "other");
  function setKind(k: string) {
    setDraft({
      ...draft,
      kinds: draft.kinds?.includes(k)
        ? draft.kinds.filter((v) => v !== k)
        : [...(draft.kinds ?? []), k],
    });
  }
  return (
    <Modal title="组合筛选" close={close}>
      <form
        className="structured-form"
        onSubmit={(e) => {
          e.preventDefault();
          onApply({
            ...draft,
            q: text,
            tags_all: tagsFrom(all),
            tags_any: tagsFrom(any),
            tags_not: tagsFrom(exclude),
            page: 1,
          });
        }}
      >
        <fieldset>
          <legend>资产类型</legend>
          <div className="choice-list">
            {choices.map(([k, v]) => (
              <button
                type="button"
                key={k}
                aria-pressed={draft.kinds?.includes(k) ?? false}
                onClick={() => setKind(k)}
              >
                <v.icon size={14} />
                {v.name}
              </button>
            ))}
          </div>
        </fieldset>
        <label>使用权限<PermissionFilter value={draft.permission} change={permission=>setDraft({...draft,permission})}/></label>
        <label>
          最低评级
          <select
            value={draft.min_rating || 0}
            onChange={(e) =>
              setDraft({
                ...draft,
                min_rating: Number(e.target.value) || undefined,
              })
            }
          >
            <option value="0">不限评级</option>
            {[1, 2, 3, 4, 5].map((n) => (
              <option key={n} value={n}>
                {n} 星及以上
              </option>
            ))}
          </select>
        </label>
        <fieldset>
          <legend>标签条件</legend>
          <small>多个标签用逗号分隔，可使用带层级的标签名。</small>
          <div className="filter-tag-fields">
            <label>
              <b>全部匹配</b>
              <input
                list="known-tags"
                value={all}
                onChange={(e) => setAll(e.target.value)}
                placeholder="环境/森林, 风格/写实"
              />
            </label>
            <label>
              <b>任一匹配</b>
              <input
                list="known-tags"
                value={any}
                onChange={(e) => setAny(e.target.value)}
                placeholder="木材, 岩石"
              />
            </label>
            <label>
              <b>排除</b>
              <input
                list="known-tags"
                value={exclude}
                onChange={(e) => setExclude(e.target.value)}
                placeholder="已弃用"
              />
            </label>
          </div>
          <datalist id="known-tags">
            {tags.map((t) => (
              <option key={t.name} value={t.name} />
            ))}
          </datalist>
        </fieldset>
        <RuleBuilder
          onInsert={(v) =>
            setText((current) =>
              current.trim() ? "(" + current.trim() + ") AND " + v : v,
            )
          }
        />
        <label>
          搜索表达式
          <input
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="(tag:forest OR tag:coast) AND rating:>=4"
          />
        </label>
        <label className="check-label">
          <input
            type="checkbox"
            checked={draft.include_descendants !== false}
            onChange={(e) =>
              setDraft({ ...draft, include_descendants: e.target.checked })
            }
          />
          包含子标签
        </label>
        <label className="check-label">
          <input
            type="checkbox"
            checked={Boolean(draft.favorite)}
            onChange={(e) =>
              setDraft({ ...draft, favorite: e.target.checked || undefined })
            }
          />
          仅收藏资产
        </label>
        <div className="dialog-actions">
          <button
            type="button"
            className="quiet-button"
            onClick={() => {
              setDraft({});
              setText("");
              setAll("");
              setAny("");
              setExclude("");
            }}
          >
            重置条件
          </button>
          <button className="primary-btn">
            <Filter size={15} />
            应用筛选
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function BatchDialog({
  ids,
  close,
  onDone,
}: {
  ids: number[];
  close: () => void;
  onDone: () => void;
}) {
  const [add, setAdd] = useState(""),
    [drop, setDrop] = useState(""),
    [rating, setRating] = useState(""),
    [favorite, setFavorite] = useState(""),
    [license, setLicense] = useState(unknownLicense),
    [writeLicense, setWriteLicense] = useState(false),
    [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  async function submit() {
    setBusy(true);
    setError("");
    try {
      const payload: Record<string, unknown> = {
        ids,
        add_tags: tagsFrom(add),
        remove_tags: tagsFrom(drop),
      };
      if (rating !== "") payload.rating = Number(rating);
      if (favorite !== "") payload.favorite = favorite === "true";
      if (writeLicense) payload.license = license;
      await api("/api/assets/batch", {
        method: "POST",
        body: JSON.stringify(payload),
      });
      onDone();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Modal title={"批量编辑 · " + ids.length + " 项"} close={close}>
      <form
        className="structured-form"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <label>
          添加标签
          <input
            value={add}
            onChange={(e) => setAdd(e.target.value)}
            placeholder="用逗号分隔"
          />
        </label>
        <label>
          移除标签
          <input
            value={drop}
            onChange={(e) => setDrop(e.target.value)}
            placeholder="用逗号分隔"
          />
        </label>
        <div className="form-cols">
          <label>
            评级
            <select value={rating} onChange={(e) => setRating(e.target.value)}>
              <option value="">保留当前值</option>
              <option value="0">清除评级</option>
              {[1, 2, 3, 4, 5].map((n) => (
                <option key={n} value={n}>
                  {n} 星
                </option>
              ))}
            </select>
          </label>
          <label>
            收藏
            <select
              value={favorite}
              onChange={(e) => setFavorite(e.target.value)}
            >
              <option value="">保留当前值</option>
              <option value="true">加入收藏</option>
              <option value="false">移出收藏</option>
            </select>
          </label>
        </div>
        <label className="check-label">
          <input
            type="checkbox"
            checked={writeLicense}
            onChange={(e) => setWriteLicense(e.target.checked)}
          />
          更新许可
        </label>
        {writeLicense && (
          <LicenseFields value={license} change={setLicense}/>
        )}
        {error && <p className="error">{error}</p>}
        <div className="dialog-actions">
          <Action label="取消" onClick={close} />
          <button
            className="primary-btn"
            disabled={
              busy ||
              !(add || drop || rating !== "" || favorite !== "" || writeLicense)
            }
          >
            {busy ? "正在保存…" : "应用更改"}
          </button>
        </div>
      </form>
    </Modal>
  );
}
