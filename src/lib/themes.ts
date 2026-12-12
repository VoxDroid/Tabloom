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
    swatchPrimary: "#38bdf8",
    swatchSurface: "#172033",
    swatchAccent: "#fbbf24",
  },
  {
    id: "light_blue",
    label: "Light Blue",
    swatchPrimary: "#0284c7",
    swatchSurface: "#e0f2fe",
    swatchAccent: "#f59e0b",
  },
  {
    id: "dark_green",
    label: "Dark Green",
    swatchPrimary: "#34d399",
    swatchSurface: "#102820",
    swatchAccent: "#fbbf24",
  },
  {
    id: "light_green",
    label: "Light Green",
    swatchPrimary: "#059669",
    swatchSurface: "#dcfce7",
    swatchAccent: "#0284c7",
  },
  {
    id: "soft_pink",
    label: "Soft Pink",
    swatchPrimary: "#fb7185",
    swatchSurface: "#fff1f2",
    swatchAccent: "#8b5cf6",
  },
  {
    id: "soft_lavender",
    label: "Soft Lavender",
    swatchPrimary: "#8b5cf6",
    swatchSurface: "#f3e8ff",
    swatchAccent: "#ec4899",
  },
];

export function applyTheme(theme: ThemeId, fontSize: number): void {
  if (typeof document !== "undefined") {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.style.setProperty("--studio-font-size", `${fontSize}px`);
  }
}
