import { useId, useRef, type ReactNode } from "react";
import { motion, useReducedMotion } from "motion/react";
import { SPRING_LAYOUT, SPRING_PRESS } from "../../vendor/motion-ui/ease";

type Option<T extends string> = { value: T; label: string; icon?: ReactNode };

/** A controlled selector. Supply panelId for tabs; view and mode toggles stay buttons. */
export function SegmentedControl<T extends string>({
  label,
  value,
  options,
  onChange,
  panelId,
  iconsOnly = false,
}: {
  label: string;
  value: T;
  options: readonly Option<T>[];
  onChange: (value: T) => void;
  panelId?: string;
  iconsOnly?: boolean;
}) {
  const group = useId();
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const reduce = useReducedMotion();
  return (
    <div
      className={"segments" + (iconsOnly ? " icons-only" : "")}
      role={panelId ? "tablist" : "group"}
      aria-label={label}
    >
      {options.map((option, index) => {
        const selected = value === option.value;
        return (
          <motion.button
            key={option.value}
            type="button"
            ref={(el) => {
              buttons.current[index] = el;
            }}
            role={panelId ? "tab" : undefined}
            id={panelId && `${panelId}-${option.value}`}
            aria-controls={panelId}
            aria-pressed={panelId ? undefined : selected}
            aria-selected={panelId ? selected : undefined}
            tabIndex={panelId && !selected ? -1 : 0}
            aria-label={option.label}
            title={iconsOnly ? option.label : undefined}
            onClick={() => onChange(option.value)}
            onKeyDown={(e) => {
              const n = options.length;
              const target = {
                ArrowRight: (index + 1) % n,
                ArrowLeft: (index + n - 1) % n,
                Home: 0,
                End: n - 1,
              }[e.key];
              if (target === undefined) return;
              e.preventDefault();
              onChange(options[target].value);
              buttons.current[target]?.focus();
            }}
            whileTap={reduce ? undefined : { scale: 0.97 }}
            transition={SPRING_PRESS}
          >
            {selected && (
              <motion.i
                aria-hidden="true"
                className="segment-active"
                layoutId={reduce ? undefined : group}
                transition={SPRING_LAYOUT}
              />
            )}
            {option.icon}
            {!iconsOnly && <span>{option.label}</span>}
          </motion.button>
        );
      })}
    </div>
  );
}
