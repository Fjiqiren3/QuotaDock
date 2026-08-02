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
  show_reset_countdown: false,
  today_spend: false,
  taskbar_on_left: false,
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

const { TaskbarStrip, usageColor, quotaLabel } = await import("./TaskbarStrip");

afterEach(() => {
  cleanup();
  config = { ...config, taskbar_style: "bars", show_reset_countdown: false, today_spend: false };
  delete snapshots[1]!.today_spend;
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

it("倒计时标签与后端 countdown.rs 同款规则", () => {
  const quota = (secs: number, reset: string | null) => ({
    window_secs: secs,
    window_confirmed: true,
    used_percent: 10,
    reset_at: reset,
  });
  const future = (ms: number) => new Date(Date.now() + ms).toISOString();

  expect(quotaLabel(quota(604_800, future(6.5 * 86_400_000)), "7d", true)).toBe("6d/7d");
  expect(quotaLabel(quota(18_000, future(4.2 * 3_600_000)), "5h", true)).toBe("4.2h/5h");
  expect(quotaLabel(quota(604_800, future(20.2 * 3_600_000)), "7d", true)).toBe("20.2h/7d");
  expect(quotaLabel(quota(18_000, future(45.5 * 60_000)), "5h", true)).toBe("45min/5h");
  // 缺失、过期、未开启都回退静态标签。
  expect(quotaLabel(quota(18_000, null), "5h", true)).toBe("5h");
  expect(quotaLabel(quota(18_000, future(-1_000)), "5h", true)).toBe("5h");
  expect(quotaLabel(quota(18_000, future(4.2 * 3_600_000)), "5h", false)).toBe("5h");
});

it("开启今日消耗后 DeepSeek 显示消耗/余额样式，tooltip 追加一行", async () => {
  config = { ...config, today_spend: true };
  snapshots[1]!.today_spend = "1.53";
  render(<TaskbarStrip />);

  const deepseek = await screen.findByLabelText("DeepSeek");
  expect(deepseek.textContent).toContain("¥1.53/¥18.84");
  expect(deepseek.title).toContain("今日消耗：¥1.53");
});

it("未开启今日消耗时保持纯余额显示", async () => {
  snapshots[1]!.today_spend = "1.53";
  render(<TaskbarStrip />);

  const deepseek = await screen.findByLabelText("DeepSeek");
  expect(deepseek.textContent).toContain("¥18.84");
  expect(deepseek.textContent).not.toContain("1.53");
  expect(deepseek.title).not.toContain("今日消耗");
});
