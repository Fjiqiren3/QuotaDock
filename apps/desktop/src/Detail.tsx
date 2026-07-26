/**
 * 详情窗。
 *
 * 按 `docs/product/ui-sketches.md` 第 2 节。这个界面最重要的不是把数字画好看，
 * 而是**把几种「没有数据」如实区分开**（§4.4）：
 *
 * - 算不出百分比 → 「不可得」，不是 0%
 * - 接口没给重置时间 → 「接口未提供」，不是空白
 * - 窗口时长没确认 → 整条不显示，不是显示一个猜的时长
 * - 请求失败 → 逐厂商显示错误与下一步，其它厂商照常显示
 */
import { useEffect, useState } from "react";

import {
  api,
  formatReset,
  formatWindow,
  PROVIDER_NAMES,
  type SnapshotView,
} from "./api";

interface Props {
  messages: Record<string, string>;
}

export function Detail({ messages }: Props) {
  const [snapshots, setSnapshots] = useState<SnapshotView[]>([]);
  const [refreshing, setRefreshing] = useState(false);
  const [lastUpdated, setLastUpdated] = useState<Date | null>(null);

  const t = (key: string) => messages[key] ?? `⟨${key}⟩`;

  useEffect(() => {
    api.getSnapshots().then((s) => {
      setSnapshots(s);
      if (s.length > 0) setLastUpdated(new Date());
    });
  }, []);

  async function refresh() {
    setRefreshing(true);
    try {
      setSnapshots(await api.refreshNow());
      setLastUpdated(new Date());
    } finally {
      // 无论成败都要解除 loading——失败时界面卡在「刷新中」比失败本身更糟。
      setRefreshing(false);
    }
  }

  return (
    <div className="window">
      <header className="titlebar">
        <span className="title">QuotaDock</span>
        <button onClick={refresh} disabled={refreshing} title="立即刷新">
          {refreshing ? "刷新中…" : "⟳"}
        </button>
      </header>

      <main className="providers">
        {snapshots.length === 0 && (
          <p className="empty">
            尚未配置任何厂商。用托盘菜单打开设置添加凭据。
          </p>
        )}
        {snapshots.map((s) => (
          <ProviderCard key={s.provider} snapshot={s} t={t} />
        ))}
      </main>

      <footer>
        {lastUpdated
          ? `最后更新 ${lastUpdated.toLocaleTimeString(undefined, {
              hour: "2-digit",
              minute: "2-digit",
            })}`
          : "尚未刷新"}
      </footer>
    </div>
  );
}

function ProviderCard({
  snapshot,
  t,
}: {
  snapshot: SnapshotView;
  t: (k: string) => string;
}) {
  const name = PROVIDER_NAMES[snapshot.provider] ?? snapshot.provider;

  return (
    <section className="provider">
      <h2>
        <span className="badge">{name.slice(0, 1)}</span>
        {name}
        {snapshot.status === "stale" && (
          <span className="tag stale">{t("state.stale").replace("{time}", "缓存")}</span>
        )}
        {snapshot.site === "global" && <span className="tag">国际站</span>}
      </h2>

      {snapshot.error ? (
        <ErrorRow error={snapshot.error} t={t} />
      ) : (
        <>
          {snapshot.quotas
            // 窗口时长没确认时整条不显示：显示一个猜的时长比不显示更糟（§7.4）。
            .filter((q) => q.window_confirmed)
            .map((q, i) => (
              <QuotaRow key={i} quota={q} t={t} />
            ))}
          {snapshot.balances.map((b, i) => (
            <div className="row" key={i}>
              <span className="label">余额</span>
              <span className="value">
                {b.currency} {b.items.find((x) => x.kind === "Total")?.amount ?? "—"}
              </span>
              <span className="sub">
                {b.items
                  .filter((x) => x.kind !== "Total")
                  .map((x) => `${kindLabel(x.kind)} ${x.amount}`)
                  .join(" · ")}
              </span>
            </div>
          ))}
        </>
      )}
    </section>
  );
}

function QuotaRow({
  quota,
  t,
}: {
  quota: { window_secs: number; used_percent: number | null; reset_at: string | null };
  t: (k: string) => string;
}) {
  const unavailable = quota.used_percent === null;

  return (
    <div className="row">
      <span className="label">{formatWindow(quota.window_secs)}</span>

      {/* 算不出来时不画进度条：一根空条会被读成「0%」（§4.4）。 */}
      {unavailable ? (
        <span className="value unavailable">不可得</span>
      ) : (
        <>
          <span className="bar">
            <span className="fill" style={{ width: `${quota.used_percent}%` }} />
          </span>
          <span className="value">{Math.round(quota.used_percent!)}%</span>
        </>
      )}

      <span className="sub">
        {quota.reset_at
          ? `重置于 ${formatReset(quota.reset_at)}`
          : /* 智谱 5 小时窗口不提供重置时间（§7.4.1）。留空会被读成
               「还没拿到」，必须说清是接口没给。 */
            t("state.reset_not_provided")}
      </span>
    </div>
  );
}

function ErrorRow({
  error,
  t,
}: {
  error: { message_key: string; action_key: string };
  t: (k: string) => string;
}) {
  return (
    <div className="row error">
      <span className="value">⚠ {t(error.message_key)}</span>
      {/* §4.4 要求每条错误都给出可执行的下一步，少一条用户就会卡住。 */}
      <span className="sub">→ {t(error.action_key)}</span>
    </div>
  );
}

function kindLabel(kind: string): string {
  switch (kind) {
    case "Granted":
      return "赠金";
    case "ToppedUp":
      return "充值";
    case "Voucher":
      return "代金券";
    case "Cash":
      return "现金";
    default:
      return kind;
  }
}
