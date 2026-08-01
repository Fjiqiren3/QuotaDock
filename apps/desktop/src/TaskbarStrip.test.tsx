import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import type { ConfigView, SnapshotView } from "./api";

let config: ConfigView = {
  providers: [
    { id: "kimi_code", enabled: true, site: "cn", has_secret: true },
    { id: "deepseek", enabled: true, site: "cn", has_secret: true },
    { id: "zhipu", enabled: false, site: "cn", has_secret: true },
  ],
  primary: "kimi_code",
  interval_minutes: 10,
  theme: "system",
  language: "zh-CN",
  tray_display: "percent",
  taskbar_style: "bars",
  merge_tooltips: false,
  start_at_login: false,
  proxy_mode: "system",
  recovered_backup: null,
};

const snapshots: SnapshotView[] = [
  {
    provider: "kimi_code",
    site: "cn",
    status: "ok",
    quotas: [
      {
        window_secs: 18_000,
        window_confirmed: true,
        used_percent: 37,
        reset_at: "2026-07-28T16:00:00Z",
      },
      {
        window_secs: 604_800,
        window_confirmed: true,
        used_percent: 73,
        reset_at: null,
      },
    ],
    balances: [],
  },
  {
    provider: "deepseek",
    site: "cn",
    status: "ok",
    quotas: [],
    balances: [{ currency: "CNY", items: [{ kind: "Total", amount: "18.84" }] }],
  },
];

vi.mock("./api", async () => {
  const actual = await vi.importActual<typeof import("./api")>("./api");
  return {
    ...actual,
    api: {
      getConfig: () => Promise.resolve(config),
      getSnapshots: () => Promise.resolve(snapshots),
    },
  };
});

const { TaskbarStrip, usageColor } = await import("./TaskbarStrip");

afterEach(() => {
  cleanup();
  config = { ...config, taskbar_style: "bars" };
});

it("固定栏只显示已启用厂商，并显示已使用比例与余额", async () => {
  render(<TaskbarStrip />);

  expect((await screen.findByLabelText("Kimi")).textContent).toContain("37%");
  expect(screen.getByLabelText("Kimi").textContent).toContain("73%");
  expect(screen.getByLabelText("DeepSeek").textContent).toContain("¥18.84");
  expect(screen.queryByLabelText("智谱")).toBeNull();
  expect(screen.getByLabelText("Kimi").title).toContain("重置于");
  expect(screen.getByLabelText("Kimi").querySelectorAll(".taskbar-bar")).toHaveLength(2);
  expect(screen.getByLabelText("Kimi").querySelector(".taskbar-rings")).toBeNull();
});

it("血条按已使用比例变色，100% 必须为红色", () => {
  expect(usageColor(0)).toBe("#5cc8ff");
  expect(usageColor(70)).toBe("#ffc14d");
  expect(usageColor(100)).toBe("#ff5d73");
});

it("环形样式用双层额度环，且不渲染旧血条", async () => {
  config = { ...config, taskbar_style: "rings" };
  render(<TaskbarStrip />);

  const kimi = await screen.findByLabelText("Kimi");
  const rings = kimi.querySelectorAll<SVGCircleElement>(".taskbar-ring-progress");
  expect(rings).toHaveLength(2);
  expect(rings[0]!.style.stroke).toBe("rgb(255, 193, 77)");
  expect(rings[1]!.style.stroke).toBe("rgb(92, 200, 255)");
  expect(kimi.textContent).toContain("5h:37%");
  expect(kimi.textContent).toContain("7d:73%");
  expect(kimi.querySelector(".taskbar-bar")).toBeNull();
});
