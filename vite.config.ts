import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Vite config tuned for Tauri: fixed dev port, no clear-screen so Rust logs
// stay visible, and env vars Tauri injects are passed through.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    target: "esnext",
    // Source maps only for debug builds (`tauri build --debug` sets TAURI_ENV_DEBUG):
    // a release installer should not carry the readable source.
    sourcemap: process.env.TAURI_ENV_DEBUG === "true",
  },
});
