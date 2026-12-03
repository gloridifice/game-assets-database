import { useLayoutEffect, useState } from "react";
import { Button } from "@astryxdesign/core/Button";
import { Minus, Plus } from "lucide-react";

const fullWidth = Number.POSITIVE_INFINITY;
const sizes = [145, 175, 210, 260, 340, 440, 600, 820, fullWidth];
const defaultSize = 210;
const keys = {
  library: "asset-card-size",
  favorites: "favorite-card-size",
  directory: "collection-card-size",
  members: "collection-member-card-size",
};
type Scope = keyof typeof keys;
type Controls = { shrink?: () => void; enlarge?: () => void };

function readSize(scope: Scope) {
  const size = Number(localStorage.getItem(keys[scope]));
  return sizes.includes(size) || (scope === "library" && size >= 145 && size <= 340)
    ? size : defaultSize;
}

// Measure the toolbar's content width, which is also the grid width, even when
// results are loading or the user is in list view.
export function useGridPreview(scope: Scope) {
  const [preferences, setPreferences] = useState(() => ({
    library: readSize("library"),
    favorites: readSize("favorites"),
    directory: readSize("directory"),
    members: readSize("members"),
  }));
  const [element, setElement] = useState<HTMLDivElement | null>(null);
  const [{ width, narrow }, setLayout] = useState({ width: 0, narrow: false });
  useLayoutEffect(() => {
    if (!element) return;
    const measure = () => {
      const width = element.getBoundingClientRect().width;
      const narrow = window.innerWidth <= 660;
      setLayout((prev) => prev.width === width && prev.narrow === narrow ? prev : { width, narrow });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    window.addEventListener("resize", measure);
    measure();
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [element]);

  const directory = scope === "directory";
  const gap = directory ? 16 : narrow ? 9 : scope === "members" ? 14 : 15;
  const fit = (size: number) => Math.max(1, Math.floor((width + gap) / (size + gap)));
  function columnsFor(size: number) {
    if (size === fullWidth) return 1;
    if (!narrow) return fit(size);
    if (directory) return fit(size === sizes[0] ? 120 : size);
    // Keep the compact two-column default; offer one large column or, where
    // there's enough room for legible asset cards, three small columns.
    if (size > defaultSize) return 1;
    if (size < defaultSize && fit(size - 30) >= 3) return 3;
    return 2;
  }

  const size = preferences[scope];
  const columns = columnsFor(size);
  // At some widths two adjacent sizes produce the same grid. Skip those stops
  // so an enabled button always changes the width of the displayed cards.
  let smaller: number | undefined;
  let larger: number | undefined;
  for (const next of sizes) {
    const count = columnsFor(next);
    if (next < size && count > columns) smaller = next;
    if (next > size && count < columns) {
      // Save the explicit full-width size when this click reaches one column,
      // so widening the window later does not split it back into columns.
      larger = count === 1 ? fullWidth : next;
      break;
    }
  }
  const choose = (next: number) => {
    setPreferences((prev) => ({ ...prev, [scope]: next }));
    localStorage.setItem(keys[scope], String(next));
  };
  return {
    toolbarRef: setElement,
    width,
    narrow,
    gap,
    columns,
    shrink: smaller === undefined ? undefined : () => choose(smaller),
    enlarge: larger === undefined ? undefined : () => choose(larger),
  };
}

export function GridPreviewButtons({ shrink, enlarge }: Controls) {
  return (
    <div className="preview-size" role="group" aria-label="预览大小">
      <Button variant="secondary" size="sm" isIconOnly label="缩小预览" title="缩小预览"
        icon={<Minus size={16} aria-hidden="true" />} isDisabled={!shrink} onClick={shrink} />
      <Button variant="secondary" size="sm" isIconOnly label="放大预览" title="放大预览"
        icon={<Plus size={16} aria-hidden="true" />} isDisabled={!enlarge} onClick={enlarge} />
    </div>
  );
}
