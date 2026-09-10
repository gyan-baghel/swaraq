import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async ({ command }) => ({
  define: {
    "import.meta.env.VITE_SWARAQ_DIAGNOSTICS": JSON.stringify(
      // @ts-expect-error process is a nodejs global
      command === "serve" && process.env.SWARAQ_DIAGNOSTICS === "1" ? "1" : "0",
    ),
  },
  plugins: [react(), tailwindcss()],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1425,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1426,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },

  test: {
    // Tests live outside `src`, mirroring its folder layout.
    include: ["tests/**/*.test.{ts,tsx}"],
    // Component and DOM-facing tests need a document; the pure ones don't care.
    environment: "jsdom",
  },
}));
