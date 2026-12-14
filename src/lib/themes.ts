import type { ThemeId } from "./types";

export interface ThemeMeta {
  id: ThemeId;
  label: string;
  swatchPrimary: string;
  swatchSurface: string;
  swatchAccent: string;
}

export const STUDIO_THEMES: ThemeMeta[] = [
  {
    id: "dark_navy",
    label: "Dark Navy",
    swatchPrimary: "#7c8cff",
    swatchSurface: "#23213d",
    swatchAccent: "#ffc48c",
  },
  {
    id: "light_blue",
    label: "Light Blue",
    swatchPrimary: "#0284c7",
    swatchSurface: "#f8fafc",
    swatchAccent: "#f59e0b",
  },
  {
    id: "dark_green",
    label: "Dark Green",
    swatchPrimary: "#34d399",
    swatchSurface: "#132c24",
    swatchAccent: "#fbbf24",
  },
  {
    id: "light_green",
    label: "Light Green",
    swatchPrimary: "#059669",
    swatchSurface: "#f7fee7",
    swatchAccent: "#0284c7",
  },
  {
    id: "soft_pink",
    label: "Soft Pink",
    swatchPrimary: "#f43f5e",
    swatchSurface: "#fff1f2",
    swatchAccent: "#8b5cf6",
  },
  {
    id: "soft_lavender",
    label: "Soft Lavender",
    swatchPrimary: "#7c3aed",
    swatchSurface: "#faf5ff",
    swatchAccent: "#ec4899",
  },
];

export function clampFontSize(fontSize: number): number {
  const n = Number.isFinite(fontSize) ? Math.round(fontSize) : 13;
  return Math.min(20, Math.max(10, n));
}

export function applyTheme(theme: ThemeId, fontSize: number): void {
  if (typeof document !== "undefined") {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.style.setProperty("--studio-font-size", `${clampFontSize(fontSize)}px`);
  }
}
