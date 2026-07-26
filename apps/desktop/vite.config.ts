import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// 前端产物给 Tauri 用，不上传 CDN，因此不做 base 配置。
// 只输出一个 index.html：两个窗口用 ?view= 区分，共用同一份包——
// 拆包会让第二个窗口打开时多一次冷加载，而这个应用的界面本来就很小。
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // WebView2 与 WKWebView 都是较新的引擎，不必为老浏览器降级。
    target: "es2022",
  },
  server: { port: 5173, strictPort: true },
  clearScreen: false,
});
