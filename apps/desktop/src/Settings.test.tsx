import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { Settings } from "./Settings";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  destroy: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ destroy: mocks.destroy }),
}));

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
});
