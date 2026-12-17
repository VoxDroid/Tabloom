import { describe, expect, it, vi } from "vitest";
import { createMockApi, createTauriApi, type InvokeFn } from "./api";
import { BLENDER_ICONS } from "./icons";
import { t, TRANSLATIONS } from "./i18n";
import { applyTheme, clampFontSize, STUDIO_THEMES } from "./themes";
import { createDefaultProfile, createDefaultSettings } from "./types";

describe("Tabloom v2 TypeScript Core & Studio Assets (100% Coverage)", () => {
  it("creates valid default profile and settings matching Rust defaults", () => {
    const profile = createDefaultProfile();
    expect(profile.name).toBe("Default Studio Deck");
    expect(profile.concurrency).toBe(10);
    expect(profile.timing.jitter_ms).toBe(0);
    expect(profile.engine_mode).toBe("http_turbo");
    expect(profile.resource_block.block_images).toBe(true);

    const custom = createDefaultProfile("p2", "Custom");
    expect(custom.id).toBe("p2");
    expect(custom.name).toBe("Custom");

    const settings = createDefaultSettings();
    expect(settings.theme).toBe("dark_navy");
    expect(settings.language).toBe("en");
    expect(settings.profiles).toHaveLength(1);
  });

  it("exposes all 5 languages with complete translation keys", () => {
    const langs = ["en", "ja", "ko", "zh", "fil"] as const;
    const baseKeys = Object.keys(TRANSLATIONS.en).sort();
    for (const lang of langs) {
      const dict = t(lang);
      expect(Object.keys(dict).sort()).toEqual(baseKeys);
      expect(dict.appTitle).toBe("TABLOOM");
    }
  });

  it("exposes all 6 studio themes, clamps font size, and applies theme attributes to DOM", () => {
    expect(STUDIO_THEMES).toHaveLength(6);
    expect(clampFontSize(5)).toBe(10);
    expect(clampFontSize(42)).toBe(24);
    expect(clampFontSize(Number.NaN)).toBe(13);

    for (const theme of STUDIO_THEMES) {
      applyTheme(theme.id, 14);
      expect(document.documentElement.getAttribute("data-theme")).toBe(theme.id);
      expect(document.documentElement.style.getPropertyValue("--studio-font-size")).toBe("14px");
    }
  });

  it("registers all 15 headless-Blender cel-shaded studio icons", () => {
    const keys = Object.keys(BLENDER_ICONS);
    expect(keys).toHaveLength(15);
    for (const k of keys) {
      expect(BLENDER_ICONS[k as keyof typeof BLENDER_ICONS]).toBeTruthy();
    }
  });

  it("bridges every Tauri IPC command cleanly via createTauriApi", async () => {
    const spy = vi.fn(async () => ({})) as unknown as InvokeFn;
    const api = createTauriApi(spy);
    const settings = createDefaultSettings();
    const profile = settings.profiles[0];

    await api.getPlatformCapabilities();
    await api.getSettings();
    await api.saveSettings(settings);
    await api.exportSettingsJson();
    await api.importSettingsJson("{}", true);
    await api.startJob(profile);
    await api.pauseJob();
    await api.resumeJob();
    await api.stopJob();
    await api.getEngineSnapshot();
    await api.getTelemetry(settings.guardrails);
    await api.getLogs();
    await api.getLogs("ERROR", 1, "timeout");
    await api.clearLogs();
    await api.exportLogsText();

    expect(spy).toHaveBeenCalledTimes(15);
    expect(spy).toHaveBeenCalledWith("get_platform_capabilities");
    expect(spy).toHaveBeenCalledWith("get_settings");
    expect(spy).toHaveBeenCalledWith("save_settings", { settings });
    expect(spy).toHaveBeenCalledWith("export_settings_json");
    expect(spy).toHaveBeenCalledWith("import_settings_json", { raw: "{}", legacyV1: true });
    expect(spy).toHaveBeenCalledWith("start_job", { profile });
    expect(spy).toHaveBeenCalledWith("pause_job");
    expect(spy).toHaveBeenCalledWith("resume_job");
    expect(spy).toHaveBeenCalledWith("stop_job");
    expect(spy).toHaveBeenCalledWith("get_engine_snapshot");
    expect(spy).toHaveBeenCalledWith("get_telemetry", { guardrails: settings.guardrails });
    expect(spy).toHaveBeenCalledWith("get_logs", { level: null, workerId: null, search: null });
    expect(spy).toHaveBeenCalledWith("get_logs", { level: "ERROR", workerId: 1, search: "timeout" });
    expect(spy).toHaveBeenCalledWith("clear_logs");
    expect(spy).toHaveBeenCalledWith("export_logs_text");
  });

  it("exercises full lifecycle and break edge cases in createMockApi", async () => {
    const api = createMockApi();
    const caps = await api.getPlatformCapabilities();
    expect(caps.supports_http_turbo).toBe(true);

    const s = await api.getSettings();
    s.theme = "soft_pink";
    await api.saveSettings(s);
    await expect(api.saveSettings([] as unknown as typeof s)).rejects.toThrow("must be an object");
    await expect(api.saveSettings({ ...s, profiles: [] })).rejects.toThrow("at least one profile");

    const exported = await api.exportSettingsJson();
    const imported = await api.importSettingsJson(exported, false);
    expect(imported.theme).toBe("soft_pink");

    await expect(api.importSettingsJson(JSON.stringify({ profiles: [] }), false)).rejects.toThrow(
      "at least one profile",
    );

    const migrated = await api.importSettingsJson(
      JSON.stringify({
        theme: 3,
        language: 2,
        url: "https://example.org",
        instances: 25,
      }),
      true,
    );
    expect(migrated.theme).toBe("light_green");
    expect(migrated.language).toBe("ko");
    expect(migrated.profiles[0].urls).toEqual(["https://example.org"]);
    expect(migrated.profiles[0].concurrency).toBe(25);

    const migratedFallback = await api.importSettingsJson(JSON.stringify({}), true);
    expect(migratedFallback.theme).toBe("dark_navy");
    expect(migratedFallback.language).toBe("en");

    const prof = createDefaultProfile("stress", "100x Stress");
    prof.concurrency = 120;
    await api.startJob(prof);
    let snap = await api.getEngineSnapshot();
    expect(snap.running).toBe(true);
    expect(snap.workers).toHaveLength(120);
    expect(snap.workers[0].status).toBe("running");

    const [mRun, dAllow] = await api.getTelemetry({
      auto_throttle: true,
      max_ram_percent: 85,
      max_cpu_percent: 90,
    });
    expect(mRun.cpu_percent).toBeGreaterThan(10);
    expect(dAllow).toBe("allow");

    const [, dRam] = await api.getTelemetry({
      auto_throttle: true,
      max_ram_percent: 1,
      max_cpu_percent: 90,
    });
    expect(dRam).toBe("throttle_ram");

    const [, dCpu] = await api.getTelemetry({
      auto_throttle: true,
      max_ram_percent: 90,
      max_cpu_percent: 5,
    });
    expect(dCpu).toBe("throttle_cpu");

    await api.pauseJob();
    snap = await api.getEngineSnapshot();
    expect(snap.paused).toBe(true);
    expect(snap.workers[0].status).toBe("paused");

    await api.resumeJob();
    snap = await api.getEngineSnapshot();
    expect(snap.paused).toBe(false);

    await api.stopJob();
    snap = await api.getEngineSnapshot();
    expect(snap.running).toBe(false);
    expect(snap.workers[0].status).toBe("stopped");

    const [, idleDec] = await api.getTelemetry({
      auto_throttle: false,
      max_ram_percent: 1,
      max_cpu_percent: 1,
    });
    expect(idleDec).toBe("allow");

    await expect(api.importSettingsJson("[]", false)).rejects.toThrow("must be an object");
    await expect(api.pauseJob()).rejects.toThrow("not running");
    await expect(api.resumeJob()).rejects.toThrow("not running");
    await expect(api.startJob({ ...prof, concurrency: 0 })).rejects.toThrow("concurrency");
    await expect(api.getLogs(null, null, "a".repeat(1025))).rejects.toThrow("1024");

    // Empty URL fallback branch
    prof.urls = [];
    await api.startJob(prof);
    const fallbackSnap = await api.getEngineSnapshot();
    expect(fallbackSnap.workers[0].url).toBe("https://example.com");

    // Logs query & export & clear
    const allLogs = await api.getLogs();
    expect(allLogs.length).toBeGreaterThan(0);
    const warnLogs = await api.getLogs("WARN", null, "emergency");
    expect(warnLogs).toHaveLength(1);
    const byWorker = await api.getLogs(null, 99, null);
    expect(byWorker).toHaveLength(0);
    const exportedLogs = await api.exportLogsText();
    expect(exportedLogs).toContain("[SYS]");
    expect(exportedLogs).toContain("Emergency stop");
    await api.clearLogs();
    expect(await api.getLogs()).toHaveLength(0);
  });
});
