import { useEffect, useState } from "react";

import deepseekIcon from "./assets/providers/deepseek.png";
import kimiIcon from "./assets/providers/kimi.bmp";
import zhipuIcon from "./assets/providers/zhipu.bmp";
import { api, formatReset, type ConfigView, type QuotaView, type SnapshotView } from "./api";

const ICONS: Record<string, string> = {
  kimi_code: kimiIcon,
  deepseek: deepseekIcon,
  zhipu: zhipuIcon,
};

const SHORT_NAMES: Record<string, string> = {
  kimi_code: "Kimi",
  deepseek: "DeepSeek",
  zhipu: "智谱",
};

export function TaskbarStrip() {
  const [config, setConfig] = useState<ConfigView | null>(null);
  const [snapshots, setSnapshots] = useState<SnapshotView[]>([]);

  useEffect(() => {
    let alive = true;
    const load = async () => {
      const [nextConfig, nextSnapshots] = await Promise.all([
        api.getConfig(),
        api.getSnapshots(),
      ]);
      if (alive) {
        setConfig(nextConfig);
        setSnapshots(nextSnapshots);
      }
    };

    void load();
    // 后端启动后立即刷新；固定栏每秒读取一次本地快照，网络结果一落地就显示。
    // 这里只走 Tauri IPC，不会因此增加厂商请求频率。
    const timer = window.setInterval(() => void load(), 1_000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, []);

  const enabled = config?.providers.filter((provider) => provider.enabled) ?? [];

  return (
    <div
      className={`taskbar-strip taskbar-style-${config?.taskbar_style ?? "bars"}`}
      aria-label="QuotaDock 套餐额度"
    >
      {enabled.length === 0 ? (
        <div className="taskbar-empty">QuotaDock：请先在设置中启用厂商</div>
      ) : (
        enabled.map((provider) => (
          <ProviderStrip
            key={provider.id}
            provider={provider.id}
            snapshot={snapshots.find((snapshot) => snapshot.provider === provider.id)}
            style={config?.taskbar_style ?? "bars"}
            showResetCountdown={config?.show_reset_countdown ?? false}
            todaySpendEnabled={config?.today_spend ?? false}
          />
        ))
      )}
    </div>
  );
}

function ProviderStrip({
  provider,
  snapshot,
  style,
  showResetCountdown,
  todaySpendEnabled,
}: {
  provider: string;
  snapshot?: SnapshotView;
  style: ConfigView["taskbar_style"];
  showResetCountdown: boolean;
  todaySpendEnabled: boolean;
}) {
  if (style === "rings") {
    return (
      <RingProviderStrip
        provider={provider}
        snapshot={snapshot}
        showResetCountdown={showResetCountdown}
        todaySpendEnabled={todaySpendEnabled}
      />
    );
  }

  return (
    <section
      className={`taskbar-provider taskbar-provider-${provider}`}
      title={providerTooltip(provider, snapshot, todaySpendEnabled)}
      aria-label={SHORT_NAMES[provider] ?? provider}
    >
      <img className="taskbar-provider-icon" src={ICONS[provider]} alt="" />
      <div className="taskbar-provider-values">
        {provider === "deepseek" ? (
          <BalanceLine snapshot={snapshot} todaySpendEnabled={todaySpendEnabled} />
        ) : (
          <>
            <QuotaLine
              label={quotaLabel(quotaFor(snapshot, 18_000), "5h", showResetCountdown)}
              quota={quotaFor(snapshot, 18_000)}
            />
            <QuotaLine
              label={quotaLabel(quotaFor(snapshot, 604_800), "7d", showResetCountdown)}
              quota={quotaFor(snapshot, 604_800)}
            />
          </>
        )}
      </div>
    </section>
  );
}

function RingProviderStrip({
  provider,
  snapshot,
  showResetCountdown,
  todaySpendEnabled,
}: {
  provider: string;
  snapshot?: SnapshotView;
  showResetCountdown: boolean;
  todaySpendEnabled: boolean;
}) {
  const fiveHour = quotaFor(snapshot, 18_000);
  const sevenDay = quotaFor(snapshot, 604_800);

  return (
    <section
      className={`taskbar-provider taskbar-provider-${provider}`}
      title={providerTooltip(provider, snapshot, todaySpendEnabled)}
      aria-label={SHORT_NAMES[provider] ?? provider}
    >
      <div className={`taskbar-ring-icon${provider === "deepseek" ? " is-balance" : ""}`}>
        {provider !== "deepseek" && (
          <svg className="taskbar-rings" viewBox="0 0 40 40" aria-hidden="true">
            <RingCircle radius={17} quota={sevenDay} />
            <RingCircle radius={13} quota={fiveHour} />
          </svg>
        )}
        <img className="taskbar-provider-icon" src={ICONS[provider]} alt="" />
      </div>
      <div className="taskbar-provider-values">
        {provider === "deepseek" ? (
          <BalanceLine snapshot={snapshot} todaySpendEnabled={todaySpendEnabled} />
        ) : (
          <>
            <RingQuotaLine
              label={quotaLabel(fiveHour, "5h", showResetCountdown)}
              quota={fiveHour}
            />
            <RingQuotaLine
              label={quotaLabel(sevenDay, "7d", showResetCountdown)}
              quota={sevenDay}
            />
          </>
        )}
      </div>
    </section>
  );
}

function RingCircle({ radius, quota }: { radius: number; quota?: QuotaView }) {
  const value = quota?.used_percent;
  const percent = value === null || value === undefined ? 0 : Math.min(100, value);
  return (
    <>
      <circle className="taskbar-ring-track" cx="20" cy="20" r={radius} />
      <circle
        className="taskbar-ring-progress"
        cx="20"
        cy="20"
        r={radius}
        pathLength="100"
        strokeDasharray={`${percent} ${100 - percent}`}
        style={{ stroke: value === null || value === undefined ? "transparent" : usageColor(value) }}
      />
    </>
  );
}

function RingQuotaLine({ label, quota }: { label: string; quota?: QuotaView }) {
  const value = quota?.used_percent;
  return (
    <div className="taskbar-ring-quota-line">
      <span
        className="taskbar-ring-dot"
        style={{
          backgroundColor:
            value === null || value === undefined ? "#596b79" : usageColor(value),
        }}
        aria-hidden="true"
      />
      <span className="taskbar-label">{label}</span>
      <span className="taskbar-ring-colon">:</span>
      <span className="taskbar-value">
        {value === null || value === undefined ? "--" : `${Math.round(value)}%`}
      </span>
    </div>
  );
}

function QuotaLine({ label, quota }: { label: string; quota?: QuotaView }) {
  const value = quota?.used_percent;
  return (
    <div className="taskbar-quota-line">
      <span className="taskbar-label">{label}</span>
      <span className="taskbar-bar" aria-hidden="true">
        {value !== null && value !== undefined && (
          <span
            className="taskbar-bar-fill"
            style={{
              width: `${Math.min(100, value)}%`,
              backgroundColor: usageColor(value),
            }}
          />
        )}
      </span>
      <span className="taskbar-value">
        {value === null || value === undefined ? "--" : `${Math.round(value)}%`}
      </span>
    </div>
  );
}

export function usageColor(value: number) {
  if (value >= 90) return "#ff5d73";
  if (value >= 70) return "#ffc14d";
  return "#5cc8ff";
}

function BalanceLine({
  snapshot,
  todaySpendEnabled,
}: {
  snapshot?: SnapshotView;
  todaySpendEnabled: boolean;
}) {
  const balance = snapshot?.balances[0];
  const amount = balance?.items.find((item) => item.kind === "Total")?.amount;
  const spend = todaySpendEnabled ? snapshot?.today_spend : null;
  return (
    <>
      <div className="taskbar-balance-title">余额</div>
      <div className="taskbar-balance-value">
        {amount
          ? spend
            ? // 消耗/余额样式（如 ¥1.53/¥80.06）；消耗字符串已由后端去尾零。
              `${currencySymbol(balance.currency)}${spend}/${currencySymbol(balance.currency)}${amount}`
            : `${currencySymbol(balance.currency)}${amount}`
          : "--"}
      </div>
    </>
  );
}

function quotaFor(snapshot: SnapshotView | undefined, seconds: number) {
  return snapshot?.quotas.find(
    (quota) => quota.window_confirmed && quota.window_secs === seconds,
  );
}

/**
 * 窗口标签：开启倒计时且 reset_at 可用时显示「剩余时间/周期」（如 `4.2h/5h`），
 * 否则回退静态标签。与 quota-core 的 countdown.rs 是同款规则，两边输出
 * 必须逐字一致。
 */
export function quotaLabel(
  quota: QuotaView | undefined,
  fallback: string,
  showResetCountdown: boolean,
): string {
  if (!showResetCountdown || !quota?.reset_at) return fallback;
  const remaining = (new Date(quota.reset_at).getTime() - Date.now()) / 1000;
  if (remaining <= 0) return fallback;
  const suffix =
    quota.window_secs >= 86_400
      ? `${Math.floor(quota.window_secs / 86_400)}d`
      : `${Math.floor(quota.window_secs / 3_600)}h`;
  if (remaining >= 86_400) return `${Math.floor(remaining / 86_400)}d/${suffix}`;
  if (remaining >= 3_600) return `${(remaining / 3_600).toFixed(1)}h/${suffix}`;
  return `${Math.floor(remaining / 60)}min/${suffix}`;
}

function currencySymbol(currency: string) {
  if (currency === "CNY") return "¥";
  if (currency === "USD") return "$";
  return `${currency} `;
}

function providerTooltip(
  provider: string,
  snapshot?: SnapshotView,
  todaySpendEnabled = false,
) {
  const lines = [SHORT_NAMES[provider] ?? provider];
  if (!snapshot) return `${lines[0]}\n尚无额度数据`;
  if (snapshot.error) return `${lines[0]}\n额度查询失败`;

  for (const quota of snapshot.quotas.filter((item) => item.window_confirmed)) {
    const label = quota.window_secs === 18_000 ? "5h" : quota.window_secs === 604_800 ? "7d" : "";
    const value = quota.used_percent === null ? "不可得" : `已用 ${Math.round(quota.used_percent)}%`;
    const reset = quota.reset_at ? `，重置于 ${formatReset(quota.reset_at)}` : "，重置时间未提供";
    lines.push(`${label || `${quota.window_secs}s`}：${value}${reset}`);
  }
  for (const balance of snapshot.balances) {
    const amount = balance.items.find((item) => item.kind === "Total")?.amount;
    if (amount) lines.push(`余额：${currencySymbol(balance.currency)}${amount}`);
  }
  const spend = todaySpendEnabled ? snapshot.today_spend : null;
  if (spend) {
    const symbol = snapshot.balances[0] ? currencySymbol(snapshot.balances[0].currency) : "";
    lines.push(`今日消耗：${symbol}${spend}`);
  }
  return lines.join("\n");
}
