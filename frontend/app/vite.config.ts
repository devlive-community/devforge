import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

import manifest from "./package.json" with { type: "json" };

// The desktop shell loads the dev server at this port (crates/app/devforge-desktop/tauri.conf.json).
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  define: {
    "import.meta.env.PACKAGE_VERSION": JSON.stringify(manifest.version),
  },
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    target: "es2022",
  },
});
