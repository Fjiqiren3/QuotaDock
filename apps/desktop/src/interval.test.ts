import { describe, expect, it } from "vitest";

import { intervalValidationMessage } from "./Settings";

describe("刷新间隔校验", () => {
  it("低于 5 分钟时提示用户", () => {
    expect(intervalValidationMessage(4)).toBe("刷新间隔不能低于 5 分钟");
    expect(intervalValidationMessage(5)).toBeNull();
  });
});
