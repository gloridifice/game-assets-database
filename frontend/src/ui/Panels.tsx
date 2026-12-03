import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentPropsWithoutRef,
  type ReactNode,
} from "react";
import { X } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { SPRING_PANEL } from "../../vendor/motion-ui/ease";

// Use the browser's top layer for focus trapping, inert background and focus return.
function NativeDialog({
  close,
  children,
  ...props
}: ComponentPropsWithoutRef<"dialog"> & { close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  return (
    <dialog
      {...props}
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        e.stopPropagation(); // Escape dismisses only the top dialog, not its parent sheet.
        close();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      {children}
    </dialog>
  );
}

export function DialogFrame({
  title,
  close,
  children,
  admin = false,
}: {
  title: string;
  close: () => void;
  children: ReactNode;
  admin?: boolean;
}) {
  const id = useId();
  const reduce = useReducedMotion();
  return (
    <NativeDialog
      className={admin ? "ad-dialog" : "atlas-dialog"}
      aria-labelledby={id}
      close={close}
    >
      <motion.section
        className="dialog-surface"
        initial={reduce ? false : { opacity: 0.6, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={SPRING_PANEL}
      >
        <header>
          <h2 id={id}>{title}</h2>
          <button
            type="button"
            className="icon-button"
            aria-label="关闭"
            onClick={close}
          >
            <X size={18} />
          </button>
        </header>
        {children}
      </motion.section>
    </NativeDialog>
  );
}

const compactWorkspace = "(max-width: 660px)";

function useMediaMatch(query: string) {
  const [matches, setMatches] = useState(() => matchMedia(query).matches);
  useLayoutEffect(() => {
    const media = matchMedia(query);
    const sync = () => setMatches(media.matches);
    sync();
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, [query]);
  return matches;
}

export function useCompactWorkspace() {
  return useMediaMatch(compactWorkspace);
}

/** Keep both panes docked on desktop. Only a narrow-screen overlay is modal. */
export function DockedPanel({
  side,
  open = true,
  label,
  close,
  children,
  id,
  width,
  resizeHandle,
}: {
  side: "left" | "right";
  open?: boolean;
  label: string;
  close: () => void;
  children: ReactNode;
  id?: string;
  width?: number;
  resizeHandle?: ReactNode;
}) {
  const nav = side === "left";
  const sheet = useMediaMatch(nav ? compactWorkspace : "(max-width: 1050px)");
  const reduce = useReducedMotion();
  if (sheet && !open) return null;
  const panel = (
    <motion.aside
      id={id}
      aria-label={label}
      className={nav ? "sidebar" : "inspector"}
      style={sheet ? undefined : { width }}
      initial={
        reduce || (nav && !sheet) ? false : { x: nav ? -20 : 20, opacity: 0.5 }
      }
      animate={{ x: 0, opacity: 1 }}
      transition={SPRING_PANEL}
    >
      {children}
      {!sheet && resizeHandle}
    </motion.aside>
  );
  return sheet ? (
    <NativeDialog
      className={`sheet sheet-${side}`}
      aria-label={label}
      close={close}
    >
      {panel}
    </NativeDialog>
  ) : (
    panel
  );
}

const sidebarWidthKey = "workspace-sidebar-width";
const sidebarMin = 172;
const sidebarMax = 360;
const sidebarStep = 16;

export function WorkspaceNavigation({
  children, open, close,
}: { children: ReactNode; open: boolean; close: () => void }) {
  const id = useId();
  const [viewport, setViewport] = useState(() => window.innerWidth);
  const [preferred, setPreferred] = useState(() => {
    const saved = Number(localStorage.getItem(sidebarWidthKey));
    return saved >= sidebarMin && saved <= sidebarMax ? saved : undefined;
  });
  const drag = useRef<{ x: number; start: number; width: number; direction: number; preferred?: number } | null>(null);
  useLayoutEffect(() => {
    const measure = () => setViewport(window.innerWidth);
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);
  const max = Math.max(sidebarMin, Math.min(sidebarMax, Math.floor(viewport * 0.32)));
  const defaultWidth = viewport <= 800 ? sidebarMin : Math.max(194, Math.min(248, Math.round(viewport * 0.17)));
  const clamp = (value: number) => Math.min(max, Math.max(sidebarMin, Math.round(value)));
  const width = clamp(preferred ?? defaultWidth);
  const save = (value: number) => localStorage.setItem(sidebarWidthKey, String(value));

  return (
    <DockedPanel side="left" label="工作区导航" open={open} close={close} id={id} width={width}
      resizeHandle={
        <span
          className="sidebar-resize"
          role="separator"
          tabIndex={0}
          aria-label="调整导航栏宽度"
          aria-controls={id}
          aria-orientation="vertical"
          aria-valuemin={sidebarMin}
          aria-valuemax={max}
          aria-valuenow={width}
          onPointerDown={(e) => {
            if (!e.isPrimary || e.button !== 0) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            const direction = getComputedStyle(e.currentTarget).direction === "rtl" ? -1 : 1;
            drag.current = { x: e.clientX, start: width, width, preferred, direction };
          }}
          onPointerMove={(e) => {
            const active = drag.current;
            if (!active || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
            const next = clamp(active.start + (e.clientX - active.x) * active.direction);
            if (next !== active.width) {
              active.width = next;
              setPreferred(next);
            }
          }}
          onLostPointerCapture={() => {
            const active = drag.current;
            drag.current = null;
            if (!active) return;
            if (active.width !== active.start) save(active.width);
            else setPreferred(active.preferred);
          }}
          onKeyDown={(e) => {
            const direction = getComputedStyle(e.currentTarget).direction === "rtl" ? -1 : 1;
            const next = e.key === "ArrowLeft" ? clamp(width - sidebarStep * direction)
              : e.key === "ArrowRight" ? clamp(width + sidebarStep * direction)
              : e.key === "Home" ? sidebarMin : e.key === "End" ? max : undefined;
            if (next === undefined) return;
            e.preventDefault();
            if (next !== width) { setPreferred(next); save(next); }
          }}
        />
      }
    >
      {children}
    </DockedPanel>
  );
}
