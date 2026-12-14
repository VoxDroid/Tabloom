import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { createMockApi } from "./lib/api";

describe("App.svelte Studio UI", () => {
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
    expect(saveSpy).toHaveBeenCalled();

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

    // Telemetry
    await fireEvent.click(screen.getByRole("button", { name: /^Telemetry$/i }));
    expect(screen.getByText(/Platform Capabilities/i)).toBeTruthy();

    // Logs: DEBUG chip + Export
    await fireEvent.click(screen.getByRole("button", { name: /^Logs$/i }));
    expect(screen.getByRole("button", { name: "DEBUG" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /^Export$/i }));

    // Settings: language switch updates html[lang]
    await fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));
    const langSel = screen.getByLabelText(/Language/i) as HTMLSelectElement;
    await fireEvent.change(langSel, { target: { value: "ja" } });
    await waitFor(() => {
      expect(document.documentElement.lang).toBe("ja");
    });

    // About
    await fireEvent.click(screen.getByRole("button", { name: /情報/i }));
    expect(screen.getByText(/TABLOOM v2.0.0/i)).toBeTruthy();
  });
});
