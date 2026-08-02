/**
 * 后端命令的类型化封装。
 *
 * 这些类型必须与 `src-tauri/src/commands.rs` 的 `*View` 一一对应。
 * 两边分开写是有代价的，但比让前端直接吃核心类型好——后者会让核心层
 * 加个字段就悄悄漏到界面上。
 *
 * 注意几个 `| null`：它们不是可有可无的松散类型，而是**承载语义的**。
 * 见各字段的注释。
 */
import { invoke } from "@tauri-apps/api/core";

export interface QuotaView {
  window_secs: number;
  /** false 时**不得展示该条目**：窗口时长没解出来，显示任何数字都是猜的。 */
  window_confirmed: boolean;
  /** `null` = 算不出来。必须显示「不可得」，**不能当 0 处理**。 */
  used_percent: number | null;
  /** `null` = 接口未提供（智谱 5 小时窗口就是如此）。不是「还没拿到」。 */
  reset_at: string | null;
}

export interface BalanceItemView {
  kind: string;
  /** 十进制字符串。**不要 parseFloat**——这是钱，转 number 会丢精度。 */
  amount: string;
}

export interface BalanceView {
  currency: string;
  items: BalanceItemView[];
}

export interface ErrorView {
  message_key: string;
  action_key: string;
  diagnostic_code: string;
}

export interface SnapshotView {
  provider: string;
  site: string;
  status: "ok" | "stale" | "failed";
  quotas: QuotaView[];
  balances: BalanceView[];
  /** DeepSeek 当日累计消耗（十进制字符串，去尾零）。仅功能开启且有记录时存在。 */
  today_spend?: string | null;
  error?: ErrorView;
}

export interface ProviderConfigView {
  id: string;
  enabled: boolean;
  site: string;
  /** 只回答有无。后端没有任何命令能取回凭据内容。 */
  has_secret: boolean;
}

/** 托盘图标显示什么。与 `quota_core::TrayDisplay` 的 serde 表示一致。 */
export type TrayDisplay = "app_icon" | "percent" | "status_only";
export type TaskbarStyle = "bars" | "rings";

export interface ConfigView {
  providers: ProviderConfigView[];
  primary: string | null;
  interval_minutes: number;
  theme: string;
  language: string;
  tray_display: TrayDisplay;
  taskbar_style: TaskbarStyle;
  merge_tooltips: boolean;
  show_reset_countdown: boolean;
  today_spend: boolean;
  /** 任务栏额度条显示在任务栏左侧（横向任务栏有效）。 */
  taskbar_on_left: boolean;
  start_at_login: boolean;
  proxy_mode: string;
  /** 非空表示配置文件曾损坏、已恢复默认值，备份留在这个路径。 */
  recovered_backup: string | null;
}

export const api = {
  getSnapshots: () => invoke<SnapshotView[]>("get_snapshots"),
  refreshNow: () => invoke<SnapshotView[]>("refresh_now"),
  getConfig: () => invoke<ConfigView>("get_config"),
  getMessages: () => invoke<Record<string, string>>("get_messages"),

  setProvider: (id: string, enabled: boolean, site: string) =>
    invoke<void>("set_provider", { args: { id, enabled, site } }),
  reorderProviders: (order: string[]) => invoke<void>("reorder_providers", { order }),
  setPrimary: (id: string | null) => invoke<void>("set_primary", { id }),
  setInterval: (minutes: number) => invoke<void>("set_interval", { minutes }),
  setTrayDisplay: (mode: TrayDisplay) => invoke<void>("set_tray_display", { mode }),
  setTaskbarStyle: (style: TaskbarStyle) =>
    invoke<void>("set_taskbar_style", { style }),
  setMergeTooltips: (enabled: boolean) =>
    invoke<void>("set_merge_tooltips", { enabled }),
  setShowResetCountdown: (enabled: boolean) =>
    invoke<void>("set_show_reset_countdown", { enabled }),
  setTodaySpend: (enabled: boolean) =>
    invoke<void>("set_today_spend", { enabled }),
  setTaskbarOnLeft: (enabled: boolean) =>
    invoke<void>("set_taskbar_on_left", { enabled }),

  /** 保存并**立即验证**。返回本次验证的结果，供界面当场显示。 */
  setSecret: (id: string, site: string, secret: string) =>
    invoke<SnapshotView>("set_secret", { id, site, secret }),
  deleteSecret: (id: string, site: string) => invoke<void>("delete_secret", { id, site }),

  /**
   * 读取**系统实际的**登录项状态，而不是配置里的意图。
   *
   * 两者会不一致：用户可能在任务管理器里禁用过。显示配置值就是在骗人。
   */
  getAutostart: () => invoke<boolean>("get_autostart"),
  setAutostart: (enabled: boolean) => invoke<void>("set_autostart", { enabled }),

  exportDiagnostics: () => invoke<string>("export_diagnostics"),
};

/** 厂商显示名。内部 ID 稳定，显示名可翻译（§12）。 */
export const PROVIDER_NAMES: Record<string, string> = {
  kimi_code: "Kimi Code",
  deepseek: "DeepSeek",
  zhipu: "智谱 Coding Plan",
};

/** 只有智谱需要选站点：Kimi 的平台差异体现在 key 本身而不是 host。 */
export const NEEDS_SITE = new Set(["zhipu"]);

/**
 * 把窗口秒数渲染成人话。
 *
 * 刻意不写死「5 小时 / 7 天」——窗口时长由厂商定义且可能新增（§7.4）。
 */
export function formatWindow(secs: number): string {
  if (secs >= 86400) {
    const days = secs / 86400;
    return `${Number.isInteger(days) ? days : days.toFixed(1)} 天`;
  }
  const hours = secs / 3600;
  return `${Number.isInteger(hours) ? hours : hours.toFixed(1)} 小时`;
}

/** 重置时间按用户本地时区显示。核心层统一存 UTC（§9.3）。 */
export function formatReset(iso: string): string {
  const d = new Date(iso);
  const sameDay = d.toDateString() === new Date().toDateString();
  return sameDay
    ? d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleString(undefined, {
        month: "numeric",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit",
      });
}
