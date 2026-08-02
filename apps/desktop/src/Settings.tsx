/**
 * 设置窗。
 *
 * 按 `docs/product/ui-sketches.md` 第 3 节。两条硬性要求：
 *
 * 1. **凭据只写不读。** 输入框永远是空的，已配置时旁边显示「已配置」而不是
 *    掩码后的内容——后端根本没有取回凭据的命令（§10.1）。
 * 2. **保存后立即验证并当场显示结果**（§18.15）。站点选错在智谱上很容易
 *    发生，等到下个刷新周期才报错时用户已经离开这个界面了。
 */
import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import {
  api,
  NEEDS_SITE,
  PROVIDER_NAMES,
  type ConfigView,
  type ProviderConfigView,
  type TaskbarStyle,
  type TrayDisplay,
} from "./api";

interface Props {
  messages: Record<string, string>;
}

export function normalizeIntervalOnConfirm(minutes: number): {
  minutes: number;
  message: string | null;
} {
  if (!Number.isFinite(minutes) || minutes < 5) {
    return {
      minutes: 5,
      message: "刷新间隔不能低于 5 分钟，已自动设为 5 分钟",
    };
  }
  if (minutes > 1440) {
    return {
      minutes: 1440,
      message: "刷新间隔不能高于 1440 分钟，已自动设为 1440 分钟",
    };
  }
  return { minutes, message: null };
}

export function Settings({ messages }: Props) {
  const [config, setConfig] = useState<ConfigView | null>(null);
  const [tab, setTab] = useState<"providers" | "general">("providers");
  const [intervalDraft, setIntervalDraft] = useState<string | null>(null);
  const [confirmError, setConfirmError] = useState<string | null>(null);

  const t = (key: string) => messages[key] ?? `⟨${key}⟩`;
  const reload = () =>
    api.getConfig().then((next) => {
      setConfig(next);
      setIntervalDraft((current) => current ?? String(next.interval_minutes));
    });

  useEffect(() => {
    reload();
  }, []);

  if (!config) return <div className="window">载入中…</div>;

  return (
    <div className="window">
      <header className="titlebar">
        <span className="title">设置</span>
      </header>

      {config.recovered_backup && (
        <div className="notice">
          配置文件曾损坏，已恢复默认值。原文件保留在
          <code>{config.recovered_backup}</code>
        </div>
      )}

      <nav className="tabs">
        <button
          className={tab === "providers" ? "active" : ""}
          onClick={() => setTab("providers")}
        >
          厂商
        </button>
        <button className={tab === "general" ? "active" : ""} onClick={() => setTab("general")}>
          常规
        </button>
      </nav>

      <main>
        {tab === "providers" ? (
          <div className="providers">
            {config.providers.map((p) => (
              <ProviderRow
                key={p.id}
                provider={p}
                isPrimary={config.primary === p.id}
                onChanged={reload}
                t={t}
              />
            ))}
          </div>
        ) : (
          <General
            config={config}
            intervalDraft={intervalDraft ?? String(config.interval_minutes)}
            onIntervalDraftChanged={setIntervalDraft}
            onChanged={reload}
          />
        )}
      </main>

      <footer className="settings-actions">
        {confirmError && <span className="field-error">{confirmError}</span>}
        <button
          className="primary-action"
          onClick={async () => {
            const normalized = normalizeIntervalOnConfirm(Number(intervalDraft));
            setIntervalDraft(String(normalized.minutes));
            if (normalized.message) {
              window.alert(normalized.message);
            }
            try {
              await api.setInterval(normalized.minutes);
              await getCurrentWindow().destroy();
            } catch (error) {
              setConfirmError(String(error));
            }
          }}
        >
          确定
        </button>
      </footer>
    </div>
  );
}

type SaveState =
  | { kind: "idle" }
  | { kind: "saving" }
  | { kind: "ok" }
  | { kind: "failed"; messageKey: string; actionKey: string };

function ProviderRow({
  provider,
  isPrimary,
  onChanged,
  t,
}: {
  provider: ProviderConfigView;
  isPrimary: boolean;
  onChanged: () => void;
  t: (k: string) => string;
}) {
  const [secret, setSecret] = useState("");
  const [save, setSave] = useState<SaveState>({ kind: "idle" });
  const name = PROVIDER_NAMES[provider.id] ?? provider.id;

  async function saveSecret() {
    if (!secret.trim()) return;
    setSave({ kind: "saving" });
    try {
      // 后端会先验证再落盘：验证失败时不覆盖掉原本能用的那个凭据。
      const result = await api.setSecret(provider.id, provider.site, secret.trim());
      if (result.status === "ok") {
        setSave({ kind: "ok" });
        setSecret(""); // 立刻清空输入框，凭据不在界面上多停留一秒
        onChanged();
      } else {
        setSave({
          kind: "failed",
          messageKey: result.error?.message_key ?? "error.unexpected_response",
          actionKey: result.error?.action_key ?? "action.report_issue",
        });
      }
    } catch (e) {
      setSave({ kind: "failed", messageKey: String(e), actionKey: "action.report_issue" });
    }
  }

  return (
    <section className="provider-config">
      <div className="head">
        <label>
          <input
            type="checkbox"
            checked={provider.enabled}
            onChange={async (e) => {
              await api.setProvider(provider.id, e.target.checked, provider.site);
              onChanged();
            }}
          />
          <span className="badge">{name.slice(0, 1)}</span>
          {name}
        </label>

        <label className="primary">
          <input
            type="radio"
            name="primary"
            checked={isPrimary}
            disabled={!provider.enabled}
            onChange={async () => {
              await api.setPrimary(provider.id);
              onChanged();
            }}
          />
          主厂商
        </label>
      </div>

      {NEEDS_SITE.has(provider.id) && (
        <div className="field">
          <span className="label">站点</span>
          <select
            value={provider.site}
            onChange={async (e) => {
              await api.setProvider(provider.id, provider.enabled, e.target.value);
              onChanged();
            }}
          >
            <option value="cn">国内站 open.bigmodel.cn</option>
            <option value="global">国际站 api.z.ai</option>
          </select>
          <span className="hint">两站点的 Key 不通用</span>
        </div>
      )}

      <div className="field">
        <span className="label">API Key</span>
        <input
          type="password"
          value={secret}
          placeholder={provider.has_secret ? "已配置（输入新值可覆盖）" : "尚未配置"}
          onChange={(e) => setSecret(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && saveSecret()}
        />
        <button onClick={saveSecret} disabled={!secret.trim() || save.kind === "saving"}>
          {save.kind === "saving" ? "验证中…" : "保存"}
        </button>
        {provider.has_secret && (
          <button
            className="danger"
            onClick={async () => {
              await api.deleteSecret(provider.id, provider.site);
              setSave({ kind: "idle" });
              onChanged();
            }}
          >
            删除
          </button>
        )}
      </div>

      {/* 保存结果当场显示。失败时给出下一步，不只是说「失败了」。 */}
      {save.kind === "ok" && <p className="result ok">✓ 凭据可用，已保存</p>}
      {save.kind === "failed" && (
        <p className="result failed">
          ✗ {t(save.messageKey)}
          <br />
          <span className="sub">→ {t(save.actionKey)}</span>
        </p>
      )}
    </section>
  );
}

function General({
  config,
  intervalDraft,
  onIntervalDraftChanged,
  onChanged,
}: {
  config: ConfigView;
  intervalDraft: string;
  onIntervalDraftChanged: (value: string) => void;
  onChanged: () => void;
}) {
  const [copied, setCopied] = useState(false);
  // 显示系统的实际状态，不是配置里的意图——用户可能在任务管理器里禁用过。
  const [autostart, setAutostart] = useState<boolean | null>(null);

  useEffect(() => {
    api.getAutostart().then(setAutostart);
  }, []);

  return (
    <div className="general">
      <div className="field">
        <span className="label">刷新间隔</span>
        <input
          type="number"
          min={5}
          max={1440}
          value={intervalDraft}
          onChange={(e) => onIntervalDraftChanged(e.target.value)}
        />
        <span className="hint">分钟（5–1440，各厂商另有最小间隔保护）</span>
      </div>

      <div className="field">
        <span className="label">托盘图标</span>
        <select
          value={config.tray_display}
          onChange={async (e) => {
            await api.setTrayDisplay(e.target.value as TrayDisplay);
            onChanged();
          }}
        >
          <option value="app_icon">软件图标（默认）</option>
          <option value="percent">显示百分比数字</option>
          <option value="status_only">只显示状态，不显示数字</option>
        </select>
        <span className="hint">
          关掉数字后，刷新失败和取不到数据仍然会在图标上标出来
        </span>
      </div>

      <div className="field">
        <span className="label">任务栏样式</span>
        <select
          value={config.taskbar_style}
          onChange={async (e) => {
            await api.setTaskbarStyle(e.target.value as TaskbarStyle);
            onChanged();
          }}
        >
          <option value="bars">横向血条</option>
          <option value="rings">双层圆环</option>
        </select>
        <span className="hint">切换后立即更新固定在任务栏上的额度显示</span>
      </div>

      <div className="field">
        <span className="label">悬浮信息</span>
        <label>
          <input
            type="checkbox"
            checked={config.merge_tooltips}
            onChange={async (e) => {
              await api.setMergeTooltips(e.target.checked);
              onChanged();
            }}
          />
          合并厂商悬浮信息
        </label>
        <span className="hint">开启后，停在任意厂商区域都会显示全部已启用厂商</span>
      </div>

      <div className="field">
        <span className="label">额度标签</span>
        <label>
          <input
            type="checkbox"
            checked={config.show_reset_countdown}
            onChange={async (e) => {
              await api.setShowResetCountdown(e.target.checked);
              onChanged();
            }}
          />
          额度标签显示刷新倒计时
        </label>
        <span className="hint">开启后，5h/7d 标签变为距额度刷新的剩余时间</span>
      </div>

      <div className="field">
        <span className="label">DeepSeek</span>
        <label>
          <input
            type="checkbox"
            checked={config.today_spend}
            onChange={async (e) => {
              await api.setTodaySpend(e.target.checked);
              onChanged();
            }}
          />
          DeepSeek 显示今日消耗
        </label>
        <span className="hint">按余额差分本地累计，跨天自动清零</span>
      </div>

      <div className="field">
        <span className="label">窗口位置</span>
        <label>
          <input
            type="checkbox"
            checked={config.taskbar_on_left}
            onChange={async (e) => {
              await api.setTaskbarOnLeft(e.target.checked);
              onChanged();
            }}
          />
          任务栏窗口显示在左侧
        </label>
        <span className="hint">开启后显示在任务栏左侧，关闭时停靠在托盘区旁边</span>
      </div>

      <div className="field">
        <span className="label">开机启动</span>
        <label>
          <input
            type="checkbox"
            checked={autostart ?? false}
            disabled={autostart === null}
            onChange={async (e) => {
              const want = e.target.checked;
              try {
                await api.setAutostart(want);
              } finally {
                // 无论成败都重新读系统状态：设置失败时界面不该显示成功了。
                setAutostart(await api.getAutostart());
                onChanged();
              }
            }}
          />
          随系统启动
        </label>
      </div>

      <div className="field">
        <span className="label">代理</span>
        <span className="value">
          {config.proxy_mode === "environment"
            ? "使用系统 / 环境变量代理"
            : config.proxy_mode === "manual"
              ? "手工配置"
              : "不使用"}
        </span>
      </div>

      <div className="field">
        <button
          onClick={async () => {
            const text = await api.exportDiagnostics();
            await navigator.clipboard.writeText(text);
            setCopied(true);
            setTimeout(() => setCopied(false), 2000);
          }}
        >
          {copied ? "已复制" : "复制诊断信息"}
        </button>
        <span className="hint">已自动脱敏，可直接粘贴到 issue</span>
      </div>
    </div>
  );
}
