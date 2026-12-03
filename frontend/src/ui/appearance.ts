export type Appearance = "light" | "dark" | "system";
const key = "asset-theme";
const scheme = matchMedia("(prefers-color-scheme: dark)");
export function readAppearance(): Appearance {
  const saved = localStorage.getItem(key);
  return saved === "light" || saved === "system" ? saved : "dark";
}
function applyAppearance() {
  const mode = readAppearance();
  document.documentElement.dataset.theme =
    mode === "system" ? (scheme.matches ? "dark" : "light") : mode;
}
export function setAppearance(mode: Appearance) {
  localStorage.setItem(key, mode);
  applyAppearance();
}
export function followAppearance() {
  applyAppearance();
  scheme.addEventListener("change", applyAppearance);
  return () => scheme.removeEventListener("change", applyAppearance);
}
