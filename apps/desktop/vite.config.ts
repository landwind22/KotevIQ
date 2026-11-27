import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  // The bundle loads from disk inside the desktop shell, never over a network.
  build: { target: "es2022", chunkSizeWarningLimit: 800 },
  test: {
    environment: "jsdom",
    setupFiles: ["src/test/setup.ts"],
    // axe over a whole screen, twice per language test, outlasts the 5 s default on a cold run.
    testTimeout: 30_000,
    // Tests read the theme as text to check its contrast; Vitest otherwise blanks CSS.
    css: { include: [/theme\.css/] },
    // No user lives here, so anything formatted in the default zone instead of an explicit one shows up wrong.
    env: { TZ: "Pacific/Kiritimati" },
    coverage: {
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      exclude: ["src/**/*.test.{ts,tsx}", "src/test/**", "src/main.tsx", "src/**/*.d.ts"],
      thresholds: { lines: 90, branches: 80, functions: 85, statements: 90 },
    },
  },
});
