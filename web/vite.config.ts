import { defineConfig } from "vitest/config";
import preact from "@preact/preset-vite";

// La aplicación se sirve desde el daemon bajo `/app/`, así que los recursos se
// publican con esa base. La salida queda en `dist/`, que `cargo xtask ui`
// genera y `rust-embed` incrusta en el binario.
export default defineConfig({
  plugins: [preact()],
  base: "/app/",
  build: {
    outDir: "dist",
  },
  test: {
    environment: "node",
    passWithNoTests: true,
    exclude: ["**/node_modules/**", "**/dist/**", "e2e/**"],
  },
});