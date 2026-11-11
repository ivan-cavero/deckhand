import { defineConfig } from "vite";

// Tauri expects a fixed port and does not want vite to clear the screen while
// it is streaming Rust compiler output.
export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**", "**/target/**"],
    },
  },
  build: {
    target: "es2022",
    // Vite 8 minifies with Oxc; the esbuild path is deprecated and would
    // require installing esbuild separately.
    minify: "oxc",
    sourcemap: true,
  },
});
