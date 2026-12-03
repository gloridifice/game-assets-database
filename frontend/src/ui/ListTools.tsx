import { Button } from "@astryxdesign/core/Button";
import { ArrowUpToLine } from "lucide-react";
import { useReducedMotion } from "motion/react";

export function ListTools() {
  const reduce = useReducedMotion();
  return (
    <section className="list-quick-actions" role="group" aria-label="列表工具">
      <Button
        size="sm" variant="ghost" isIconOnly label="回到顶部" title="回到顶部"
        icon={<ArrowUpToLine size={17} aria-hidden="true" />}
        onClick={() => window.scrollTo({ top: 0, behavior: reduce ? "instant" : "smooth" })}
      />
    </section>
  );
}
