import { useState } from "react";
import { Minus, Plus, Scan } from "lucide-react";
import { Modal } from "./widgets";
import { pixelImage } from "./types";
export function TexturePreview({
  name,
  url,
  onClose,
}: {
  name: string;
  url: string;
  onClose: () => void;
}) {
  const [scale, setScale] = useState<number | null>(null),
    [alpha, setAlpha] = useState(true);
  const [native, setNative] = useState({ width: 0, height: 0 });
  return (
    <Modal title={name} close={onClose}>
      <div className="image-tools">
        <button className="quiet-button" onClick={() => setScale(null)}>
          <Scan size={13} />
          适应
        </button>
        <button className="quiet-button" onClick={() => setScale(1)}>
          1:1
        </button>
        <button
          className="icon-button"
          aria-label="缩小"
          onClick={() => setScale((v) => Math.max(0.125, (v ?? 1) / 2))}
        >
          <Minus size={14} />
        </button>
        <span>{scale === null ? "适应" : Math.round(scale * 100) + "%"}</span>
        <button
          className="icon-button"
          aria-label="放大"
          onClick={() => setScale((v) => Math.min(8, (v ?? 1) * 2))}
        >
          <Plus size={14} />
        </button>
        <label>
          <input
            type="checkbox"
            checked={alpha}
            onChange={(e) => setAlpha(e.target.checked)}
          />
          棋盘格
        </label>
      </div>
      <div className={"texture-zoom " + (alpha ? "checker" : "")}>
        <img
          className={pixelImage(native.width, native.height) ? 'pixel-image' : undefined}
          src={url}
          alt={name}
          onLoad={(e) =>
            setNative({
              width: e.currentTarget.naturalWidth,
              height: e.currentTarget.naturalHeight,
            })
          }
          style={
            scale && native.width
              ? {
                  width: native.width * scale,
                  maxWidth: "none",
                  maxHeight: "none",
                }
              : { width: '100%', height: '60dvh', objectFit: 'contain' }
          }
        />
      </div>
      {native.width > 0 && (
        <p className="image-size">
          {native.width} × {native.height} px
        </p>
      )}
    </Modal>
  );
}
const tokenPattern =
  /(\/\/[^\n]*|\/\*[\s\S]*?\*\/|#[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b(?:void|float[234]?|vec[234]|mat[234]|int|uint|bool|return|if|else|let|var|fn|func|struct|layout|uniform|texture|sampler2D|class|extends|public|static|const|using)\b|\b\d+(?:\.\d+)?\b)/g;
export function CodePreview({ text }: { text: string }) {
  return (
    <pre className="code-preview" aria-label="源文件预览">
      <code>
        {text.split(tokenPattern).map((part, i) => {
          if (i % 2 === 0) return part;
          const style = /^(?:\/\/|\/\*|#)/.test(part)
            ? "comment"
            : /^["']/.test(part)
              ? "string"
              : /^\d/.test(part)
                ? "number"
                : "keyword";
          return (
            <span key={i} className={"syntax-" + style}>
              {part}
            </span>
          );
        })}
      </code>
    </pre>
  );
}
