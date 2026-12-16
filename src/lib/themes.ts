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
    label: "Sumi Ink & Celadon",
    swatchPrimary: "#7EA896",
    swatchSurface: "#1A1D1B",
    swatchAccent: "#D2AE62",
  },
  {
    id: "light_blue",
    label: "Washi & Botanical Spruce",
    swatchPrimary: "#2B5B4E",
    swatchSurface: "#ECE9E1",
    swatchAccent: "#7A5912",
  },
  {
    id: "dark_green",
    label: "Nordic Slate & Ochre",
    swatchPrimary: "#C4A47C",
    swatchSurface: "#1C2028",
    swatchAccent: "#D4A85E",
  },
  {
    id: "light_green",
    label: "Hinoki Paper & Moss",
    swatchPrimary: "#335C45",
    swatchSurface: "#EAE6DC",
    swatchAccent: "#7C5611",
  },
  {
    id: "soft_pink",
    label: "Terracotta Linen",
    swatchPrimary: "#8C423B",
    swatchSurface: "#EEE7E2",
    swatchAccent: "#7E5610",
  },
  {
    id: "soft_lavender",
    label: "Indigo Paper",
    swatchPrimary: "#444D78",
    swatchSurface: "#E9EBF1",
    swatchAccent: "#7C5712",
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
