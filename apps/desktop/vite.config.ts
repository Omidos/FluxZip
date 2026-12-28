import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import {cpSync,mkdirSync} from "node:fs";
import {resolve} from "node:path";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react(),{name:"offline-pdf-assets",closeBundle(){const out=resolve("dist/pdf-assets");mkdirSync(out,{recursive:true});for(const name of ["cmaps","standard_fonts","iccs","wasm"])cpSync(resolve("node_modules/pdfjs-dist",name),resolve(out,name),{recursive:true});cpSync(resolve("node_modules/pdfjs-dist/LICENSE"),resolve(out,"LICENSE"));}}],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: "es2022",
    minify: !process.env.TAURI_ENV_DEBUG ? "esbuild" : false,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});
