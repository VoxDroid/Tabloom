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
  let syncedProfileId = $state<string | null>(null);

  let actionBusy = $state(false);
  let disposed = false;
  let snapSeq = 0;
  let telSeq = 0;
  let logSeq = 0;
  let nextProfileSeq = 1;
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
  let engineStatusLabel = $derived(
    !snapshot.running ? dict.idleLabel : snapshot.paused ? dict.pausedLabel : dict.runningLabel,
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

  function enqueueSave(allowAfterDispose = false) {
    saveChain = saveChain.then(async () => {
      if (disposed && !allowAfterDispose) return;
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

  function flushSaves() {
    if (saveTimer !== null) {
      clearTimeout(saveTimer);
      saveTimer = null;
      return enqueueSave(true);
    }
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
    const now = Date.now();
    const fetchTelemetry =
      forceAll ||
      ((activeTab === "deck" || activeTab === "telemetry") &&
        now - lastTelemetryAt >= 2400);
    const fetchLogs = forceAll || activeTab === "logs";

    const curSnapSeq = ++snapSeq;
    const curTelSeq = fetchTelemetry ? ++telSeq : -1;
    const curLogSeq = fetchLogs ? ++logSeq : -1;

    const [snapRes, telRes, logRes] = await Promise.allSettled([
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

    if (disposed) return;

    if (snapRes.status === "fulfilled" && curSnapSeq === snapSeq) {
      snapshot = snapRes.value;
    } else if (snapRes.status === "rejected" && curSnapSeq === snapSeq) {
      statusBanner = { kind: "error", text: String(snapRes.reason) };
    }

    if (curTelSeq !== -1 && curTelSeq === telSeq) {
      if (telRes.status === "fulfilled" && telRes.value !== null) {
        metrics = telRes.value[0];
        throttle = telRes.value[1];
        lastTelemetryAt = now;
      } else if (telRes.status === "rejected") {
        statusBanner = { kind: "error", text: String(telRes.reason) };
      }
    }

    if (curLogSeq !== -1 && curLogSeq === logSeq) {
      if (logRes.status === "fulfilled" && logRes.value !== null) {
        logs = logRes.value;
      } else if (logRes.status === "rejected") {
        statusBanner = { kind: "error", text: String(logRes.reason) };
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
        syncedProfileId = null;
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
        void enqueueSave(true);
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

  function parseClampedInt(rawValue: string, min: number, max: number, fallback: number): number {
    const raw = Number(rawValue);
    const n = Number.isFinite(raw) ? Math.trunc(raw) : fallback;
    return Math.min(max, Math.max(min, n));
  }

  async function handleStart() {
    if (actionBusy) return;
    actionBusy = true;
    try {
      statusBanner = null;
      await api.startJob(activeProfile);
      await refreshState();
    } catch (e) {
      if (!disposed) {
        statusBanner = { kind: "error", text: String(e) };
      }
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
      if (!disposed) {
        statusBanner = { kind: "error", text: String(e) };
      }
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
      if (!disposed) {
        statusBanner = { kind: "error", text: String(e) };
      }
    } finally {
      actionBusy = false;
    }
  }

  async function handleClearLogs() {
    try {
      await api.clearLogs();
      await refreshState();
    } catch (e) {
      if (!disposed) {
        statusBanner = { kind: "error", text: String(e) };
      }
    }
  }

  function addProfile() {
    let id = `profile-${Date.now()}-${nextProfileSeq++}`;
    while (settings.profiles.some((p) => p.id === id)) {
      id = `profile-${Date.now()}-${nextProfileSeq++}`;
    }
    const p = createDefaultProfile(id, `Deck #${settings.profiles.length + 1}`);
    settings.profiles = [...settings.profiles, p];
    settings.active_profile_id = id;
    saveSettingsSafe();
  }

  function deleteProfile(id: string) {
    if (settings.profiles.length <= 1) return;
    const remaining = settings.profiles.filter((p) => p.id !== id);
    if (remaining.length === 0) return;
    settings.profiles = remaining;
    if (settings.active_profile_id === id) {
      settings.active_profile_id = remaining[0].id;
    }
    saveSettingsSafe();
  }

  async function handleExportSettings() {
    try {
      await flushSaves();
      const exported = await api.exportSettingsJson();
      if (disposed) return;
      importBuffer = exported;
      statusBanner = { kind: "info", text: dict.exportedJsonMsg };
    } catch (e) {
      if (!disposed) {
        statusBanner = { kind: "error", text: String(e) };
      }
    }
  }

  async function handleImport(legacyV1: boolean) {
    try {
      await flushSaves();
      const imported = await api.importSettingsJson(importBuffer, legacyV1);
      if (disposed) return;
      settings = imported;
      syncedProfileId = null;
      statusBanner = {
        kind: "info",
        text: legacyV1 ? dict.migratedV1Msg : dict.importedV2Msg,
      };
    } catch (e) {
      if (!disposed) {
        statusBanner = { kind: "error", text: `${dict.importFailedPrefix}: ${String(e)}` };
      }
    }
  }

  async function handleExportLogs() {
    try {
      const exported = await api.exportLogsText();
      if (disposed) return;
      exportedLogsPreview = exported;
      statusBanner = {
        kind: "info",
        text: exportedLogsPreview ? dict.exportedLogsMsg : dict.noLogsMsg,
      };
    } catch (e) {
      if (!disposed) {
        statusBanner = { kind: "error", text: String(e) };
      }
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
        <div class="brand-sub">v2.0.1 • {platformCaps?.platform.toUpperCase() ?? "STUDIO"}</div>
      </div>
    </div>

    <nav class="nav-list" aria-label={dict.studioNavAria}>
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
    <div class="status-region" aria-live="polite">
      {#if statusBanner}
        <div
          class="cel-panel status-banner"
          class:error={statusBanner.kind === "error"}
          role={statusBanner.kind === "error" ? "alert" : "status"}
        >
          <div><strong>{statusBanner.kind === "error" ? dict.errorLabel : dict.statusLabel}</strong> {statusBanner.text}</div>
          <button class="chip" onclick={() => (statusBanner = null)}><span>{dict.dismiss}</span></button>
        </div>
      {/if}
    </div>

    {#if activeTab === "deck"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.deck}</span>
            <h1 class="panel-heading">{activeProfile.name}</h1>
            <span class="status-pill">
              <span
                class={`led ${!snapshot.running ? "idle" : snapshot.paused ? "paused" : "running"}`}
                aria-hidden="true"
              ></span>
              <span>{engineStatusLabel}</span>
            </span>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            <button class="cel-btn primary" disabled={actionBusy || snapshot.running} onclick={handleStart}>
              <span class="ico-wrap ico-sm" aria-hidden="true">{@html STUDIO_SVG_ICONS.play}</span>
              <span>{dict.start}</span>
            </button>
            <button class="cel-btn warn" disabled={actionBusy || !snapshot.running} onclick={handlePauseResume}>
              <span class="ico-wrap ico-sm" aria-hidden="true">{@html STUDIO_SVG_ICONS.pause}</span>
              <span>{snapshot.paused ? dict.resume : dict.pause}</span>
            </button>
            <button class="cel-btn danger" disabled={actionBusy || !snapshot.running} onclick={handleStop}>
              <span class="ico-wrap ico-sm" aria-hidden="true">{@html STUDIO_SVG_ICONS.stop}</span>
              <span>{dict.stop}</span>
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
              onchange={(e) => {
                const el = e.currentTarget as HTMLInputElement;
                const clamped = parseClampedInt(el.value, 1, 10000, 1);
                el.value = String(clamped);
                updateActiveProfile((p) => { p.concurrency = clamped; });
              }}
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
                  <span>{preset}x</span>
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
              onchange={(e) => {
                const el = e.currentTarget as HTMLInputElement;
                const clamped = parseClampedInt(el.value, 0, Number.MAX_SAFE_INTEGER, 0);
                el.value = String(clamped);
                updateActiveProfile((p) => { p.iterations = clamped; });
              }}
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
              onchange={(e) => {
                const el = e.currentTarget as HTMLInputElement;
                const clamped = parseClampedInt(el.value, 0, 300000, 0);
                el.value = String(clamped);
                updateActiveProfile((p) => { p.timing.interval_ms = clamped; });
              }}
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
              onchange={(e) => {
                const el = e.currentTarget as HTMLInputElement;
                const clamped = parseClampedInt(el.value, 0, 300000, 0);
                el.value = String(clamped);
                updateActiveProfile((p) => { p.timing.jitter_ms = clamped; });
              }}
            />
          </div>
        </div>
      </section>

      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.turbo}</span>
            <h2 class="panel-heading">{dict.workerMatrix} ({snapshot.workers.length})</h2>
          </div>
          {#if totalWorkerPages > 1}
            <div style="display:flex; gap:6px; align-items:center;">
              <button class="chip" disabled={workerPage === 0} onclick={() => (workerPage = Math.max(0, workerPage - 1))}>
                <span>{dict.prevPage}</span>
              </button>
              <span style="font-size:0.85em; font-weight:700;">{dict.pageLabel} {workerPage + 1}/{totalWorkerPages}</span>
              <button class="chip" disabled={workerPage + 1 >= totalWorkerPages} onclick={() => (workerPage = Math.min(totalWorkerPages - 1, workerPage + 1))}>
                <span>{dict.nextPage}</span>
              </button>
            </div>
          {/if}
        </div>
        <div class="worker-matrix">
          {#each visibleWorkers as w (w.worker_id)}
            <div class="worker-cell">
              <div class="worker-head">
                <span class={`led ${w.status}`} aria-hidden="true"></span>
                <span>W{w.worker_id}</span>
                <span class="worker-status">{w.status}</span>
              </div>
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
            <h1 class="panel-heading">{dict.navProfiles}</h1>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            <button class="cel-btn accent" onclick={addProfile}><span>{dict.newProfile}</span></button>
            <button
              class="cel-btn danger"
              disabled={settings.profiles.length <= 1}
              onclick={() => deleteProfile(activeProfile.id)}
            >
              <span>{dict.deleteProfile}</span>
            </button>
          </div>
        </div>
        <div style="margin-bottom: 12px;">
          <label class="field-label" for="profile-name-in">{dict.profileName}</label>
          <input
            type="text"
            id="profile-name-in"
            class="cel-input"
            value={activeProfile.name}
            onchange={(e) => {
              const nextName = (e.currentTarget as HTMLInputElement).value.trim();
              updateActiveProfile((p) => { p.name = nextName || "Untitled Deck"; });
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
                saveSettingsSafe();
              }}
            >
              <span>{prof.name}</span>
              <span style="font-size:0.8em; color:var(--muted);">
                {prof.concurrency}x • {prof.engine_mode} • {prof.urls.length} URL(s)
              </span>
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
            <h1 class="panel-heading">{dict.engineMode}</h1>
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
          <input
            type="text"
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
            <h2 class="panel-heading">{dict.resourceBlocker} & {dict.proxyPool}</h2>
          </div>
        </div>
        <div class="check-grid" style="margin-bottom: 12px;">
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_images} onchange={() => saveSettingsSafe()} /> {dict.blockImages}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_media} onchange={() => saveSettingsSafe()} /> {dict.blockMedia}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_fonts} onchange={() => saveSettingsSafe()} /> {dict.blockFonts}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_stylesheets} onchange={() => saveSettingsSafe()} /> {dict.blockCss}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_trackers} onchange={() => saveSettingsSafe()} /> {dict.blockTrackers}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.proxy_pool.enabled} onchange={() => saveSettingsSafe()} /> {dict.enableProxyPool}</label>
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
            <option value="round_robin">{dict.rotRoundRobin}</option>
            <option value="sticky_per_worker">{dict.rotSticky}</option>
            <option value="random">{dict.rotRandom}</option>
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
            <h2 class="panel-heading">{dict.browserFlags}</h2>
          </div>
        </div>
        <div class="check-grid">
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.headless} onchange={() => saveSettingsSafe()} /> {dict.flagHeadless}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.incognito} onchange={() => saveSettingsSafe()} /> {dict.flagIncognito}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_gpu} onchange={() => saveSettingsSafe()} /> {dict.flagDisableGpu}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_extensions} onchange={() => saveSettingsSafe()} /> {dict.flagDisableExtensions}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_notifications} onchange={() => saveSettingsSafe()} /> {dict.flagDisableNotifications}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_dev_shm} onchange={() => saveSettingsSafe()} /> {dict.flagDisableDevShm}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.no_sandbox} onchange={() => saveSettingsSafe()} /> {dict.flagNoSandbox}</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.start_maximized} onchange={() => saveSettingsSafe()} /> {dict.flagStartMaximized}</label>
        </div>
      </section>
    {/if}

    {#if activeTab === "telemetry"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <span class="ico-wrap" aria-hidden="true">{@html STUDIO_SVG_ICONS.telemetry}</span>
            <h1 class="panel-heading">{dict.navTelemetry} & {dict.guardrails}</h1>
          </div>
        </div>
        <div class="field-grid">
          <div>
            <div class="field-label">CPU: {metrics.cpu_percent.toFixed(1)}%</div>
            <div class="meter-track" role="progressbar" aria-label={dict.cpuUsageAria} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(Math.min(100, metrics.cpu_percent))}><div class="meter-fill" style={`width:${Math.min(100, metrics.cpu_percent)}%`}></div></div>
          </div>
          <div>
            <div class="field-label">RAM: {metrics.ram_used_mb} / {metrics.ram_total_mb} MB ({metrics.ram_percent.toFixed(1)}%)</div>
            <div class="meter-track" role="progressbar" aria-label={dict.ramUsageAria} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(Math.min(100, metrics.ram_percent))}><div class="meter-fill" style={`width:${Math.min(100, metrics.ram_percent)}%`}></div></div>
          </div>
          <div>
            <div class="field-label">DISK: {metrics.disk_used_gb.toFixed(1)} / {metrics.disk_total_gb.toFixed(1)} GB ({metrics.disk_percent.toFixed(1)}%)</div>
            <div class="meter-track" role="progressbar" aria-label={dict.diskUsageAria} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(Math.min(100, metrics.disk_percent))}><div class="meter-fill" style={`width:${Math.min(100, metrics.disk_percent)}%`}></div></div>
          </div>
        </div>

        <div class="field-grid" style="margin-top: 14px;">
          <label class="check-item">
            <input type="checkbox" bind:checked={settings.guardrails.auto_throttle} onchange={() => saveSettingsSafe()} />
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
              onchange={(e) => {
                const el = e.currentTarget as HTMLInputElement;
                const v = parseClampedInt(el.value, 1, 100, 85);
                el.value = String(v);
                settings.guardrails.max_ram_percent = v;
                saveSettingsSafe();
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
              onchange={(e) => {
                const el = e.currentTarget as HTMLInputElement;
                const v = parseClampedInt(el.value, 1, 100, 90);
                el.value = String(v);
                settings.guardrails.max_cpu_percent = v;
                saveSettingsSafe();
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
              <h2 class="panel-heading">{dict.platformCaps} ({platformCaps.platform.toUpperCase()})</h2>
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
            <h1 class="panel-heading">{dict.navLogs}</h1>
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
                <span>{lvl}</span>
              </button>
            {/each}
            <button class="cel-btn accent" onclick={handleExportLogs}>
              <span>{dict.exportLogs}</span>
            </button>
            <button class="cel-btn" onclick={handleClearLogs}>
              <span>{dict.clearLogs}</span>
            </button>
          </div>
        </div>
        <input
          type="text"
          class="cel-input"
          style="margin-bottom:10px;"
          aria-label={dict.filterLogsPlaceholder}
          placeholder={dict.filterLogsPlaceholder}
          bind:value={logSearch}
          oninput={() => void refreshState()}
        />
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <div class="log-console" tabindex="0" role="log" aria-label={dict.navLogs}>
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
            <h1 class="panel-heading">{dict.themeLabel}</h1>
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
                saveSettingsSafe();
              }}
            >
              <span>{th.label}</span>
              <span class="swatches">
                <span class="swatch" style={`background:${th.swatchSurface}`}></span>
                <span class="swatch" style={`background:${th.swatchPrimary}`}></span>
                <span class="swatch" style={`background:${th.swatchAccent}`}></span>
              </span>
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
                saveSettingsSafe();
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
                const el = e.currentTarget as HTMLInputElement;
                const clamped = clampFontSize(Number(el.value));
                el.value = String(clamped);
                settings.font_size = clamped;
                saveSettingsSafe();
              }}
            />
          </div>
        </div>

        <div class="check-grid" style="margin-top: 12px;">
          <label class="check-item"><input type="checkbox" bind:checked={settings.autostart} onchange={() => saveSettingsSafe()} /> {dict.autostartLabel}</label>
          <label class="check-item"><input type="checkbox" bind:checked={settings.lock_window_size} onchange={() => saveSettingsSafe()} /> {dict.lockWindowLabel}</label>
        </div>

        <div style="margin-top: 14px; display:flex; gap:8px; flex-wrap:wrap;">
          <button class="cel-btn accent" onclick={handleExportSettings}><span>{dict.exportSettings}</span></button>
          <button class="cel-btn" onclick={() => handleImport(false)}><span>{dict.importSettings}</span></button>
          <button class="cel-btn warn" onclick={() => handleImport(true)}><span>{dict.migrateV1}</span></button>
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
          <h1 style="margin:0 0 6px; font-size:1.25em;">{dict.appTitle} v2.0.1</h1>
          <p style="margin:0 0 8px; color:var(--muted);">{dict.subtitle}</p>
          <p style="margin:0;">{dict.aboutSummary}</p>
        </div>
      </section>
    {/if}
  </main>
</div>
