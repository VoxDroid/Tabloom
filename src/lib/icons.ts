import tabloomLogo from "./assets/icons/tabloom_logo.png";

export const STUDIO_SVG_ICONS = {
  logo: `<svg class="ico" viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M16.2 7.5H23.6C25.5 7.5 27 9 27 10.9V20.6C27 22.5 25.5 24 23.6 24H23" stroke="var(--accent)"/>
    <path d="M5 11.5V9.4C5 7.8 6.3 6.5 7.9 6.5H13.1C14.2 6.5 15.2 7.1 15.7 8.1L16.7 10H20.1C21.7 10 23 11.3 23 12.9V22.6C23 24.2 21.7 25.5 20.1 25.5H7.9C6.3 25.5 5 24.2 5 22.6V11.5Z" fill="currentColor" fill-opacity="0.06"/>
    <circle cx="9.2" cy="9.8" r="1.05" fill="var(--accent)" stroke="none"/>
    <path d="M9.0 18.2C10.9 15.8 12.9 15.8 14.5 18.0C16.1 20.2 17.6 20.2 19.2 17.8" stroke="var(--accent)" stroke-width="2.1"/>
  </svg>`,
  deck: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M12 3.25A8.75 8.75 0 1 1 5.2 17.5" fill="currentColor" fill-opacity="0.06"/>
    <path d="M3.7 14.2A8.75 8.75 0 0 1 8.8 3.85" stroke="var(--accent)" stroke-dasharray="2.4 2.4"/>
    <path d="M9.6 8.55C9.6 7.82 10.4 7.38 11.02 7.77L16.35 11.12C16.92 11.48 16.92 12.32 16.35 12.68L11.02 16.03C10.4 16.42 9.6 15.98 9.6 15.25V8.55Z" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.18"/>
    <path d="M11.4 10.6L13.7 11.9L11.4 13.2" stroke="var(--accent)" stroke-width="1.25" stroke-opacity="0.7"/>
  </svg>`,
  profiles: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M7.5 6.8V6.1C7.5 4.95 8.45 4 9.6 4H17.9C19.05 4 20 4.95 20 6.1V13.4C20 14.55 19.05 15.5 17.9 15.5H17.2" stroke="var(--accent)" stroke-opacity="0.85"/>
    <rect x="3.8" y="7.5" width="13.6" height="12.5" rx="3" fill="currentColor" fill-opacity="0.08"/>
    <path d="M3.8 11.2H17.4" stroke-width="1.3" stroke-opacity="0.45"/>
    <circle cx="6.5" cy="9.4" r="0.7" fill="var(--accent)" stroke="none"/>
    <path d="M6.8 14.2H14.2M6.8 17H11.6" stroke-width="1.5"/>
    <circle cx="14.2" cy="17" r="0.85" fill="var(--accent)" stroke="none"/>
  </svg>`,
  engine: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="2.75" y="3.5" width="18.5" height="17" rx="3.8" fill="currentColor" fill-opacity="0.06"/>
    <path d="M6 8H8.6M13.4 8H18M6 12H12.6M17.4 12H18M6 16H7.6M12.4 16H18" stroke-width="1.5"/>
    <rect x="8.6" y="6.3" width="4.8" height="3.4" rx="1.7" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.2"/>
    <rect x="12.6" y="10.3" width="4.8" height="3.4" rx="1.7" fill="currentColor" fill-opacity="0.14"/>
    <rect x="7.6" y="14.3" width="4.8" height="3.4" rx="1.7" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.2"/>
  </svg>`,
  telemetry: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="3.6" fill="currentColor" fill-opacity="0.06"/>
    <path d="M3 8.2H21" stroke-width="1.35" stroke-opacity="0.45"/>
    <circle cx="6.2" cy="6.1" r="0.75" fill="var(--accent)" stroke="none"/>
    <circle cx="8.6" cy="6.1" r="0.75" fill="currentColor" fill-opacity="0.45" stroke="none"/>
    <path d="M6 14.4H18" stroke-width="1.1" stroke-opacity="0.25" stroke-dasharray="1.5 2"/>
    <path d="M5.5 14.4H8.2L9.9 10.6L12.3 17.1L14.2 12.8L15.6 14.4H18.2" stroke="var(--accent)" stroke-width="1.85"/>
    <circle cx="18.2" cy="14.4" r="1.1" fill="var(--accent)" stroke="none"/>
  </svg>`,
  logs: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="4" y="3" width="16" height="18" rx="3.2" fill="currentColor" fill-opacity="0.06"/>
    <path d="M4 7.5H20" stroke-width="1.35" stroke-opacity="0.45"/>
    <path d="M7.5 5.25H12.5" stroke="var(--accent)" stroke-width="1.6"/>
    <path d="M7.5 11H9.2M11.6 11H16.5" stroke-width="1.55"/>
    <path d="M7.5 14.2H9.2M11.6 14.2H16.5" stroke-width="1.55"/>
    <path d="M7.5 17.4H9.2M11.6 17.4H14.5" stroke-width="1.55"/>
    <circle cx="16.4" cy="17.4" r="1.05" fill="var(--accent)" stroke="none"/>
  </svg>`,
  settings: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M10.5 3.3C10.8 2.65 11.4 2.4 12 2.4C12.6 2.4 13.2 2.65 13.5 3.3L14.1 4.7C14.7 4.9 15.3 5.2 15.8 5.6L17.2 5.2C17.9 5 18.6 5.3 19 5.9C19.4 6.5 19.3 7.3 18.8 7.9L18 9.1C18.3 9.7 18.5 10.4 18.5 11.1L19.8 11.8C20.4 12.2 20.6 12.9 20.4 13.6C20.2 14.2 19.6 14.7 18.9 14.8L17.6 15C17.3 15.6 16.9 16.2 16.4 16.7L16.7 18.1C16.8 18.8 16.4 19.5 15.8 19.8C15.2 20.1 14.4 20 13.9 19.5L12.8 18.6C12.3 18.7 11.7 18.7 11.2 18.6L10.1 19.5C9.6 20 8.8 20.1 8.2 19.8C7.6 19.5 7.2 18.8 7.3 18.1L7.6 16.7C7.1 16.2 6.7 15.6 6.4 15L5.1 14.8C4.4 14.7 3.8 14.2 3.6 13.6C3.4 12.9 3.6 12.2 4.2 11.8L5.5 11.1C5.5 10.4 5.7 9.7 6 9.1L5.2 7.9C4.7 7.3 4.6 6.5 5 5.9C5.4 5.3 6.1 5 6.8 5.2L8.2 5.6C8.7 5.2 9.3 4.9 9.9 4.7L10.5 3.3Z" fill="currentColor" fill-opacity="0.06"/>
    <circle cx="12" cy="11.6" r="4.1" stroke-width="1.25" stroke-opacity="0.45"/>
    <circle cx="12" cy="11.6" r="2.1" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.22"/>
    <path d="M12 7.5V9.2" stroke="var(--accent)" stroke-width="1.8"/>
  </svg>`,
  about: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <circle cx="12" cy="12" r="9" fill="currentColor" fill-opacity="0.06"/>
    <circle cx="12" cy="12" r="6.2" stroke-width="1.2" stroke-opacity="0.35" stroke-dasharray="2.5 2.5"/>
    <path d="M12 11.4V16" stroke="var(--accent)" stroke-width="2.0"/>
    <path d="M10.8 16H13.2" stroke="var(--accent)" stroke-width="1.6"/>
    <circle cx="12" cy="8.2" r="1.15" fill="var(--accent)" stroke="none"/>
  </svg>`,
  play: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M5.5 5.5V18.5" stroke-width="2" stroke-opacity="0.65"/>
    <path d="M9.5 6.1C9.5 5.15 10.56 4.58 11.36 5.09L19.15 10.99C19.84 11.51 19.84 12.49 19.15 13.01L11.36 18.91C10.56 19.42 9.5 18.85 9.5 17.9V6.1Z" fill="currentColor" fill-opacity="0.16"/>
    <path d="M12.2 9.8L15.1 12L12.2 14.2" stroke-width="1.3" stroke-opacity="0.6"/>
  </svg>`,
  pause: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="5.5" y="4.5" width="4.6" height="15" rx="2.3" fill="currentColor" fill-opacity="0.14"/>
    <rect x="13.9" y="4.5" width="4.6" height="15" rx="2.3" fill="currentColor" fill-opacity="0.14"/>
    <path d="M7.8 8.5V15.5M16.2 8.5V15.5" stroke-width="1.35" stroke-opacity="0.6"/>
  </svg>`,
  stop: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="4" y="4" width="16" height="16" rx="4.2" fill="currentColor" fill-opacity="0.08"/>
    <rect x="8.2" y="8.2" width="7.6" height="7.6" rx="1.8" fill="currentColor" fill-opacity="0.22"/>
  </svg>`,
  turbo: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M13.4 3.5L5.8 13.2H12L10.6 20.5L18.2 10.8H12L13.4 3.5Z" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.16"/>
  </svg>`,
  cdp: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="3.4" fill="currentColor" fill-opacity="0.06"/>
    <path d="M3 8.8H21" stroke-width="1.4" stroke-opacity="0.5"/>
    <circle cx="6.2" cy="6.4" r="0.75" fill="var(--accent)" stroke="none"/>
    <circle cx="8.6" cy="6.4" r="0.75" fill="currentColor" fill-opacity="0.45" stroke="none"/>
    <circle cx="11" cy="6.4" r="0.75" fill="currentColor" fill-opacity="0.28" stroke="none"/>
    <path d="M7.4 12.2L10.3 14.4L7.4 16.6" stroke="var(--accent)" stroke-width="1.9"/>
    <path d="M12.6 16.6H16.6" stroke="var(--accent)" stroke-width="1.9"/>
    <path d="M13.5 12.4H16.6" stroke-width="1.35" stroke-opacity="0.4"/>
  </svg>`,
  proxy: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <circle cx="4.8" cy="12" r="2.5" fill="currentColor" fill-opacity="0.1"/>
    <circle cx="4.8" cy="12" r="0.8" fill="currentColor" stroke="none"/>
    <circle cx="19.2" cy="12" r="2.5" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.18"/>
    <circle cx="19.2" cy="12" r="0.8" fill="var(--accent)" stroke="none"/>
    <path d="M12 9.4L14.4 12L12 14.6L9.6 12Z" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.15" stroke-width="1.5"/>
    <path d="M7.2 8.2C9.6 5.2 14.4 5.2 16.8 8.2" stroke="var(--accent)"/>
    <path d="M14.9 8.2H17V6.1" stroke="var(--accent)"/>
    <path d="M16.8 15.8C14.4 18.8 9.6 18.8 7.2 15.8"/>
    <path d="M9.1 15.8H7V17.9"/>
  </svg>`,
  platform: `<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="3" y="4.5" width="12.5" height="10" rx="2.4" fill="currentColor" fill-opacity="0.06"/>
    <path d="M7 18H11.5" stroke-width="1.6"/>
    <rect x="14.5" y="9" width="6.5" height="11" rx="2" stroke="var(--accent)" fill="var(--accent)" fill-opacity="0.14"/>
    <circle cx="17.75" cy="17.6" r="0.7" fill="var(--accent)" stroke="none"/>
  </svg>`,
} as const;

export type StudioIconKey = keyof typeof STUDIO_SVG_ICONS;

// Backwards-compatible map for existing tests & PNG logo consumers
export const BLENDER_ICONS: Record<StudioIconKey, string> = {
  logo: tabloomLogo,
  deck: STUDIO_SVG_ICONS.deck,
  profiles: STUDIO_SVG_ICONS.profiles,
  engine: STUDIO_SVG_ICONS.engine,
  telemetry: STUDIO_SVG_ICONS.telemetry,
  logs: STUDIO_SVG_ICONS.logs,
  settings: STUDIO_SVG_ICONS.settings,
  about: STUDIO_SVG_ICONS.about,
  play: STUDIO_SVG_ICONS.play,
  stop: STUDIO_SVG_ICONS.stop,
  pause: STUDIO_SVG_ICONS.pause,
  turbo: STUDIO_SVG_ICONS.turbo,
  cdp: STUDIO_SVG_ICONS.cdp,
  proxy: STUDIO_SVG_ICONS.proxy,
  platform: STUDIO_SVG_ICONS.platform,
};

export type BlenderIconKey = StudioIconKey;
