import { describe, expect, it } from "vitest";

import { normalizeIntervalOnConfirm } from "./Settings";

describe("确认刷新间隔", () => {
  it("低于 5 分钟时提示用户并改为 5 分钟", () => {
    expect(normalizeIntervalOnConfirm(4)).toEqual({
      minutes: 5,
      message: "刷新间隔不能低于 5 分钟，已自动设为 5 分钟",
    });
    expect(normalizeIntervalOnConfirm(5)).toEqual({ minutes: 5, message: null });
  });
});
