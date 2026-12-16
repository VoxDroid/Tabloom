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
    swatchSurface: "#EFECE3",
    swatchAccent: "#8B5E1A",
  },
  {
    id: "soft_pink",
    label: "Terracotta Linen",
    swatchPrimary: "#8C423B",
    swatchSurface: "#F2ECE7",
    swatchAccent: "#5B5349",
  },
  {
    id: "soft_lavender",
    label: "Indigo Paper",
    swatchPrimary: "#4A527A",
    swatchSurface: "#EEEFF3",
    swatchAccent: "#7A5C32",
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
