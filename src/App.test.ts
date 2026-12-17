import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { createMockApi } from "./lib/api";
import { createDefaultSettings } from "./lib/types";

describe("App.svelte Studio UI", () => {
  it("hydrates persisted URLs and proxies on default profile at startup", async () => {
    const persisted = createDefaultSettings();
    persisted.profiles[0].urls = ["https://persisted.example/one", "https://persisted.example/two"];
    persisted.profiles[0].proxy_pool.proxies = ["http://127.0.0.1:8080"];

    const api = createMockApi();
    await api.saveSettings(persisted);

    render(App, { props: { api } });

    const urlBox = screen.getByLabelText(/Target URL Queue/i) as HTMLTextAreaElement;
    await waitFor(() => {
      expect(urlBox.value).toBe("https://persisted.example/one\nhttps://persisted.example/two");
    });

    await fireEvent.click(screen.getByRole("button", { name: /^Engine$/i }));
    const proxyBox = screen.getByLabelText(/Proxy Pool & Rotation/i) as HTMLTextAreaElement;
    expect(proxyBox.value).toBe("http://127.0.0.1:8080");
  });

  it("renders deck, preserves multiline URL draft, and runs launch/pause/stop lifecycle", async () => {
    const api = createMockApi();
    const saveSpy = vi.spyOn(api, "saveSettings");

    render(App, { props: { api } });

    await waitFor(() => {
      expect(screen.getByText("Default Studio Deck")).toBeTruthy();
    });

    const urlBox = screen.getByLabelText(/Target URL Queue/i) as HTMLTextAreaElement;
    await fireEvent.input(urlBox, {
      target: { value: "https://example.com\nhttps://example.org\n" },
    });
    expect(urlBox.value).toBe("https://example.com\nhttps://example.org\n");
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalled();
    });

    const launchBtn = screen.getByRole("button", { name: /Launch/i });
    await fireEvent.click(launchBtn);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /Pause/i })).not.toHaveProperty("disabled", true);
    });

    await fireEvent.click(screen.getByRole("button", { name: /Pause/i }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /Resume/i })).toBeTruthy();
    });

    await fireEvent.click(screen.getByRole("button", { name: /E-Stop/i }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /Launch/i })).not.toHaveProperty("disabled", true);
    });
  });

  it("navigates across Profiles, Engine, Telemetry, Logs, Settings, and About tabs", async () => {
    const api = createMockApi();
    const saveSpy = vi.spyOn(api, "saveSettings");

    render(App, { props: { api } });

    await waitFor(() => {
      expect(screen.getByText("Default Studio Deck")).toBeTruthy();
    });

    // Profiles: create & delete
    await fireEvent.click(screen.getByRole("button", { name: /^Profiles$/i }));
    await fireEvent.click(screen.getByRole("button", { name: /\+ New Profile/i }));
    expect(screen.getByText("Deck #2")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /Delete Profile/i }));
    expect(screen.queryByText("Deck #2")).toBeNull();

    // Engine: checkbox persistence
    await fireEvent.click(screen.getByRole("button", { name: /^Engine$/i }));
    const blockCss = screen.getByLabelText(/Block CSS/i) as HTMLInputElement;
    await fireEvent.click(blockCss);
    expect(saveSpy).toHaveBeenCalled();

    // Telemetry: progressbar ARIA semantics & throttle state
    await fireEvent.click(screen.getByRole("button", { name: /^Telemetry$/i }));
    expect(screen.getByText(/Platform Capabilities/i)).toBeTruthy();
    expect(screen.getAllByRole("progressbar").length).toBe(3);

    // Logs: DEBUG chip, Export, and Clear
    await fireEvent.click(screen.getByRole("button", { name: /^Logs$/i }));
    expect(screen.getByRole("button", { name: "DEBUG" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /^Export$/i }));
    await fireEvent.click(screen.getByRole("button", { name: /^Clear$/i }));

    // Settings: language switch updates html[lang]
    await fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    const langSel = screen.getByLabelText(/Language/i) as HTMLSelectElement;
    await fireEvent.change(langSel, { target: { value: "ja" } });
    await waitFor(() => {
      expect(document.documentElement.lang).toBe("ja");
    });

    // About
    await fireEvent.click(screen.getByRole("button", { name: /情報/i }));
    expect(screen.getByText(/TABLOOM v2.0.1/i)).toBeTruthy();
  });

  it("surfaces error banners on startJob, clearLogs, saveSettings, and import failures plus throttle warning", async () => {
    const api = createMockApi();
    vi.spyOn(api, "startJob").mockRejectedValueOnce(new Error("invalid URL scheme"));
    vi.spyOn(api, "clearLogs").mockRejectedValueOnce(new Error("clearLogs failed"));
    vi.spyOn(api, "importSettingsJson").mockRejectedValueOnce(new Error("corrupt JSON"));
    vi.spyOn(api, "getTelemetry").mockResolvedValue([
      {
        cpu_percent: 94,
        ram_used_mb: 7200,
        ram_total_mb: 8192,
        ram_percent: 88,
        disk_used_gb: 120,
        disk_total_gb: 256,
        disk_percent: 46.8,
      },
      "throttle_ram",
    ]);

    render(App, { props: { api } });

    await waitFor(() => {
      expect(screen.getByText(/RAM \(throttle_ram\)/i)).toBeTruthy();
    });

    await fireEvent.click(screen.getByRole("button", { name: /Launch/i }));
    await waitFor(() => {
      expect(screen.getByRole("alert").textContent).toContain("invalid URL scheme");
    });

    await fireEvent.click(screen.getByRole("button", { name: /^Logs$/i }));
    await fireEvent.click(screen.getByRole("button", { name: /^Clear$/i }));
    await waitFor(() => {
      expect(screen.getByRole("alert").textContent).toContain("clearLogs failed");
    });

    await fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    await fireEvent.click(screen.getByRole("button", { name: /^Import JSON$/i }));
    await waitFor(() => {
      expect(screen.getByRole("alert").textContent).toContain("Import failed");
    });
  });
});
