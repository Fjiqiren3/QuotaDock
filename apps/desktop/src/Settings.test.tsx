import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Settings } from "./Settings";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  destroy: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ destroy: mocks.destroy }),
}));

// 不设 globals 时自动清理不可靠，显式 cleanup，避免上一个用例的 DOM
// 残留让 getByRole 命中重复元素。
afterEach(() => {
  cleanup();
});

describe("设置确认", () => {
  beforeEach(() => {
    mocks.invoke.mockReset();
    mocks.destroy.mockReset();
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "get_config") {
        return Promise.resolve({
          providers: [],
          primary: null,
          interval_minutes: 10,
          theme: "system",
          language: "system",
          tray_display: "app_icon",
          taskbar_style: "bars",
          merge_tooltips: false,
          show_reset_countdown: false,
          today_spend: false,
          taskbar_on_left: false,
          start_at_login: false,
          proxy_mode: "environment",
          recovered_backup: null,
        });
      }
      if (command === "get_autostart") return Promise.resolve(false);
      return Promise.resolve();
    });
  });

  it("点击确定时把过小的刷新间隔设为 5 分钟并关闭窗口", async () => {
    const alert = vi.spyOn(window, "alert").mockImplementation(() => undefined);
    render(<Settings messages={{}} />);

    fireEvent.click(await screen.findByRole("button", { name: "常规" }));
    fireEvent.change(screen.getByRole("spinbutton"), { target: { value: "3" } });
    fireEvent.click(screen.getByRole("button", { name: "确定" }));

    await waitFor(() => {
      expect(mocks.invoke).toHaveBeenCalledWith("set_interval", { minutes: 5 });
      expect(mocks.destroy).toHaveBeenCalledOnce();
    });
    expect(alert).toHaveBeenCalledWith("刷新间隔不能低于 5 分钟，已自动设为 5 分钟");
    alert.mockRestore();
  });

  it("可以选择合并任务栏悬浮信息", async () => {
    render(<Settings messages={{}} />);

    fireEvent.click(await screen.findByRole("button", { name: "常规" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "合并厂商悬浮信息" }));

    await waitFor(() => {
      expect(mocks.invoke).toHaveBeenCalledWith("set_merge_tooltips", { enabled: true });
    });
  });

  it("可以切换任务栏窗口显示在左侧", async () => {
    render(<Settings messages={{}} />);

    fireEvent.click(await screen.findByRole("button", { name: "常规" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "任务栏窗口显示在左侧" }));

    await waitFor(() => {
      expect(mocks.invoke).toHaveBeenCalledWith("set_taskbar_on_left", { enabled: true });
    });
  });
});
