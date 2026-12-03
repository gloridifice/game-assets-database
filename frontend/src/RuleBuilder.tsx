import { useState } from "react";
import { ListTree, Plus, Trash2 } from "lucide-react";

type Rule = {
  id: string;
  kind: "rule";
  field: string;
  op: string;
  value: string;
  negate: boolean;
};
type Group = {
  id: string;
  kind: "group";
  join: "AND" | "OR";
  negate: boolean;
  children: Node[];
};
type Node = Rule | Group;
const fields: Record<string, string> = {
  name: "名称",
  type: "资产类型",
  tag: "标签",
  format: "格式",
  engine: "引擎",
  license: "许可",
  rating: "评级",
  width: "纹理宽度",
  height: "纹理高度",
  size: "文件字节数",
  triangles: "三角形数",
  duration: "时长",
  updated: "更新时间",
  created: "索引时间",
  path: "路径",
  project: "项目 ID",
  collection: "资产合集",
  source: "来源",
  status: "文件状态",
};
const ordered = new Set([
  "rating",
  "width",
  "height",
  "size",
  "triangles",
  "duration",
  "updated",
  "created",
]);
const rule = (): Rule => ({
  id: crypto.randomUUID(),
  kind: "rule",
  field: "tag",
  op: "=",
  value: "",
  negate: false,
});
const group = (): Group => ({
  id: crypto.randomUUID(),
  kind: "group",
  join: "AND",
  negate: false,
  children: [rule()],
});
function expression(node: Node): string {
  let text = "";
  if (node.kind === "rule") {
    const value = node.value.trim();
    if (!value) return "";
    text =
      node.field +
      ":" +
      (ordered.has(node.field) && node.op !== "=" ? node.op : "") +
      JSON.stringify(value);
  } else {
    const children = node.children.map(expression).filter(Boolean);
    if (!children.length) return "";
    text = "(" + children.join(" " + node.join + " ") + ")";
  }
  return node.negate ? "NOT " + text : text;
}
function GroupEditor({
  value,
  change,
  removeGroup,
}: {
  value: Group;
  change: (v: Group) => void;
  removeGroup?: () => void;
}) {
  const setChild = (node: Node) =>
    change({
      ...value,
      children: value.children.map((c) => (c.id === node.id ? node : c)),
    });
  const remove = (id: string) =>
    change({ ...value, children: value.children.filter((c) => c.id !== id) });
  return (
    <section className="rule-group">
      <header className="rule-header">
        <select
          aria-label="组内条件关系"
          value={value.join}
          onChange={(e) =>
            change({ ...value, join: e.target.value as Group["join"] })
          }
        >
          <option value="AND">匹配全部 AND</option>
          <option value="OR">匹配任一 OR</option>
        </select>
        <label className="check-label">
          <input
            type="checkbox"
            checked={value.negate}
            onChange={(e) => change({ ...value, negate: e.target.checked })}
          />
          反选组
        </label>
        {removeGroup && (
          <button type="button" title="移除条件组" className="icon-button" onClick={removeGroup}>
            <Trash2 size={13} />
          </button>
        )}
      </header>
      <section className="rule-add">
        <button
          type="button"
          className="text-button"
          onClick={() =>
            change({ ...value, children: [...value.children, rule()] })
          }
        >
          <Plus size={12} />
          条件
        </button>
        <button
          type="button"
          className="text-button"
          onClick={() =>
            change({ ...value, children: [...value.children, group()] })
          }
        >
          <ListTree size={13} />
          条件组
        </button>
      </section>
      {value.children.map((child) => child.kind === "group" ? (
        <GroupEditor key={child.id} value={child} change={setChild} removeGroup={() => remove(child.id)} />
      ) : (
        <section className="rule-line" key={child.id}>
          <select
            aria-label="查询字段"
            value={child.field}
            onChange={(e) =>
              setChild({ ...child, field: e.target.value, op: "=" })
            }
          >
            {Object.entries(fields).map(([key, label]) => (
              <option key={key} value={key}>
                {label}
              </option>
            ))}
          </select>
          {ordered.has(child.field) && (
            <select
              aria-label="比较方式"
              value={child.op}
              onChange={(e) => setChild({ ...child, op: e.target.value })}
            >
              {["=", ">=", "<=", ">", "<", "!="].map((op) => (
                <option key={op}>{op}</option>
              ))}
            </select>
          )}
          <input
            aria-label="字段值"
            value={child.value}
            placeholder="值"
            onChange={(e) => setChild({ ...child, value: e.target.value })}
          />
          <button
            type="button"
            title="移除条件"
            className="icon-button"
            onClick={() => remove(child.id)}
          >
            <Trash2 size={13} />
          </button>
        </section>
      ))}

    </section>
  );
}
export default function RuleBuilder({
  onInsert,
}: {
  onInsert: (value: string) => void;
}) {
  const [tree, setTree] = useState(group);
  const text = expression(tree);
  return (
    <details className="rule-builder">
      <summary>
        <ListTree size={14} />
        可视化条件组
      </summary>
      <GroupEditor value={tree} change={setTree} />
      {text && <code>{text}</code>}
      <button
        type="button"
        className="quiet-button"
        disabled={!text}
        onClick={() => {
          onInsert(text);
          setTree(group());
        }}
      >
        加入搜索表达式
      </button>
    </details>
  );
}
