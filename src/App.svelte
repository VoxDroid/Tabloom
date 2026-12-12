<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { createMockApi, createTauriApi, type TabloomApi } from "./lib/api";
  import { BLENDER_ICONS } from "./lib/icons";
  import { t } from "./lib/i18n";
  import { applyTheme, STUDIO_THEMES } from "./lib/themes";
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
    type SystemMetrics,
    type ThrottleDecision,
  } from "./lib/types";

  type NavTab = "deck" | "profiles" | "engine" | "telemetry" | "logs" | "settings" | "about";

  const isTauriRuntime =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  const api: TabloomApi = isTauriRuntime ? createTauriApi(invoke) : createMockApi();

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
  let statusBanner = $state<string | null>(null);
  let importBuffer = $state("");

  let dict = $derived(t(settings.language));
  let activeProfile = $derived(
    settings.profiles.find((p) => p.id === settings.active_profile_id) ??
      settings.profiles[0],
  );
  let urlsText = $derived(activeProfile.urls.join("\n"));
  let proxiesText = $derived(activeProfile.proxy_pool.proxies.join("\n"));

  $effect(() => {
    applyTheme(settings.theme, settings.font_size);
  });

  async function refreshState() {
    snapshot = await api.getEngineSnapshot();
    const [m, dec] = await api.getTelemetry(settings.guardrails);
    metrics = m;
    throttle = dec;
    logs = await api.getLogs(
      logFilter === "ALL" ? null : logFilter,
      null,
      logSearch.trim() || null,
    );
  }

  onMount(() => {
    void (async () => {
      platformCaps = await api.getPlatformCapabilities();
      settings = await api.getSettings();
      await refreshState();
    })();
    const timer = setInterval(() => {
      void refreshState();
    }, 900);
    return () => clearInterval(timer);
  });

  function updateActiveProfile(mutator: (p: JobProfile) => void) {
    const idx = settings.profiles.findIndex((p) => p.id === activeProfile.id);
    if (idx >= 0) {
      mutator(settings.profiles[idx]);
      void api.saveSettings(settings);
    }
  }

  async function handleStart() {
    try {
      statusBanner = null;
      await api.startJob(activeProfile);
      await refreshState();
    } catch (e) {
      statusBanner = String(e);
    }
  }

  async function handlePauseResume() {
    try {
      if (snapshot.paused) {
        await api.resumeJob();
      } else {
        await api.pauseJob();
      }
      await refreshState();
    } catch (e) {
      statusBanner = String(e);
    }
  }

  async function handleStop() {
    try {
      await api.stopJob();
      await refreshState();
    } catch (e) {
      statusBanner = String(e);
    }
  }

  function addProfile() {
    const id = `profile-${Date.now()}`;
    const p = createDefaultProfile(id, `Deck #${settings.profiles.length + 1}`);
    settings.profiles = [...settings.profiles, p];
    settings.active_profile_id = id;
    void api.saveSettings(settings);
  }

  async function handleExportSettings() {
    importBuffer = await api.exportSettingsJson();
    statusBanner = "Exported JSON into buffer below.";
  }

  async function handleImport(legacyV1: boolean) {
    try {
      settings = await api.importSettingsJson(importBuffer, legacyV1);
      statusBanner = legacyV1 ? "Migrated legacy v1 settings!" : "Imported v2 settings!";
    } catch (e) {
      statusBanner = `Import failed: ${String(e)}`;
    }
  }

  const navItems: { id: NavTab; icon: keyof typeof BLENDER_ICONS; label: () => string }[] = [
    { id: "deck", icon: "deck", label: () => dict.navDeck },
    { id: "profiles", icon: "profiles", label: () => dict.navProfiles },
    { id: "engine", icon: "engine", label: () => dict.navEngine },
    { id: "telemetry", icon: "telemetry", label: () => dict.navTelemetry },
    { id: "logs", icon: "logs", label: () => dict.navLogs },
    { id: "settings", icon: "settings", label: () => dict.navSettings },
    { id: "about", icon: "about", label: () => dict.navAbout },
  ];

  const engineModes: { id: EngineMode; icon: keyof typeof BLENDER_ICONS; label: () => string }[] = [
    { id: "http_turbo", icon: "turbo", label: () => dict.httpTurbo },
    { id: "pooled_cdp", icon: "cdp", label: () => dict.pooledCdp },
    { id: "dedicated_window", icon: "deck", label: () => dict.dedicatedWindow },
  ];
</script>

<div class="studio-shell">
  <aside class="studio-rail">
    <div class="brand-plate">
      <img src={BLENDER_ICONS.logo} alt="Tabloom Logo" />
      <div>
        <div class="brand-title">{dict.appTitle}</div>
        <div class="brand-sub">v2.0 • {platformCaps?.platform.toUpperCase() ?? "STUDIO"}</div>
      </div>
    </div>

    <nav class="nav-list" aria-label="Studio navigation">
      {#each navItems as item}
        <button
          class="nav-btn"
          class:active={activeTab === item.id}
          onclick={() => (activeTab = item.id)}
        >
          <img src={BLENDER_ICONS[item.icon]} alt="" />
          <span>{item.label()}</span>
        </button>
      {/each}
    </nav>
  </aside>

  <main class="studio-main">
    {#if statusBanner}
      <div class="cel-panel" style="border-color: var(--danger); padding: 10px 14px;">
        <strong>STATUS:</strong> {statusBanner}
      </div>
    {/if}

    {#if activeTab === "deck"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <img src={BLENDER_ICONS.deck} alt="" />
            <span>{activeProfile.name}</span>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            <button class="cel-btn primary" disabled={snapshot.running} onclick={handleStart}>
              <img src={BLENDER_ICONS.play} alt="" />
              {dict.start}
            </button>
            <button class="cel-btn warn" disabled={!snapshot.running} onclick={handlePauseResume}>
              <img src={BLENDER_ICONS.pause} alt="" />
              {snapshot.paused ? dict.resume : dict.pause}
            </button>
            <button class="cel-btn danger" disabled={!snapshot.running} onclick={handleStop}>
              <img src={BLENDER_ICONS.stop} alt="" />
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
          value={urlsText}
          oninput={(e) => {
            const lines = (e.currentTarget as HTMLTextAreaElement).value
              .split("\n")
              .map((s) => s.trim())
              .filter(Boolean);
            updateActiveProfile((p) => (p.urls = lines.length ? lines : ["https://example.com"]));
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
                  (p) => (p.concurrency = Math.max(1, Number((e.currentTarget as HTMLInputElement).value) || 1)),
                )}
            />
            <div class="preset-row">
              {#each [10, 50, 100, 250, 500] as preset}
                <button
                  class="chip"
                  class:active={activeProfile.concurrency === preset}
                  onclick={() => updateActiveProfile((p) => (p.concurrency = preset))}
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
                  (p) => (p.iterations = Math.max(0, Number((e.currentTarget as HTMLInputElement).value) || 0)),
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
              value={activeProfile.timing.interval_ms}
              oninput={(e) =>
                updateActiveProfile(
                  (p) => (p.timing.interval_ms = Math.max(0, Number((e.currentTarget as HTMLInputElement).value) || 0)),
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
              value={activeProfile.timing.jitter_ms}
              oninput={(e) =>
                updateActiveProfile(
                  (p) => (p.timing.jitter_ms = Math.max(0, Number((e.currentTarget as HTMLInputElement).value) || 0)),
                )}
            />
          </div>
        </div>
      </section>

      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <img src={BLENDER_ICONS.turbo} alt="" />
            <span>{dict.workerMatrix} ({snapshot.workers.length})</span>
          </div>
        </div>
        <div class="worker-matrix">
          {#each snapshot.workers as w}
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
            <img src={BLENDER_ICONS.profiles} alt="" />
            <span>{dict.navProfiles}</span>
          </div>
          <button class="cel-btn accent" onclick={addProfile}>+ New Profile</button>
        </div>
        <div class="theme-grid">
          {#each settings.profiles as prof}
            <button
              class="theme-card"
              class:active={prof.id === settings.active_profile_id}
              onclick={() => {
                settings.active_profile_id = prof.id;
                void api.saveSettings(settings);
              }}
            >
              <div>{prof.name}</div>
              <div style="font-size:0.8em; color:var(--text-muted);">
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
            <img src={BLENDER_ICONS.engine} alt="" />
            <span>{dict.engineMode}</span>
          </div>
        </div>
        <div class="theme-grid">
          {#each engineModes as m}
            <button
              class="theme-card"
              class:active={activeProfile.engine_mode === m.id}
              onclick={() => updateActiveProfile((p) => (p.engine_mode = m.id))}
            >
              <img src={BLENDER_ICONS[m.icon]} alt="" style="width:36px; height:36px;" />
              <span>{m.label()}</span>
            </button>
          {/each}
        </div>

        <div style="margin-top: 14px;">
          <label class="field-label" for="cdp-ep">CDP WebSocket Endpoint (Local or Remote Android Bridge)</label>
          <input
            id="cdp-ep"
            class="cel-input"
            placeholder="ws://127.0.0.1:9222/devtools/browser/..."
            value={activeProfile.cdp_endpoint ?? ""}
            oninput={(e) => {
              const v = (e.currentTarget as HTMLInputElement).value.trim();
              updateActiveProfile((p) => (p.cdp_endpoint = v || null));
            }}
          />
        </div>
      </section>

      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <img src={BLENDER_ICONS.proxy} alt="" />
            <span>{dict.resourceBlocker} & {dict.proxyPool}</span>
          </div>
        </div>
        <div class="check-grid" style="margin-bottom: 12px;">
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_images} /> Block Images</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_media} /> Block Media</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_fonts} /> Block Fonts</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_stylesheets} /> Block CSS</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.resource_block.block_trackers} /> Block Trackers</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.proxy_pool.enabled} /> Enable Proxy Pool</label>
        </div>
        <textarea
          class="cel-textarea"
          rows="3"
          placeholder="http://user:pass@host:8080 or socks5://127.0.0.1:1080"
          value={proxiesText}
          oninput={(e) => {
            const list = (e.currentTarget as HTMLTextAreaElement).value
              .split("\n")
              .map((s) => s.trim())
              .filter(Boolean);
            updateActiveProfile((p) => (p.proxy_pool.proxies = list));
          }}
        ></textarea>
      </section>

      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <img src={BLENDER_ICONS.cdp} alt="" />
            <span>{dict.browserFlags}</span>
          </div>
        </div>
        <div class="check-grid">
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.headless} /> Headless</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.incognito} /> Incognito</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_gpu} /> Disable GPU</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_extensions} /> Disable Extensions</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_notifications} /> Disable Notifications</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.disable_dev_shm} /> Disable /dev/shm</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.no_sandbox} /> No Sandbox</label>
          <label class="check-item"><input type="checkbox" bind:checked={activeProfile.browser_flags.start_maximized} /> Start Maximized</label>
        </div>
      </section>
    {/if}

    {#if activeTab === "telemetry"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <img src={BLENDER_ICONS.telemetry} alt="" />
            <span>{dict.navTelemetry} & {dict.guardrails}</span>
          </div>
        </div>
        <div class="field-grid">
          <div>
            <div class="field-label">CPU: {metrics.cpu_percent.toFixed(1)}%</div>
            <div class="meter-track"><div class="meter-fill" style={`width:${Math.min(100, metrics.cpu_percent)}%`}></div></div>
          </div>
          <div>
            <div class="field-label">RAM: {metrics.ram_used_mb} / {metrics.ram_total_mb} MB ({metrics.ram_percent.toFixed(1)}%)</div>
            <div class="meter-track"><div class="meter-fill" style={`width:${Math.min(100, metrics.ram_percent)}%`}></div></div>
          </div>
          <div>
            <div class="field-label">DISK: {metrics.disk_used_gb.toFixed(1)} / {metrics.disk_total_gb.toFixed(1)} GB ({metrics.disk_percent.toFixed(1)}%)</div>
            <div class="meter-track"><div class="meter-fill" style={`width:${Math.min(100, metrics.disk_percent)}%`}></div></div>
          </div>
        </div>
      </section>

      {#if platformCaps}
        <section class="cel-panel">
          <div class="cel-header">
            <div class="cel-title">
              <img src={BLENDER_ICONS.platform} alt="" />
              <span>{dict.platformCaps} ({platformCaps.platform.toUpperCase()})</span>
            </div>
          </div>
          <ul>
            {#each platformCaps.platform_highlights as hl}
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
            <img src={BLENDER_ICONS.logs} alt="" />
            <span>{dict.navLogs}</span>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            {#each ["ALL", "INFO", "WARN", "ERROR"] as lvl}
              <button
                class="chip"
                class:active={logFilter === lvl}
                onclick={() => {
                  logFilter = lvl as LogLevel | "ALL";
                  void refreshState();
                }}
              >
                {lvl}
              </button>
            {/each}
            <button class="cel-btn" onclick={() => void api.clearLogs().then(refreshState)}>
              {dict.clearLogs}
            </button>
          </div>
        </div>
        <input
          class="cel-input"
          style="margin-bottom:10px;"
          placeholder="Filter logs..."
          bind:value={logSearch}
          oninput={() => void refreshState()}
        />
        <div class="log-console">
          {#each logs as entry}
            <div class={`log-${entry.level}`}>
              [{entry.level}]{entry.worker_id !== null ? `[W${entry.worker_id}]` : "[SYS]"} {entry.message}
            </div>
          {/each}
        </div>
      </section>
    {/if}

    {#if activeTab === "settings"}
      <section class="cel-panel">
        <div class="cel-header">
          <div class="cel-title">
            <img src={BLENDER_ICONS.settings} alt="" />
            <span>{dict.themeLabel}</span>
          </div>
        </div>
        <div class="theme-grid">
          {#each STUDIO_THEMES as th}
            <button
              class="theme-card"
              class:active={settings.theme === th.id}
              onclick={() => {
                settings.theme = th.id;
                void api.saveSettings(settings);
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
                void api.saveSettings(settings);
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
              max="20"
              bind:value={settings.font_size}
              onchange={() => void api.saveSettings(settings)}
            />
          </div>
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
          placeholder="Paste Tabloom v2 JSON or legacy Advanced Tab Manager v1 JSON here..."
          bind:value={importBuffer}
        ></textarea>
      </section>
    {/if}

    {#if activeTab === "about"}
      <section class="cel-panel" style="display:flex; gap:18px; align-items:center; flex-wrap:wrap;">
        <img src={BLENDER_ICONS.logo} alt="Tabloom Emblem" style="width:120px; height:120px;" />
        <div>
          <h2 style="margin:0 0 6px;">{dict.appTitle} v2.0.0</h2>
          <p style="margin:0 0 8px; color:var(--text-muted);">{dict.subtitle}</p>
          <p style="margin:0;">
            Built with <strong>Tauri v2 + Svelte 5 + Rust</strong> and custom <strong>headless Blender</strong> cel-shaded studio icons.
            Supports Windows, macOS, Linux, and Android with 100x+ concurrency.
          </p>
        </div>
      </section>
    {/if}
  </main>
</div>
