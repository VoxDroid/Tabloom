import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";

export default defineConfig(({ mode }) => ({
  plugins: [svelte()],
  resolve: {
    conditions: mode === "test" ? ["browser"] : [],
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  test: {
    environment: "jsdom",
    globals: true,
    include: ["src/**/*.test.ts"],
    coverage: {
      provider: "v8",
      reporter: ["text", "lcov"],
      include: ["src/lib/**/*.ts", "src/App.svelte"],
      exclude: ["src/lib/**/*.test.ts"],
      thresholds: {
        "src/lib/**/*.ts": {
          lines: 100,
          functions: 100,
          branches: 95,
          statements: 100,
        },
        "src/App.svelte": {
          lines: 80,
          functions: 80,
          statements: 80,
        },
      },
    },
  },
}));
