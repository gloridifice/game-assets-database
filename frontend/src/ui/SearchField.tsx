import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { Search, X } from "lucide-react";
import type { RefObject } from "react";
import { SPRING_SWAP } from "../../vendor/motion-ui/ease";
import styles from "../../vendor/motion-ui/search-field.module.css";

export function SearchField({
  value,
  onChange,
  inputRef,
}: {
  value: string;
  onChange: (text: string) => void;
  inputRef: RefObject<HTMLInputElement | null>;
}) {
  const reduce = useReducedMotion();
  return (
    <div
      className={`${styles.shell} catalog-search`}
      data-filled={value ? "true" : undefined}
    >
      <Search size={18} aria-hidden="true" />
      <input
        ref={inputRef}
        className={styles.input}
        aria-label="搜索资产"
        value={value}
        placeholder="搜索资产或输入查询式…"
        onChange={(e) => onChange(e.target.value)}
      />
      <span className="search-suffix">
        {value ? null : <kbd>Ctrl K</kbd>}
        <AnimatePresence initial={false}>
          {value && (
            <motion.button
              type="button"
              aria-label="清空搜索"
              title="清空搜索"
              initial={reduce ? false : { opacity: 0, scale: 0.88 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, transition: { duration: reduce ? 0 : 0.09 } }}
              transition={SPRING_SWAP}
              onClick={() => {
                onChange("");
                inputRef.current?.focus();
              }}
            >
              <X size={15} />
            </motion.button>
          )}
        </AnimatePresence>
      </span>
    </div>
  );
}
