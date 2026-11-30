import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
export default defineConfig({
  plugins: [react()],
  build: { outDir: "../web", emptyOutDir: true, target: "es2022" },
  server: {
    proxy: {
      "/api": process.env.MINI_ICLOUD_PROXY || "http://127.0.0.1:7201",
      "/health": process.env.MINI_ICLOUD_PROXY || "http://127.0.0.1:7201",
    },
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./tests/setup.ts"],
    include: ["tests/**/*.test.{ts,tsx}"],
    restoreMocks: true,
  },
});
