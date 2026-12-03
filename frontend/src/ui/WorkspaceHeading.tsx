import { memo, type ReactNode } from "react";

// An orthographic wire study. Static SVG: no canvas, render loop or remote artwork.
const point = (x: number, z: number) => {
  const peak = (a: number, b: number, width: number) =>
    Math.exp(-((x - a) ** 2 + (z - b) ** 2) / width);
  const h =
    72 * peak(0.16, -0.08, 0.14) +
    42 * peak(-0.54, 0.2, 0.1) +
    24 * peak(0.72, -0.4, 0.13);
  return `${(215 + x * 130 + z * 60).toFixed(1)},${(105 + z * 29 - x * 15 - h).toFixed(1)}`;
};
const samples = Array.from({ length: 39 }, (_, i) => i / 19 - 1);
const mesh = [false, true].map((swap) =>
  samples
    .map(
      (a) =>
        "M" + samples.map((b) => (swap ? point(b, a) : point(a, b))).join(" L"),
    )
    .join(" "),
);
const SurfaceStudy = memo(function SurfaceStudy() {
  return (
    <svg
      className="surface-study"
      viewBox="0 0 430 158"
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      <g stroke="currentColor" strokeWidth=".65" strokeLinejoin="round">
        <path opacity=".80" d={mesh[0]} />
        <path opacity=".50" d={mesh[1]} />
      </g>
      <g stroke="currentColor" opacity=".55">
        <path d="M18 22h10m-5-5v10m372 109h10m-5-5v10" />
      </g>
    </svg>
  );
});

export function WorkspaceHeading({
  kicker,
  title,
  children,
  action,
  atlas = false,
}: {
  kicker: string;
  title: string;
  children: ReactNode;
  action?: ReactNode;
  atlas?: boolean;
}) {
  return (
    <header className={"workspace-heading" + (atlas ? " atlas-cover" : "")}>
      {atlas && <SurfaceStudy />}
      <div className="heading-copy">
        <div className="eyebrow" aria-hidden="true">
          <i />
          {kicker}
        </div>
        <h1>{title}</h1>
        <p>{children}</p>
      </div>
      {action}
    </header>
  );
}
