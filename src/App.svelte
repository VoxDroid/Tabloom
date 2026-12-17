<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { createMockApi, createTauriApi, type TabloomApi } from "./lib/api";
  import { STUDIO_SVG_ICONS } from "./lib/icons";
  import { t } from "./lib/i18n";
  import { applyTheme, clampFontSize, STUDIO_THEMES } from "./lib/themes";
  import {
    createDefaultProfile,
    createDefaultSettings,
    type AppSettings,
    type EngineMode,
    type EngineSnapshot,
    type JobProfile,
    type Language,
    type LogEntry,
    type LogLevel,
    type PlatformCapabilities,
    type ProxyRotation,
    type SystemMetrics,
    type ThrottleDecision,
  } from "./lib/types";

  type NavTab = "deck" | "profiles" | "engine" | "telemetry" | "logs" | "settings" | "about";
  type StatusBanner = { kind: "error" | "info"; text: string };

  let { api: providedApi }: { api?: TabloomApi } = $props();

  const isTauriRuntime =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  const defaultApi: TabloomApi = isTauriRuntime ? createTauriApi(invoke) : createMockApi();
  const api = $derived(providedApi ?? defaultApi);

  const WORKERS_PER_PAGE = 100;

  let activeTab = $state<NavTab>("deck");
  let settings = $state<AppSettings>(createDefaultSettings());
  let platformCaps = $state<PlatformCapabilities | null>(null);
  let snapshot = $state<EngineSnapshot>({
    running: false,
    paused: false,
    engine_mode: "http_turbo",
    total_workers: 0,
    active_workers: 0,
    completed_cycles: 0,
    total_errors: 0,
    workers: [],
  });
  let metrics = $state<SystemMetrics>({
    cpu_percent: 0,
    ram_used_mb: 0,
    ram_total_mb: 0,
    ram_percent: 0,
    disk_used_gb: 0,
    disk_total_gb: 0,
    disk_percent: 0,
  });
  let throttle = $state<ThrottleDecision>("allow");
  let logs = $state<LogEntry[]>([]);
  let logFilter = $state<LogLevel | "ALL">("ALL");
  let logSearch = $state("");
  let statusBanner = $state<StatusBanner | null>(null);
  let importBuffer = $state("");
  let exportedLogsPreview = $state("");
  let workerPage = $state(0);

  let urlsDraft = $state(createDefaultProfile().urls.join("\n"));
  let proxiesDraft = $state("");
  let syncedProfileId = $state("");

  let actionBusy = $state(false);
  let disposed = false;
  let pollSeq = 0;
  let lastTelemetryAt = 0;
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  let saveChain: Promise<void> = Promise.resolve();

  let dict = $derived(t(settings.language));
  let activeProfile = $derived(
    settings.profiles.find((p) => p.id === settings.active_profile_id) ??
      settings.profiles[0],
  );
  let totalWorkerPages = $derived(
    Math.max(1, Math.ceil(snapshot.workers.length / WORKERS_PER_PAGE)),
  );
  let visibleWorkers = $derived(
    snapshot.workers.slice(
      workerPage * WORKERS_PER_PAGE,
      (workerPage + 1) * WORKERS_PER_PAGE,
    ),
  );
  let androidNeedsRemoteCdp = $derived(
    Boolean(
      platformCaps &&
        !platformCaps.supports_local_cdp &&
        activeProfile.engine_mode !== "http_turbo" &&
        !activeProfile.cdp_endpoint?.trim(),
    ),
  );

  $effect(() => {
    applyTheme(settings.theme, settings.font_size);
    if (typeof document !== "undefined") {
      document.documentElement.lang = settings.language;
    }
  });

  $effect(() => {
    if (activeProfile.id !== syncedProfileId) {
      syncedProfileId = activeProfile.id;
      urlsDraft = activeProfile.urls.join("\n");
      proxiesDraft = activeProfile.proxy_pool.proxies.join("\n");
    }
  });

  $effect(() => {
    if (workerPage >= totalWorkerPages) {
      workerPage = Math.max(0, totalWorkerPages - 1);
    }
  });

  function enqueueSave() {
    saveChain = saveChain.then(async () => {
      if (disposed) return;
      try {
        await api.saveSettings(settings);
      } catch (e) {
        if (!disposed) {
          statusBanner = { kind: "error", text: String(e) };
        }
      }
    });
    return saveChain;
  }

  function saveSettingsSafe(debounceMs = 0) {
    if (saveTimer !== null) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    if (debounceMs > 0) {
      saveTimer = setTimeout(() => {
        saveTimer = null;
        void enqueueSave();
      }, debounceMs);
      return;
    }
    void enqueueSave();
  }

  async function refreshState(forceAll = false) {
    const seq = ++pollSeq;
    const now = Date.now();
    const fetchTelemetry =
      forceAll ||
      ((activeTab === "deck" || activeTab === "telemetry") &&
        now - lastTelemetryAt >= 2400);
    const fetchLogs = forceAll || activeTab === "logs";
    try {
      const [nextSnap, telResult, nextLogs] = await Promise.all([
        api.getEngineSnapshot(),
        fetchTelemetry ? api.getTelemetry(settings.guardrails) : Promise.resolve(null),
        fetchLogs
          ? api.getLogs(
              logFilter === "ALL" ? null : logFilter,
              null,
              logSearch.trim() || null,
            )
          : Promise.resolve(null),
      ]);
      if (disposed || seq !== pollSeq) return;
      snapshot = nextSnap;
      if (telResult !== null) {
        metrics = telResult[0];
        throttle = telResult[1];
        lastTelemetryAt = now;
      }
      if (nextLogs !== null) {
        logs = nextLogs;
      }
    } catch (e) {
      if (!disposed) {
        statusBanner = { kind: "error", text: String(e) };
      }
    }
  }

  onMount(() => {
    disposed = false;
    let timer: ReturnType<typeof setTimeout> | null = null;

    const scheduleNextPoll = () => {
      if (disposed) return;
      timer = setTimeout(() => {
        void (async () => {
          await refreshState();
          scheduleNextPoll();
        })();
      }, 800);
    };

    void (async () => {
      try {
        const [caps, loadedSettings] = await Promise.all([
          api.getPlatformCapabilities(),
          api.getSettings(),
        ]);
        if (disposed) return;
        platformCaps = caps;
        settings = loadedSettings;
        syncedProfileId = "";
        await refreshState(true);
      } catch (e) {
        if (!disposed) {
          statusBanner = { kind: "error", text: String(e) };
        }
      }
      scheduleNextPoll();
    })();

    return () => {
      disposed = true;
      if (timer !== null) {
        clearTimeout(timer);
      }
      if (saveTimer !== null) {
        clearTimeout(saveTimer);
        saveTimer = null;
      }
    };
  });

  function updateActiveProfile(mutator: (p: JobProfile) => void, debounceMs = 0) {
    const idx = settings.profiles.findIndex((p) => p.id === activeProfile.id);
    if (idx >= 0) {
      mutator(settings.profiles[idx]);
      saveSettingsSafe(debounceMs);
    }
  }

  async function handleStart() {
    if (actionBusy) return;
    actionBusy = true;
    try {
      statusBanner = null;
      await api.startJob(activeProfile);
      await refreshState();
    } catch (e) {
      statusBanner = { kind: "error", text: String(e) };
    } finally {
      actionBusy = false;
    }
  }

  async function handlePauseResume() {
    if (actionBusy) return;
    actionBusy = true;
    try {
      if (snapshot.paused) {
        await api.resumeJob();
      } else {
        await api.pauseJob();
      }
      await refreshState();
    } catch (e) {
      statusBanner = { kind: "error", text: String(e) };
    } finally {
      actionBusy = false;
    }
  }

  async function handleStop() {
    if (actionBusy) return;
    actionBusy = true;
    try {
      await api.stopJob();
      await refreshState();
    } catch (e) {
      statusBanner = { kind: "error", text: String(e) };
    } finally {
      actionBusy = false;
    }
  }

  async function handleClearLogs() {
    try {
      await api.clearLogs();
      await refreshState();
    } catch (e) {
      statusBanner = { kind: "error", text: String(e) };
    }
  }

  function addProfile() {
    const id = `profile-${Date.now()}`;
    const p = createDefaultProfile(id, `Deck #${settings.profiles.length + 1}`);
    settings.profiles = [...settings.profiles, p];
    settings.active_profile_id = id;
    void saveSettingsSafe();
  }

  function deleteProfile(id: string) {
    if (settings.profiles.length <= 1) return;
    settings.profiles = settings.profiles.filter((p) => p.id !== id);
    if (settings.active_profile_id === id) {
      settings.active_profile_id = settings.profiles[0].id;
    }
    void saveSettingsSafe();
  }

  async function handleExportSettings() {
    try {
      importBuffer = await api.exportSettingsJson();
      statusBanner = { kind: "info", text: "Exported JSON into buffer below." };
    } catch (e) {
      statusBanner = { kind: "error", text: String(e) };
    }
  }

  async function handleImport(legacyV1: boolean) {
    try {
      settings = await api.importSettingsJson(importBuffer, legacyV1);
      syncedProfileId = "";
      statusBanner = {
        kind: "info",
        text: legacyV1 ? "Migrated legacy v1 settings!" : "Imported v2 settings!",
      };
    } catch (e) {
      statusBanner = { kind: "error", text: `Import failed: ${String(e)}` };
    }
  }

  async function handleExportLogs() {
    try {
      exportedLogsPreview = await api.exportLogsText();
      statusBanner = {
        kind: "info",
        text: exportedLogsPreview
          ? "Logs exported below."
          : "No log entries to export.",
      };
    } catch (e) {
      statusBanner = { kind: "error", text: String(e) };
    }
  }

  const navItems: { id: NavTab; icon: keyof typeof STUDIO_SVG_ICONS; label: () => string }[] = [
    { id: "deck", icon: "deck", label: () => dict.navDeck },
    { id: "profiles", icon: "profiles", label: () => dict.navProfiles },
    { id: "engine", icon: "engine", label: () => dict.navEngine },
    { id: "telemetry", icon: "telemetry", label: () => dict.navTelemetry },
    { id: "logs", icon: "logs", label: () => dict.navLogs },
    { id: "settings", icon: "settings", label: () => dict.navSettings },
    { id: "about", icon: "about", label: () => dict.navAbout },
  ];

  const engineModes: { id: EngineMode; icon: keyof typeof STUDIO_SVG_ICONS; label: () => string }[] = [
    { id: "http_turbo", icon: "turbo", label: () => dict.httpTurbo },
    { id: "pooled_cdp", icon: "cdp", label: () => dict.pooledCdp },
    { id: "dedicated_window", icon: "deck", label: () => dict.dedicatedWindow },
  ];
</script>

<div class="studio-shell">
  <aside class="studio-rail">
    <div class="brand-plate">
      <span class="ico-wrap ico-brand" aria-hidden="true">{@html STUDIO_SVG_ICONS.logo}</span>
      <div>
        <div class="brand-title">{dict.appTitle}</div>
        <div class="brand-sub">v2.0 • {platformCaps?.platform.toUpperCase() ?? "STUDIO"}</div>
      </div>
    </div>

    <nav class="nav-list" aria-label="Studio navigation">
      {#each navItems as item (item.id)}
        <button
          class="nav-btn"
          class:active={activeTab === item.id}
          aria-current={activeTab === item.id ? "page" : undefined}
          onclick={() => {
            activeTab = item.id;
            if (item.id === "logs" || item.id === "telemetry") {
              void refreshState(true);
            }
          }}
        >
          <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS[item.icon]}</span>
          <span>{item.label()}</span>
        </button>
      {/each}
    </nav>
  </aside>

  <main class="studio-main">
    {#if statusBanner}
      <div
        class="cel-panel status-banner"
        class:error={statusBanner.kind === "error"}
        role={statusBanner.kind === "error" ? "alert" : "status"}
        aria-live="polite"
      >
        <div><strong>{statusBanner.kind === "error" ? "ERROR:" : "STATUS:"}</strong> {statusBanner.text}</div>
        <button class="chip" onclick={() => (statusBanner = null)}>{dict.dismiss}</button>
      </div>
    {/if}

    {#if activeTab === "deck"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.deck}</span>
            <span>{activeProfile.name}</span>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            <button class="cel-btn primary" disabled={actionBusy || snapshot.running} onclick={handleStart}>
              <span class="ico-wrap ico-sm" aria-hidden="true">{@html STUDIO_SVG_ICONS.play}</span>
              {dict.start}
            </button>
            <button class="cel-btn warn" disabled={actionBusy || !snapshot.running} onclick={handlePauseResume}>
              <span class="ico-wrap ico-sm" aria-hidden="true">{@html STUDIO_SVG_ICONS.pause}</span>
              {snapshot.paused ? dict.resume : dict.pause}
            </button>
            <button class="cel-btn danger" disabled={actionBusy || !snapshot.running} onclick={handleStop}>
              <span class="ico-wrap ico-sm" aria-hidden="true">{@html STUDIO_SVG_ICONS.stop}</span>
              {dict.stop}
            </button>
          </div>
        </div>

        <div class="kpi-strip" style="margin-bottom: 14px;">
          <div class="kpi-box">
            <div class="kpi-val">{snapshot.active_workers} / {activeProfile.concurrency}</div>
            <div class="kpi-lbl">{dict.activeWorkers}</div>
          </div>
          <div class="kpi-box">
            <div class="kpi-val">{snapshot.completed_cycles}</div>
            <div class="kpi-lbl">{dict.completedCycles}</div>
          </div>
          <div class="kpi-box">
            <div class="kpi-val">{snapshot.total_errors}</div>
            <div class="kpi-lbl">{dict.totalErrors}</div>
          </div>
          <div class="kpi-box">
            <div class="kpi-val">{metrics.ram_percent.toFixed(1)}%</div>
            <div class="kpi-lbl">RAM ({throttle})</div>
          </div>
        </div>

        <label class="field-label" for="urls-input">{dict.urlsLabel}</label>
        <textarea
          id="urls-input"
          class="cel-textarea"
          rows="3"
          bind:value={urlsDraft}
          oninput={() => {
            const lines = urlsDraft
              .split("\n")
              .map((s) => s.trim())
              .filter(Boolean);
            updateActiveProfile((p) => { p.urls = lines.length ? lines : ["https://example.com"]; }, 250);
          }}
        ></textarea>

        <div class="field-grid" style="margin-top: 12px;">
          <div>
            <label class="field-label" for="conc-input">{dict.concurrencyLabel}</label>
            <input
              id="conc-input"
              class="cel-input"
              type="number"
              min="1"
              max="10000"
              value={activeProfile.concurrency}
              oninput={(e) =>
                updateActiveProfile(
                  (p) => {
                    const el = e.currentTarget as HTMLInputElement;
                    const raw = Number(el.value);
                    const n = Number.isFinite(raw) ? Math.trunc(raw) : 1;
                    p.concurrency = Math.min(10000, Math.max(1, n));
                    el.value = String(p.concurrency);
                  },
                )}
            />
            <div class="preset-row">
              {#each [10, 50, 100, 250, 500] as preset (preset)}
                <button
                  type="button"
                  class="chip"
                  aria-pressed={activeProfile.concurrency === preset}
                  class:active={activeProfile.concurrency === preset}
                  onclick={() => updateActiveProfile((p) => { p.concurrency = preset; })}
                >
                  {preset}x
                </button>
              {/each}
            </div>
          </div>

          <div>
            <label class="field-label" for="iter-input">{dict.iterationsLabel}</label>
            <input
              id="iter-input"
              class="cel-input"
              type="number"
              min="0"
              value={activeProfile.iterations}
              oninput={(e) =>
                updateActiveProfile(
                  (p) => {
                    const el = e.currentTarget as HTMLInputElement;
                    const raw = Number(el.value);
                    const n = Number.isFinite(raw) ? Math.trunc(raw) : 0;
                    p.iterations = Math.max(0, n);
                    el.value = String(p.iterations);
                  },
                )}
            />
          </div>

          <div>
            <label class="field-label" for="int-input">{dict.intervalLabel}</label>
            <input
              id="int-input"
              class="cel-input"
              type="number"
              min="0"
              max="300000"
              value={activeProfile.timing.interval_ms}
              oninput={(e) =>
                updateActiveProfile(
                  (p) => {
                    const el = e.currentTarget as HTMLInputElement;
                    const raw = Number(el.value);
                    const n = Number.isFinite(raw) ? Math.trunc(raw) : 0;
                    p.timing.interval_ms = Math.min(300000, Math.max(0, n));
                    el.value = String(p.timing.interval_ms);
                  },
                )}
            />
          </div>

          <div>
            <label class="field-label" for="jit-input">{dict.jitterLabel}</label>
            <input
              id="jit-input"
              class="cel-input"
              type="number"
              min="0"
              max="300000"
              value={activeProfile.timing.jitter_ms}
              oninput={(e) =>
                updateActiveProfile(
                  (p) => {
                    const el = e.currentTarget as HTMLInputElement;
                    const raw = Number(el.value);
                    const n = Number.isFinite(raw) ? Math.trunc(raw) : 0;
                    p.timing.jitter_ms = Math.min(300000, Math.max(0, n));
                    el.value = String(p.timing.jitter_ms);
                  },
                )}
            />
          </div>
        </div>
      </section>

      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.turbo}</span>
            <span>{dict.workerMatrix} ({snapshot.workers.length})</span>
          </div>
          {#if totalWorkerPages > 1}
            <div style="display:flex; gap:6px; align-items:center;">
              <button class="chip" disabled={workerPage === 0} onclick={() => (workerPage = Math.max(0, workerPage - 1))}>
                {dict.prevPage}
              </button>
              <span style="font-size:0.85em; font-weight:700;">{dict.pageLabel} {workerPage + 1}/{totalWorkerPages}</span>
              <button class="chip" disabled={workerPage + 1 >= totalWorkerPages} onclick={() => (workerPage = Math.min(totalWorkerPages - 1, workerPage + 1))}>
                {dict.nextPage}
              </button>
            </div>
          {/if}
        </div>
        <div class="worker-matrix">
          {#each visibleWorkers as w (w.worker_id)}
            <div class="worker-cell">
              <div><span class={`led ${w.status}`}></span>W{w.worker_id}</div>
              <div>C:{w.cycle} • {w.last_status_code ?? "--"}</div>
              <div>{w.avg_latency_ms.toFixed(0)}ms</div>
            </div>
          {/each}
        </div>
      </section>
    {/if}

    {#if activeTab === "profiles"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.profiles}</span>
            <span>{dict.navProfiles}</span>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            <button class="cel-btn accent" onclick={addProfile}>{dict.newProfile}</button>
            <button
              class="cel-btn danger"
              disabled={settings.profiles.length <= 1}
              onclick={() => deleteProfile(activeProfile.id)}
            >
              {dict.deleteProfile}
            </button>
          </div>
        </div>
        <div style="margin-bottom: 12px;">
          <label class="field-label" for="profile-name-in">{dict.profileName}</label>
          <input type="text"
            id="profile-name-in"
            class="cel-input"
            value={activeProfile.name}
            oninput={(e) => {
              const nextName = (e.currentTarget as HTMLInputElement).value;
              updateActiveProfile((p) => { p.name = nextName || "Untitled Deck"; }, 250);
            }}
          />
        </div>
        <div class="theme-grid">
          {#each settings.profiles as prof (prof.id)}
            <button
              type="button"
              class="theme-card"
              aria-pressed={prof.id === settings.active_profile_id}
              class:active={prof.id === settings.active_profile_id}
              onclick={() => {
                settings.active_profile_id = prof.id;
                void saveSettingsSafe();
              }}
            >
              <div>{prof.name}</div>
              <div style="font-size:0.8em; color:var(--muted);">
                {prof.concurrency}x • {prof.engine_mode} • {prof.urls.length} URL(s)
              </div>
            </button>
          {/each}
        </div>
      </section>
    {/if}

    {#if activeTab === "engine"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.engine}</span>
            <span>{dict.engineMode}</span>
          </div>
        </div>
        <div class="theme-grid">
          {#each engineModes as m (m.id)}
            <button
              type="button"
              class="theme-card"
              aria-pressed={activeProfile.engine_mode === m.id}
              class:active={activeProfile.engine_mode === m.id}
              onclick={() => updateActiveProfile((p) => { p.engine_mode = m.id; })}
            >
              <span class="ico-wrap ico-mode" aria-hidden="true">{@html STUDIO_SVG_ICONS[m.icon]}</span>
              <span>{m.label()}</span>
            </button>
          {/each}
        </div>

        {#if androidNeedsRemoteCdp}
          <p style="margin: 10px 0 0; color: var(--warn); font-weight: 700;">{dict.androidCdpNotice}</p>
        {/if}

        <div style="margin-top: 14px;">
          <label class="field-label" for="cdp-ep">{dict.cdpEndpointLabel}</label>
          <input type="text"
            id="cdp-ep"
            class="cel-input"
            placeholder="ws://127.0.0.1:9222/devtools/browser/..."
            value={activeProfile.cdp_endpoint ?? ""}
            oninput={(e) => {
              const v = (e.currentTarget as HTMLInputElement).value.trim();
              updateActiveProfile((p) => { p.cdp_endpoint = v || null; }, 250);
            }}
          />
        </div>
      </section>

      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.proxy}</span>
            <span>{dict.resourceBlocker} & {dict.proxyPool}</span>
          </div>
        </div>
        <div class="check-grid" style="margin-bottom: 12px;">
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_images} onchange={() => void saveSettingsSafe()} /> Block Images</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_media} onchange={() => void saveSettingsSafe()} /> Block Media</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_fonts} onchange={() => void saveSettingsSafe()} /> Block Fonts</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_stylesheets} onchange={() => void saveSettingsSafe()} /> Block CSS</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_trackers} onchange={() => void saveSettingsSafe()} /> Block Trackers</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.proxy_pool.enabled} onchange={() => void saveSettingsSafe()} /> Enable Proxy Pool</label>
        </div>
        <div style="margin-bottom: 10px;">
          <label class="field-label" for="proxy-rot-sel">{dict.proxyRotationLabel}</label>
          <select
            id="proxy-rot-sel"
            class="cel-select"
            value={activeProfile.proxy_pool.rotation}
            onchange={(e) => {
              const rot = (e.currentTarget as HTMLSelectElement).value as ProxyRotation;
              updateActiveProfile((p) => { p.proxy_pool.rotation = rot; });
            }}
          >
            <option value="round_robin">Round Robin</option>
            <option value="sticky_per_worker">Sticky Per Worker</option>
            <option value="random">Random</option>
          </select>
        </div>
        <textarea
          id="proxies-input"
          aria-label={dict.proxyPool}
          class="cel-textarea"
          rows="3"
          placeholder="http://user:pass@host:8080 or socks5://127.0.0.1:1080"
          bind:value={proxiesDraft}
          oninput={() => {
            const list = proxiesDraft
              .split("\n")
              .map((s) => s.trim())
              .filter(Boolean);
            updateActiveProfile((p) => { p.proxy_pool.proxies = list; }, 250);
          }}
        ></textarea>
      </section>

      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.cdp}</span>
            <span>{dict.browserFlags}</span>
          </div>
        </div>
        <div class="check-grid">
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.headless} onchange={() => void saveSettingsSafe()} /> Headless</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.incognito} onchange={() => void saveSettingsSafe()} /> Incognito</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_gpu} onchange={() => void saveSettingsSafe()} /> Disable GPU</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_extensions} onchange={() => void saveSettingsSafe()} /> Disable Extensions</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_notifications} onchange={() => void saveSettingsSafe()} /> Disable Notifications</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_dev_shm} onchange={() => void saveSettingsSafe()} /> Disable /dev/shm</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.no_sandbox} onchange={() => void saveSettingsSafe()} /> No Sandbox</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.start_maximized} onchange={() => void saveSettingsSafe()} /> Start Maximized</label>
        </div>
      </section>
    {/if}

    {#if activeTab === "telemetry"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.telemetry}</span>
            <span>{dict.navTelemetry} & {dict.guardrails}</span>
          </div>
        </div>
        <div class="field-grid">
          <div>
            <div class="field-label">CPU: {metrics.cpu_percent.toFixed(1)}%</div>
            <div class="meter-track" role="progressbar" aria-label="CPU usage" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(Math.min(100, metrics.cpu_percent))}><div class="meter-fill" style={`width:${Math.min(100, metrics.cpu_percent)}%`}></div></div>
          </div>
          <div>
            <div class="field-label">RAM: {metrics.ram_used_mb} / {metrics.ram_total_mb} MB ({metrics.ram_percent.toFixed(1)}%)</div>
            <div class="meter-track" role="progressbar" aria-label="RAM usage" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(Math.min(100, metrics.ram_percent))}><div class="meter-fill" style={`width:${Math.min(100, metrics.ram_percent)}%`}></div></div>
          </div>
          <div>
            <div class="field-label">DISK: {metrics.disk_used_gb.toFixed(1)} / {metrics.disk_total_gb.toFixed(1)} GB ({metrics.disk_percent.toFixed(1)}%)</div>
            <div class="meter-track" role="progressbar" aria-label="Disk usage" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(Math.min(100, metrics.disk_percent))}><div class="meter-fill" style={`width:${Math.min(100, metrics.disk_percent)}%`}></div></div>
          </div>
        </div>

        <div class="field-grid" style="margin-top: 14px;">
          <label class="check-item">
            <input type="checkbox" bind:checked={settings.guardrails.auto_throttle} onchange={() => void saveSettingsSafe()} />
            {dict.autoThrottleLabel}
          </label>
          <div>
            <label class="field-label" for="max-ram-in">{dict.maxRamLabel}</label>
            <input
              id="max-ram-in"
              class="cel-input"
              type="number"
              min="1"
              max="100"
              value={settings.guardrails.max_ram_percent}
              oninput={(e) => {
                const v = Math.min(100, Math.max(1, Number((e.currentTarget as HTMLInputElement).value) || 85));
                settings.guardrails.max_ram_percent = v;
                void saveSettingsSafe();
              }}
            />
          </div>
          <div>
            <label class="field-label" for="max-cpu-in">{dict.maxCpuLabel}</label>
            <input
              id="max-cpu-in"
              class="cel-input"
              type="number"
              min="1"
              max="100"
              value={settings.guardrails.max_cpu_percent}
              oninput={(e) => {
                const v = Math.min(100, Math.max(1, Number((e.currentTarget as HTMLInputElement).value) || 90));
                settings.guardrails.max_cpu_percent = v;
                void saveSettingsSafe();
              }}
            />
          </div>
        </div>
      </section>

      {#if platformCaps}
        <section class="cel-panel">
          <div class="cel-header">
            <div class="cel-title">
              <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.platform}</span>
              <span>{dict.platformCaps} ({platformCaps.platform.toUpperCase()})</span>
            </div>
          </div>
          <ul>
            {#each platformCaps.platform_highlights as hl (hl)}
              <li>{hl}</li>
            {/each}
          </ul>
        </section>
      {/if}
    {/if}

    {#if activeTab === "logs"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.logs}</span>
            <span>{dict.navLogs}</span>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            {#each ["ALL", "DEBUG", "INFO", "WARN", "ERROR"] as lvl (lvl)}
              <button
                type="button"
                class="chip"
                aria-pressed={logFilter === lvl}
                class:active={logFilter === lvl}
                onclick={() => {
                  logFilter = lvl as LogLevel | "ALL";
                  void refreshState();
                }}
              >
                {lvl}
              </button>
            {/each}
            <button class="cel-btn accent" onclick={handleExportLogs}>
              {dict.exportLogs}
            </button>
            <button class="cel-btn" onclick={handleClearLogs}>
              {dict.clearLogs}
            </button>
          </div>
        </div>
        <input type="text"
          class="cel-input"
          style="margin-bottom:10px;"
          aria-label={dict.filterLogsPlaceholder}
          placeholder={dict.filterLogsPlaceholder}
          bind:value={logSearch}
          oninput={() => void refreshState()}
        />
        <div class="log-console">
          {#each logs as entry (entry.id)}
            <div class={`log-${entry.level}`}>
              [{entry.level}]{entry.worker_id !== null ? `[W${entry.worker_id}]` : "[SYS]"} {entry.message}
            </div>
          {/each}
        </div>
        {#if exportedLogsPreview}
          <textarea
            class="cel-textarea"
            style="margin-top: 10px;"
            rows="4"
            aria-label={dict.exportLogs}
            readonly
            value={exportedLogsPreview}
          ></textarea>
        {/if}
      </section>
    {/if}

    {#if activeTab === "settings"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.settings}</span>
            <span>{dict.themeLabel}</span>
          </div>
        </div>
        <div class="theme-grid">
          {#each STUDIO_THEMES as th (th.id)}
            <button
              type="button"
              class="theme-card"
              aria-pressed={settings.theme === th.id}
              class:active={settings.theme === th.id}
              onclick={() => {
                settings.theme = th.id;
                void saveSettingsSafe();
              }}
            >
              <span>{th.label}</span>
              <div class="swatches">
                <span class="swatch" style={`background:${th.swatchSurface}`}></span>
                <span class="swatch" style={`background:${th.swatchPrimary}`}></span>
                <span class="swatch" style={`background:${th.swatchAccent}`}></span>
              </div>
            </button>
          {/each}
        </div>

        <div class="field-grid" style="margin-top: 14px;">
          <div>
            <label class="field-label" for="lang-sel">{dict.languageLabel}</label>
            <select
              id="lang-sel"
              class="cel-select"
              value={settings.language}
              onchange={(e) => {
                settings.language = (e.currentTarget as HTMLSelectElement).value as Language;
                void saveSettingsSafe();
              }}
            >
              <option value="en">English</option>
              <option value="ja">日本語</option>
              <option value="ko">한국어</option>
              <option value="zh">中文</option>
              <option value="fil">Filipino</option>
            </select>
          </div>
          <div>
            <label class="field-label" for="fs-in">{dict.fontSizeLabel}</label>
            <input
              id="fs-in"
              class="cel-input"
              type="number"
              min="10"
              max="24"
              value={settings.font_size}
              onchange={(e) => {
                settings.font_size = clampFontSize(Number((e.currentTarget as HTMLInputElement).value));
                void saveSettingsSafe();
              }}
            />
          </div>
        </div>

        <div class="check-grid" style="margin-top: 12px;">
          <label class="check-item"><input type="checkbox" bind:checked={settings.autostart} onchange={() => void saveSettingsSafe()} /> {dict.autostartLabel}</label>
          <label class="check-item"><input type="checkbox" bind:checked={settings.lock_window_size} onchange={() => void saveSettingsSafe()} /> {dict.lockWindowLabel}</label>
        </div>

        <div style="margin-top: 14px; display:flex; gap:8px; flex-wrap:wrap;">
          <button class="cel-btn accent" onclick={handleExportSettings}>{dict.exportSettings}</button>
          <button class="cel-btn" onclick={() => handleImport(false)}>{dict.importSettings}</button>
          <button class="cel-btn warn" onclick={() => handleImport(true)}>{dict.migrateV1}</button>
        </div>
        <textarea
          class="cel-textarea"
          style="margin-top: 10px;"
          rows="4"
          aria-label={dict.importPlaceholder}
          placeholder={dict.importPlaceholder}
          bind:value={importBuffer}
        ></textarea>
      </section>
    {/if}

    {#if activeTab === "about"}
      <section class="cel-panel" style="display:flex; gap:18px; align-items:center; flex-wrap:wrap;">
        <span class="ico-wrap ico-hero" role="img" aria-label="Tabloom Emblem">{@html STUDIO_SVG_ICONS.logo}</span>
        <div>
          <h2 style="margin:0 0 6px;">{dict.appTitle} v2.0.1</h2>
          <p style="margin:0 0 8px; color:var(--muted);">{dict.subtitle}</p>
          <p style="margin:0;">{dict.aboutSummary}</p>
        </div>
      </section>
    {/if}
  </main>
</div>
