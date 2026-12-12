import tabloomLogo from "./assets/icons/tabloom_logo.png";
import iconDeck from "./assets/icons/icon_deck.png";
import iconProfiles from "./assets/icons/icon_profiles.png";
import iconEngine from "./assets/icons/icon_engine.png";
import iconTelemetry from "./assets/icons/icon_telemetry.png";
import iconLogs from "./assets/icons/icon_logs.png";
import iconSettings from "./assets/icons/icon_settings.png";
import iconAbout from "./assets/icons/icon_about.png";
import iconPlay from "./assets/icons/icon_play.png";
import iconStop from "./assets/icons/icon_stop.png";
import iconPause from "./assets/icons/icon_pause.png";
import iconTurbo from "./assets/icons/icon_turbo.png";
import iconCdp from "./assets/icons/icon_cdp.png";
import iconProxy from "./assets/icons/icon_proxy.png";
import iconPlatform from "./assets/icons/icon_platform.png";

export const BLENDER_ICONS = {
  logo: tabloomLogo,
  deck: iconDeck,
  profiles: iconProfiles,
  engine: iconEngine,
  telemetry: iconTelemetry,
  logs: iconLogs,
  settings: iconSettings,
  about: iconAbout,
  play: iconPlay,
  stop: iconStop,
  pause: iconPause,
  turbo: iconTurbo,
  cdp: iconCdp,
  proxy: iconProxy,
  platform: iconPlatform,
} as const;

export type BlenderIconKey = keyof typeof BLENDER_ICONS;
