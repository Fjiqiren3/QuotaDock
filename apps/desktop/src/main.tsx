/**
 * 入口。两个窗口共用同一份包，用 `?view=` 区分。
 *
 * 拆成两个 HTML 也可以，但那样第二个窗口打开时要多一次冷加载，
 * 而这个应用的界面本来就很小，共用一份反而更快。
 */
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";

import { api } from "./api";
import { Detail } from "./Detail";
import { Settings } from "./Settings";
import { TaskbarStrip } from "./TaskbarStrip";
import "./styles.css";

function App() {
  const view = new URLSearchParams(location.search).get("view") ?? "detail";
  return view === "taskbar" ? <TaskbarStrip /> : <Dialog view={view} />;
}

function Dialog({ view }: { view: string }) {
  const [messages, setMessages] = useState<Record<string, string> | null>(null);

  // 文案一次性取回，避免每条往返一次 IPC。
  useEffect(() => {
    api.getMessages().then(setMessages);
  }, []);

  if (!messages) return <div className="window">载入中…</div>;
  return view === "settings" ? <Settings messages={messages} /> : <Detail messages={messages} />;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
