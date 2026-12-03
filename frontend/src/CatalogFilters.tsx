import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { ChevronDown } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { SPRING_LAYOUT } from "../vendor/motion-ui/ease";
import { kinds, kindInfo, type Stats } from "./types";

const tabs = ["all", ...Object.keys(kinds).filter(key => key !== "other")];

export function CatalogFilters({
  value = [],
  stats,
  onChange,
}: {
  value?: string[];
  stats: Stats;
  onChange: (kinds: string[]) => void;
}) {
  const active =
    value.length === 1 ? value[0] : value.length ? undefined : "all";
  const [shown, setShown] = useState(tabs.length);
  const overflow = tabs.slice(shown);
  const inMore = !!active && overflow.includes(active);
  const bar = useRef<HTMLDivElement>(null);
  const focusAfterResize = useRef<HTMLElement | null>(null);
  const [open, setOpen] = useState(false);
  const more = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const id = useId();
  const reduce = useReducedMotion();
  useLayoutEffect(() => {
    const strip = bar.current!;
    const buttons = Array.from(strip.querySelectorAll<HTMLButtonElement>(':scope > button'));
    const menuButton = trigger.current!;
    focusAfterResize.current?.focus();
    focusAfterResize.current = null;

    function measure() {
      const gap = parseFloat(getComputedStyle(strip).columnGap) || 0;
      const available = strip.getBoundingClientRect().width;
      const widths = buttons.map(button => button.getBoundingClientRect().width);
      let used = widths.reduce((sum, width) => sum + width, 0) + gap * (widths.length - 1);
      let count = widths.length;
      if (used > available) {
        used += gap + menuButton.getBoundingClientRect().width;
        while (count > 1 && used > available) used -= widths[--count] + gap;
      }
      if (count === shown) return;
      const focused = document.activeElement;
      if (more.current?.contains(focused)) {
        const key = (focused as HTMLElement)?.dataset.kind ?? active;
        const i = key ? tabs.indexOf(key) : -1;
        focusAfterResize.current = i >= 0 && i < count ? buttons[i] : count < tabs.length ? menuButton : buttons[shown];
      } else if (buttons.slice(count).some(button => button === focused)) {
        focusAfterResize.current = menuButton;
      }
      setOpen(false);
      setShown(count);
    }
    measure();
    const observer = new ResizeObserver(measure);
    for (const el of [strip, menuButton, ...buttons]) observer.observe(el);
    return () => observer.disconnect();
  }, [shown, active, stats.total]);
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!more.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);
  const mark = (
    <motion.i
      className="type-mark"
      aria-hidden="true"
      layoutId={reduce ? undefined : id}
      transition={SPRING_LAYOUT}
    />
  );
  return (
    <div className="type-tabs" ref={bar} role="group" aria-label="资产类型">
      {tabs.map((key, index) => {
        const type = kindInfo(key);
        return (
          <button
            key={key}
            data-overflow={index >= shown || undefined}
            type="button"
            aria-pressed={active === key}
            onClick={() => {
              setOpen(false);
              onChange(key === "all" ? [] : [key]);
            }}
          >
            {active === key && index < shown && mark}
            {key === "all" ? (
              <>
                全部类型 <b>{stats.total}</b>
              </>
            ) : (
              <>
                <type.icon size={14} />
                {type.name}
              </>
            )}
          </button>
        );
      })}
      <div
        className="type-more"
        data-overflow={!overflow.length || undefined}
        ref={more}
        onBlur={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape" && open) {
            e.stopPropagation();
            setOpen(false);
            trigger.current?.focus();
          }
        }}
      >
        <button
          type="button"
          ref={trigger}
          aria-expanded={open}
          aria-controls={open ? `${id}-more` : undefined}
          data-active={inMore || undefined}
          onClick={() => setOpen(!open)}
        >
          {inMore && mark}
          {inMore ? kindInfo(active!).name : "更多"}
          <ChevronDown size={13} />
        </button>
        {open && (
          <div className="type-menu" id={`${id}-more`}>
            {overflow.map(key => {
              const type = kindInfo(key);
              return (
              <button
                type="button"
                key={key}
                aria-pressed={active === key}
                data-kind={key}
                onClick={() => {
                  onChange([key]);
                  setOpen(false);
                  trigger.current?.focus();
                }}
              >
                <type.icon size={14} />
                {type.name}
                <span>{stats.types[key] ?? 0}</span>
              </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
