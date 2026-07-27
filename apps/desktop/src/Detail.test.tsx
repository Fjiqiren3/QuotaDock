/**
 * 详情窗的失败态渲染测试。
 *
 * 这几条是 PROJECT_PLAN.md §4.4 的核心纪律，也是整个项目里被强调最多的
 * 不变量。它们全部落在 JSX 的条件分支上——最容易在一次「顺手改改样式」
 * 里被改坏，且改坏之后界面看起来完全正常（一个 0% 和一个真的 0% 长得一样）。
 *
 * 截图只能验证一次，测试能验证每一次。
 */
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { SnapshotView } from "./api";

// 组件在 mount 时会调后端，这里桩掉——本文件只测渲染。
//
// mock 读一个可变量而不是每个用例重新 mock：`vi.doMock` 只影响后续的
// 动态 import，而组件在文件顶部就已导入，重新 mock 不会生效。
let mockSnapshots: SnapshotView[] = [];

vi.mock("./api", async () => {
  const actual = await vi.importActual<typeof import("./api")>("./api");
  return {
    ...actual,
    api: {
      getSnapshots: () => Promise.resolve(mockSnapshots),
      refreshNow: () => Promise.resolve(mockSnapshots),
    },
  };
});

const { Detail } = await import("./Detail");

const MESSAGES: Record<string, string> = {
  "state.reset_not_provided": "重置时间：接口未提供",
  "state.stale": "非最新（{time} 的数据）",
  "error.invalid_credential": "凭据无效或已过期",
  "action.update_credential": "在设置中更新 API Key",
  "error.not_configured": "未配置凭据",
  "action.add_credential": "在设置中添加凭据",
};

function snapshot(over: Partial<SnapshotView> = {}): SnapshotView {
  return {
    provider: "zhipu",
    site: "cn",
    status: "ok",
    quotas: [],
    balances: [],
    ...over,
  };
}

// vitest 配置里 globals: false，testing-library 不会自动清理。
// 不清理的话上一个用例的 DOM 会残留，findByText 撞到多个元素——
// 而且更糟的是，有些断言会因为读到别的用例的 DOM 而**假通过**。
afterEach(cleanup);

/** 渲染一组已知快照。 */
function renderWith(snapshots: SnapshotView[]) {
  mockSnapshots = snapshots;
  return render(<Detail messages={MESSAGES} />);
}

describe("详情窗的「没有数据」区分", () => {
  it("算不出百分比时显示「不可得」而不是 0%", async () => {
    // 两者在界面上必须能区分：0% 是「没用过」，不可得是「接口没给或字段缺失」。
    const { container } = renderWith([
      snapshot({
        quotas: [
          { window_secs: 18000, window_confirmed: true, used_percent: null, reset_at: null },
        ],
      }),
    ]);
    await screen.findByText("不可得");

    expect(container.querySelector(".bar")).toBeNull();
    // 关键：不能出现任何形式的 0%
    expect(container.textContent).not.toContain("0%");
  });

  it("重置时间为 null 时说明是接口未提供，而不是留空", async () => {
    // 智谱 5 小时窗口就是这样（§7.4.1）。留空会被读成「还没拿到」。
    renderWith([
      snapshot({
        quotas: [
          { window_secs: 18000, window_confirmed: true, used_percent: 25, reset_at: null },
        ],
      }),
    ]);
    await screen.findByText("重置时间：接口未提供");
  });

  it("窗口时长未确认的条目整条不显示", async () => {
    // 显示一个猜的时长比不显示更糟（§7.4）。
    const { container } = renderWith([
      snapshot({
        quotas: [
          { window_secs: 0, window_confirmed: false, used_percent: 42, reset_at: null },
          { window_secs: 18000, window_confirmed: true, used_percent: 25, reset_at: null },
        ],
      }),
    ]);
    await screen.findByText("5 小时");

    // 只看百分比本身。原先是拿整个 container.textContent 找 "42"，
    // 而「最后更新 08:42」里也有 42——这条测试每天在 42 分那一分钟会自己挂掉，
    // 挂的时候还看起来像是产品坏了。
    const values = [...container.querySelectorAll(".value")].map((e) => e.textContent);
    expect(values).toEqual(["25%"]);
    expect(container.querySelectorAll(".bar")).toHaveLength(1);
  });
});

describe("失败态逐厂商呈现", () => {
  it("一家失败不影响另一家显示数据", async () => {
    // §11 的要求要一路贯彻到界面：一家的错误不该遮住另一家的数据。
    const { container } = renderWith([
      snapshot({
        provider: "zhipu",
        status: "failed",
        error: {
          message_key: "error.invalid_credential",
          action_key: "action.update_credential",
          diagnostic_code: "zhipu.code401",
        },
      }),
      snapshot({
        provider: "kimi_code",
        quotas: [
          {
            window_secs: 604800,
            window_confirmed: true,
            used_percent: 30,
            reset_at: "2026-02-11T17:32:50Z",
          },
        ],
      }),
    ]);

    await screen.findByText(/凭据无效或已过期/);
    expect(container.textContent).toContain("30%");
  });

  it("每条错误都带出可执行的下一步", async () => {
    // §4.4：只说「失败了」会让用户卡住。
    renderWith([
      snapshot({
        status: "failed",
        error: {
          message_key: "error.not_configured",
          action_key: "action.add_credential",
          diagnostic_code: "zhipu.no_credential",
        },
      }),
    ]);
    await screen.findByText(/未配置凭据/);
    await screen.findByText(/在设置中添加凭据/);
  });

  it("失败的厂商不显示任何额度行", async () => {
    // 后端保证失败快照 quotas 为空，前端不该自己造出行来。
    const { container } = renderWith([
      snapshot({
        status: "failed",
        error: {
          message_key: "error.invalid_credential",
          action_key: "action.update_credential",
          diagnostic_code: "d",
        },
      }),
    ]);
    await screen.findByText(/凭据无效/);
    expect(container.querySelectorAll(".bar")).toHaveLength(0);
  });

  it("诊断码不出现在界面上", async () => {
    // 它是给「复制诊断信息」用的，不是给用户读的。
    const { container } = renderWith([
      snapshot({
        status: "failed",
        error: {
          message_key: "error.invalid_credential",
          action_key: "action.update_credential",
          diagnostic_code: "zhipu.code401",
        },
      }),
    ]);
    await screen.findByText(/凭据无效/);
    expect(container.textContent).not.toContain("zhipu.code401");
  });
});

describe("金额", () => {
  it("按字符串原样显示，不经过浮点", async () => {
    // 转 number 会丢精度，而这是钱（§9.3）。
    const { container } = renderWith([
      snapshot({
        provider: "deepseek",
        balances: [
          {
            currency: "CNY",
            items: [
              { kind: "Total", amount: "123.46" },
              { kind: "Granted", amount: "23.46" },
            ],
          },
        ],
      }),
    ]);
    await screen.findByText(/123\.46/);
    expect(container.textContent).toContain("23.46");
  });
});
