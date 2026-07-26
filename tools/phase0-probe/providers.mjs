/**
 * 三家厂商的阶段 0 探测。
 *
 * 每个 check 都对应 PROJECT_PLAN.md §13「阶段 0」的一条退出标准。
 * 探测全程串行并节流，不并发、不重试 401/403、不重试 429（§10.3）。
 *
 * 结构上分两类 check：
 *
 *   成功路径      需要真实凭据。未配置则跳过，跳过不算失败。
 *   错误态路径    不需要凭据（用假 key 或干脆不带 Authorization）。
 *                 无条件运行——这些 fixture 是实测得来的，比手工构造可信得多。
 *
 * 关键教训（实测所得，已回写 PROJECT_PLAN.md §7.3）：
 * HTTP 状态码不足以判定成败。智谱的这个端点在任何错误下都返回 HTTP 200，
 * 真实错误码在响应体的 `code` 字段里。因此每家都需要自己的分类函数，
 * 不能共用一套「status >= 200 && < 300 即成功」的判断。
 */
import { get, pace } from './http.mjs';
import { envVar, fakeKey } from './env.mjs';
import { describeShape } from './shape.mjs';
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

const ACCEPT = { Accept: 'application/json' };

// ---------------------------------------------------------------------------
// 通用工具
// ---------------------------------------------------------------------------

/** 比对实际字段与预期字段，产出缺失/新增清单。 */
function diffFields(obj, expected) {
  const actual = obj && typeof obj === 'object' ? Object.keys(obj) : [];
  return {
    missing: expected.filter((k) => !actual.includes(k)),
    unexpected: actual.filter((k) => !expected.includes(k)),
  };
}

export function humanWindow(duration, unit) {
  if (typeof duration !== 'number') return '未声明';
  const per = { TIME_UNIT_MINUTE: 60, TIME_UNIT_HOUR: 3600, TIME_UNIT_DAY: 86400, TIME_UNIT_SECOND: 1 };
  const secs = per[unit] != null ? duration * per[unit] : null;
  if (secs == null) return `${duration} ${unit ?? '(单位未知)'}`;
  const h = secs / 3600;
  const label = h >= 24 ? `${(h / 24).toFixed(h % 24 === 0 ? 0 : 1)} 天` : `${h} 小时`;
  return `${duration} ${String(unit).replace('TIME_UNIT_', '').toLowerCase()} = ${label}`;
}

/**
 * 构造一条 check 记录。
 * body / rawText 由 runner 消费后剔除，不进最终报告。
 */
function record(o) {
  const cls = o.classification;
  return {
    label: o.label,
    question: o.question,
    url: o.url,
    authVariant: o.authVariant ?? null,
    httpStatus: o.res?.status ?? null,
    timeMs: o.res?.timeMs ?? null,
    // 由分类函数决定，不用 HTTP 状态码——智谱永远返回 200。
    kind: cls?.kind ?? (o.res?.ok ? 'success' : 'http-error'),
    apiCode: cls?.code ?? null,
    ok: (cls?.kind ?? (o.res?.ok ? 'success' : 'x')) === 'success',
    detail: cls?.detail,
    transportError: o.res?.transportError,
    parseError: o.res?.parseError,
    outcome: o.outcome,
    fixtureCase: o.fixtureCase,
    shape: o.res?.json !== undefined ? describeShape(o.res.json, { revealNumbers: true }) : [],
    body: o.res?.json,
    rawText: o.res?.text,
  };
}

/** 传输层失败（连不上、被拒绝），三家共通。 */
function transportIssue(res) {
  if (res.transportError) return { kind: 'transport-error', detail: res.transportError };
  return null;
}

/**
 * 响应体不可解析。
 *
 * 注意调用顺序：对于用 HTTP 状态码表达错误的厂商，**状态码判断必须先于本函数**。
 * DeepSeek 缺 Authorization 头时返回 HTTP 401 + 纯文本，若先判解析失败，
 * 就会把鉴权失败误报成「接口结构变化」，违反 PROJECT_PLAN.md §14.1。
 */
function bodyIssue(res) {
  if (res.parseError) return { kind: 'parse-error', detail: `响应不是合法 JSON：${res.parseError}` };
  if (res.json === undefined) return { kind: 'empty-body', detail: '响应体为空' };
  return null;
}

// ---------------------------------------------------------------------------
// DeepSeek —— 状态码语义正常
// ---------------------------------------------------------------------------

const DEEPSEEK_URL = 'https://api.deepseek.com/user/balance';

export function classifyDeepSeek(res) {
  const t = transportIssue(res);
  if (t) return t;

  // 状态码先于响应体：401 + 纯文本仍是鉴权失败，不是接口变化。
  if (res.status === 401 || res.status === 403) {
    return {
      kind: 'auth-error',
      code: res.status,
      detail: res.json?.error?.type ?? '鉴权失败（响应体非 JSON）',
      bodyWasJson: res.json !== undefined,
    };
  }
  if (res.status === 429) return { kind: 'rate-limited', code: 429, detail: '限流' };
  if (res.status >= 500) return { kind: 'server-error', code: res.status, detail: '厂商服务异常' };

  const b = bodyIssue(res);
  if (b) return b;

  if (!res.ok) return { kind: 'http-error', code: res.status, detail: res.json?.error?.message };
  if (!Array.isArray(res.json?.balance_infos)) {
    return { kind: 'unexpected-shape', code: res.status, detail: 'HTTP 200 但缺少 balance_infos 数组' };
  }
  return { kind: 'success', code: res.status, detail: `balance_infos ${res.json.balance_infos.length} 项` };
}

export async function probeDeepSeek() {
  const key = envVar('DEEPSEEK_API_KEY');
  const checks = [];
  const findings = {};

  if (key) {
    const res = await get({ url: DEEPSEEK_URL, headers: { Authorization: `Bearer ${key}`, ...ACCEPT } });
    const cls = classifyDeepSeek(res);
    checks.push(
      record({
        label: '余额查询',
        question: '官方文档接口是否如实可用',
        url: DEEPSEEK_URL,
        authVariant: 'Bearer',
        res,
        classification: cls,
        outcome: cls.kind === 'success' ? `成功，${cls.detail}` : `${cls.kind}：${cls.detail ?? ''}`,
        fixtureCase: cls.kind === 'success' ? 'success' : undefined,
      }),
    );

    if (cls.kind === 'success') {
      const infos = res.json.balance_infos;
      findings.topLevelFields = diffFields(res.json, ['is_available', 'balance_infos']);
      findings.balanceInfoFields = diffFields(infos[0], [
        'currency',
        'total_balance',
        'granted_balance',
        'topped_up_balance',
      ]);
      findings.currencies = infos.map((i) => i?.currency).filter(Boolean);
      findings.amountsAreStrings =
        infos.length > 0 &&
        infos.every((i) =>
          ['total_balance', 'granted_balance', 'topped_up_balance'].every((k) => typeof i?.[k] === 'string'),
        );
      findings._local = { balances: infos };
    }
  } else {
    findings.note = '未设置 DEEPSEEK_API_KEY，跳过成功路径';
  }

  // --- 无需凭据的错误态 ---
  await pace();
  const bad = await get({ url: DEEPSEEK_URL, headers: { Authorization: `Bearer ${fakeKey('sk')}`, ...ACCEPT } });
  const badCls = classifyDeepSeek(bad);
  checks.push(
    record({
      label: '无效凭据',
      question: '鉴权失败的状态码与响应体形态',
      url: DEEPSEEK_URL,
      authVariant: 'fake',
      res: bad,
      classification: badCls,
      outcome: `HTTP ${bad.status} / ${badCls.kind}`,
      fixtureCase: bad.status ? 'error-invalid-key' : undefined,
    }),
  );
  findings.unauthorizedHttpStatus = bad.status;
  findings.echoesCredentialTail = typeof bad.text === 'string' && /\*{3,}/.test(bad.text);

  await pace();
  const noAuth = await get({ url: DEEPSEEK_URL, headers: { ...ACCEPT } });
  checks.push(
    record({
      label: '不带 Authorization 头',
      question: '缺少凭据与凭据无效是否可区分',
      url: DEEPSEEK_URL,
      authVariant: 'none',
      res: noAuth,
      classification: classifyDeepSeek(noAuth),
      outcome: `HTTP ${noAuth.status}`,
      fixtureCase: noAuth.status ? 'error-missing-auth' : undefined,
    }),
  );

  const ok = checks.find((c) => c.label === '余额查询')?.ok;
  return {
    id: 'deepseek',
    name: 'DeepSeek',
    configured: !!key,
    checks,
    findings,
    conclusion: !key
      ? '仅完成错误态探测（未配置凭据）。状态码语义正常，401 走标准 HTTP 状态码。'
      : ok
        ? `可用。金额类型${findings.amountsAreStrings ? '确认为字符串（必须按十进制解析）' : '⚠ 与计划 §7.2 记载不一致'}。`
        : `⚠ 成功路径失败，见上方 check。`,
  };
}

// ---------------------------------------------------------------------------
// 智谱 / Z.ai —— 状态码永远 200，错误码在响应体
// ---------------------------------------------------------------------------

const ZHIPU_PATH = '/api/monitor/usage/quota/limit';
const ZHIPU_SITES = [
  { id: 'cn', label: '国内站 open.bigmodel.cn', host: 'https://open.bigmodel.cn', envName: 'ZHIPU_API_KEY' },
  { id: 'global', label: '国际站 api.z.ai', host: 'https://api.z.ai', envName: 'ZAI_API_KEY' },
];

/**
 * 智谱分类器。
 *
 * 实测结论：该端点在任何情况下都返回 HTTP 200，真实错误码在 body.code。
 *   code=200  + success=true   正常
 *   code=401                   令牌无效或过期
 *   code=1001                  未收到 Authorization 头
 * 因此 HTTP 状态码不能用于错误分类。
 */
export function classifyZhipu(res) {
  const t = transportIssue(res);
  if (t) return t;

  // 智谱与另外两家相反：状态码恒为 200，毫无信息量，因此响应体必须可解析。
  // 这里解析失败是真正的问题，不是需要让位给状态码的情况。
  const b = bodyIssue(res);
  if (b) return b;

  const j = res.json;
  if (!j || typeof j !== 'object') return { kind: 'unexpected-shape', detail: '响应体不是对象' };

  const code = j.code;
  if (code === 401) return { kind: 'auth-error', code, detail: j.msg };
  if (code === 1001) return { kind: 'missing-credential', code, detail: j.msg };

  if (code === 200 && j.success === true) {
    const limits = j?.data?.limits;
    if (!Array.isArray(limits)) {
      return { kind: 'unexpected-shape', code, detail: 'code=200 但缺少 data.limits 数组' };
    }
    if (limits.length === 0) {
      // §7.3 的空响应陷阱：必须映射为配置不完整，禁止显示 0%。
      return { kind: 'empty-quota', code, detail: 'code=200 且 success=true，但 limits 为空数组' };
    }
    return { kind: 'success', code, detail: `limits ${limits.length} 项` };
  }

  return { kind: 'api-error', code: code ?? null, detail: j.msg ?? '未知错误码' };
}

export async function probeZhipu() {
  const configured = ZHIPU_SITES.filter((s) => envVar(s.envName));
  const checks = [];
  const findings = {
    sites: {},
    authHeaderFormat: {},
    windows: [],
    httpStatusIsMeaningless: null,
    teamHeaders: { org: !!envVar('BIGMODEL_ORGANIZATION'), project: !!envVar('BIGMODEL_PROJECT') },
  };

  const org = envVar('BIGMODEL_ORGANIZATION');
  const project = envVar('BIGMODEL_PROJECT');

  // --- 成功路径：逐站点、逐 Authorization 写法 ---
  for (const site of configured) {
    const key = envVar(site.envName);
    const url = site.host + ZHIPU_PATH;
    const teamHeaders = {};
    if (org) teamHeaders['Bigmodel-Organization'] = org;
    if (project) teamHeaders['Bigmodel-Project'] = project;

    // 现有插件用裸 key（bearerPrefix=false），所以先试裸 key。
    // 两种写法都试：即使第一种成功也试第二种，才能给出「哪种可用」的完整结论，
    // 这会影响 401 时的用户提示文案。
    const worked = [];
    for (const v of [
      { name: 'raw', value: key },
      { name: 'Bearer', value: `Bearer ${key}` },
    ]) {
      await pace();
      const res = await get({ url, headers: { Authorization: v.value, ...ACCEPT, ...teamHeaders } });
      const cls = classifyZhipu(res);
      if (cls.kind === 'success') worked.push(v.name);
      checks.push(
        record({
          label: `${site.label} · Authorization: ${v.name}`,
          question: 'Authorization 头格式与站点可达性',
          url,
          authVariant: v.name,
          res,
          classification: cls,
          outcome:
            cls.kind === 'success'
              ? `成功，${cls.detail}`
              : cls.kind === 'empty-quota'
                ? `⚠ ${cls.detail}——正是 §7.3 的空响应陷阱`
                : `${cls.kind}（body.code=${cls.code ?? '无'}）：${cls.detail ?? ''}`,
          // 两种 Authorization 写法返回的结构完全一致（已实测），
          // 因此只留一份 fixture，避免同一响应存两遍造成维护分叉。
          fixtureCase:
            cls.kind === 'success'
              ? worked.length === 1
                ? `success-${site.id}`
                : undefined
              : cls.kind === 'empty-quota'
                ? `empty-limits-${site.id}`
                : undefined,
        }),
      );

      if (cls.kind === 'success') {
        analyzeZhipuWindows(findings, site, res.json);
      }
    }

    findings.authHeaderFormat[site.id] = worked.length ? worked : '两种写法均未通过鉴权';
    findings.sites[site.id] = { probed: true, workingAuthVariants: worked };

    // 空 limits 复现：故意省略 Bigmodel-Project，验证 §7.3。
    if (org && project) {
      await pace();
      const partial = await get({
        url,
        headers: { Authorization: `Bearer ${key}`, ...ACCEPT, 'Bigmodel-Organization': org },
      });
      const cls = classifyZhipu(partial);
      const reproduced = cls.kind === 'empty-quota';
      checks.push(
        record({
          label: `${site.label} · 故意缺 Bigmodel-Project`,
          question: '§7.3 空响应陷阱是否可复现（必须映射为配置不完整，不得显示 0%）',
          url,
          authVariant: 'Bearer',
          res: partial,
          classification: cls,
          outcome: reproduced
            ? '✅ 复现：code=200 且 limits 为空。适配器必须识别为配置不完整'
            : `未复现：${cls.kind}（body.code=${cls.code ?? '无'}）`,
          fixtureCase: reproduced ? `empty-limits-${site.id}` : undefined,
        }),
      );
      findings.emptyLimitsReproduced = reproduced;
    }
  }

  if (!configured.length) {
    findings.note = '未设置 ZHIPU_API_KEY / ZAI_API_KEY，跳过成功路径';
  }

  // --- 无需凭据的错误态：两个站点都探，确认行为一致 ---
  for (const site of ZHIPU_SITES) {
    const url = site.host + ZHIPU_PATH;

    await pace();
    const bad = await get({ url, headers: { Authorization: `Bearer ${fakeKey('sk')}`, ...ACCEPT } });
    const badCls = classifyZhipu(bad);
    checks.push(
      record({
        label: `${site.label} · 无效凭据`,
        question: '鉴权失败如何表达（HTTP 状态码 vs 响应体 code）',
        url,
        authVariant: 'fake',
        res: bad,
        classification: badCls,
        outcome: `HTTP ${bad.status} 但 body.code=${badCls.code ?? '无'} → ${badCls.kind}`,
        fixtureCase: bad.status ? `error-invalid-key-${site.id}` : undefined,
      }),
    );

    await pace();
    const noAuth = await get({ url, headers: { ...ACCEPT } });
    const noAuthCls = classifyZhipu(noAuth);
    checks.push(
      record({
        label: `${site.label} · 不带 Authorization 头`,
        question: '缺少凭据与凭据无效是否可区分',
        url,
        authVariant: 'none',
        res: noAuth,
        classification: noAuthCls,
        outcome: `HTTP ${noAuth.status} 但 body.code=${noAuthCls.code ?? '无'} → ${noAuthCls.kind}`,
        fixtureCase: noAuth.status ? `error-missing-auth-${site.id}` : undefined,
      }),
    );

    // 这是本次探测最重要的结论之一：状态码不可用于错误分类。
    if (bad.status === 200 || noAuth.status === 200) {
      findings.httpStatusIsMeaningless = true;
    }
    findings.sites[site.id] = {
      ...(findings.sites[site.id] ?? {}),
      reachable: bad.status !== null || noAuth.status !== null,
      errorProbeHttpStatuses: { invalidKey: bad.status, missingAuth: noAuth.status },
      errorProbeApiCodes: { invalidKey: badCls.code ?? null, missingAuth: noAuthCls.code ?? null },
    };
  }

  const anySuccess = checks.some((c) => c.ok);
  return {
    id: 'zhipu',
    name: '智谱 Coding Plan',
    configured: !!configured.length,
    checks,
    findings,
    conclusion: !configured.length
      ? `仅完成错误态探测（未配置凭据）。${findings.httpStatusIsMeaningless ? '⚠ 已确认该端点错误时仍返回 HTTP 200，错误码在 body.code。' : ''}`
      : anySuccess
        ? `可用。Authorization 可用写法：${JSON.stringify(findings.authHeaderFormat)}`
        : `⚠ 成功路径未通过鉴权：${JSON.stringify(findings.authHeaderFormat)}`,
  };
}

/**
 * 智谱的窗口单位编码。
 *
 * 3 与 6 由现有 AIQuotaMonitor 插件确认并经本项目实测复核；
 * 5 由实测新发现（TIME_LIMIT 条目使用，number=1）。
 *
 * 5 的确切含义尚未确认：该条目是月度 MCP/联网检索次数，故推测为「月」，
 * 但**推测不写进换算表**——未知编码一律解出 null，由调用方拒绝显示。
 */
const ZHIPU_UNIT = { 3: 'hour', 6: 'week' };

/** 已观测到但含义未确认的编码。列出来是为了让缺口可见，不是为了参与换算。 */
export const ZHIPU_UNIT_UNCONFIRMED = {
  5: '仅见于 TIME_LIMIT（月度 MCP/联网检索），疑似「月」，未确认',
};

/** 把 `unit` + `number` 换算成秒。无法判定时返回 null，绝不返回 0。 */
export function zhipuWindowSeconds(unit, number) {
  if (!Number.isInteger(unit) || !Number.isInteger(number) || number <= 0) return null;
  const per = { 3: 3600, 6: 604800 };
  return per[unit] != null ? per[unit] * number : null;
}

/**
 * 描述智谱返回的每个 limit 条目。纯函数，可对 fixture 直接测试。
 *
 * 窗口由条目上的 `unit` + `number` 两个整数字段决定，二者是 `type` 的同级字段：
 *   unit=3, number=5  → 5 小时窗口
 *   unit=6, number=1  → 1 周窗口
 * 未知的 unit 取值一律返回 null，不猜、不折算成 0。
 */
export function describeZhipuLimits(json, siteId = null) {
  // 实测实现里 data 可能缺失，此时回退到根对象。
  const container = json?.data && typeof json.data === 'object' ? json.data : json;
  const limits = container?.limits ?? [];
  return limits.map((l, i) => {
    const seconds = zhipuWindowSeconds(l?.unit, l?.number);
    return {
      site: siteId,
      index: i,
      type: l?.type ?? null,
      unit: l?.unit ?? null,
      unitName: ZHIPU_UNIT[l?.unit] ?? null,
      number: l?.number ?? null,
      windowSeconds: seconds,
      // 解不出窗口的条目必须显式为 null，调用方据此拒绝显示而不是显示 0%。
      declaredWindow:
        seconds == null
          ? null
          : seconds >= 86400
            ? `${seconds / 86400} 天`
            : `${seconds / 3600} 小时`,
      unitConfirmed: ZHIPU_UNIT[l?.unit] !== undefined,
      // 实测发现：5 小时窗口条目**不带 nextResetTime**，只有周窗口与
      // TIME_LIMIT 带。UI 必须能表达「重置时间不可得」，不得留空或编造。
      hasResetTime: l?.nextResetTime !== undefined,
      resetTimeCarrier:
        typeof l?.nextResetTime === 'number'
          ? l.nextResetTime >= 1e12
            ? 'epoch 毫秒'
            : 'epoch 秒'
          : typeof l?.nextResetTime === 'string'
            ? 'string'
            : '未提供',
      valueCarrier: {
        hasPercentage: l?.percentage !== undefined,
        hasRawUsage: l?.usage !== undefined || l?.currentValue !== undefined,
      },
      fieldCount: l && typeof l === 'object' ? Object.keys(l).length : 0,
    };
  });
}

/**
 * 描述 Kimi 返回的窗口。纯函数，可对 fixture 直接测试。
 *
 * 顶层 `usage` 不带窗口声明，因此它对应哪个周期只能靠与控制台比对确定。
 * 这里如实标注为未声明，不做推测。
 */
/** 重置时间的字段名不稳定，现有插件依次尝试这四种写法。 */
const KIMI_RESET_KEYS = ['reset_at', 'resetAt', 'reset_time', 'resetTime'];

function kimiResetKey(obj) {
  return KIMI_RESET_KEYS.find((k) => typeof obj?.[k] === 'string') ?? null;
}

/**
 * 计算已用额度。
 *
 * 接口可能直接给 `used`，也可能只给 `remaining`，后者按 limit - remaining 推导。
 * **两者都无法得出时返回 null，绝不返回 0** ——现有插件在此处填 0，
 * 导致「少给一个字段」被渲染成 0%，正是 PROJECT_PLAN.md §4.4 禁止的行为。
 */
export function kimiUsed(obj) {
  const num = (v) => {
    if (typeof v === 'number' && Number.isFinite(v)) return v;
    if (typeof v === 'string' && /^-?\d+$/.test(v)) return Number(v);
    return null;
  };
  const used = num(obj?.used);
  if (used !== null) return used;

  const limit = num(obj?.limit);
  const remaining = num(obj?.remaining);
  if (limit !== null && remaining !== null) return limit - remaining;

  return null;
}

export function describeKimiWindows(json) {
  return [
    {
      source: 'usage（顶层）',
      // 由现有插件确认：顶层 usage 对应长窗口（7 天）。
      declaredWindow: '7 天（由现有插件确认，接口本身不声明时长）',
      limitType: typeof json?.usage?.limit,
      remainingType: typeof json?.usage?.remaining,
      usedResolved: kimiUsed(json?.usage),
      resetKey: kimiResetKey(json?.usage),
    },
    ...(Array.isArray(json?.limits) ? json.limits : []).map((l, i) => {
      // detail 可能缺失，此时字段直接挂在条目上。
      const detail = l?.detail && typeof l.detail === 'object' ? l.detail : l;
      return {
        source: `limits[${i}]`,
        declaredWindow: humanWindow(l?.window?.duration, l?.window?.timeUnit),
        // 短窗口靠实际时长匹配，不靠数组下标——limits 的顺序与条目数都无保证。
        isFiveHourWindow: windowSeconds(l, detail) === 5 * 3600,
        limitType: typeof detail?.limit,
        remainingType: typeof detail?.remaining,
        usedResolved: kimiUsed(detail),
        resetKey: kimiResetKey(detail),
      };
    }),
  ];
}

/** 秒数换算，含 window 缺失时回退到条目与 detail 的层级。 */
function windowSeconds(item, detail) {
  const src = item?.window && typeof item.window === 'object' ? item.window : item;
  const duration = src?.duration ?? detail?.duration;
  if (!Number.isInteger(duration) || duration <= 0) return null;
  const unit = src?.timeUnit ?? item?.timeUnit ?? detail?.timeUnit ?? '';
  if (String(unit).includes('MINUTE')) return duration * 60;
  if (String(unit).includes('HOUR')) return duration * 3600;
  if (String(unit).includes('DAY')) return duration * 86400;
  return duration;
}

function analyzeZhipuWindows(findings, site, json) {
  findings.windows.push(...describeZhipuLimits(json, site.id));
  findings._local ??= {};
  findings._local[site.id] = { planName: json?.data?.planName, limits: json?.data?.limits ?? [] };
}

// ---------------------------------------------------------------------------
// Kimi Code —— 状态码正常，但同一端点有两种错误体形态
// ---------------------------------------------------------------------------

const KIMI_URL = 'https://api.kimi.com/coding/v1/usages';
const MOONSHOT_URL = 'https://api.moonshot.ai/v1/users/me/balance';

/**
 * Kimi 分类器。
 *
 * 实测发现同一端点有两种错误体形态：
 *   无效 token   {"code":"unauthenticated","details":[...]}        code 是字符串
 *   缺少头部     {"error":{"message":...,"type":...}}              OpenAI 风格
 * 注意 code 的类型与智谱不同（字符串 vs 数字），不能共用错误解析助手。
 */
export function classifyKimi(res) {
  const t = transportIssue(res);
  if (t) return t;

  const j = res.json;
  // 状态码先于响应体，理由同 DeepSeek。
  if (res.status === 401 || res.status === 403) {
    const detail = j?.error?.type ?? (typeof j?.code === 'string' ? j.code : null) ?? '鉴权失败';
    return { kind: 'auth-error', code: res.status, detail, bodyCodeType: typeof j?.code };
  }
  if (res.status === 429) return { kind: 'rate-limited', code: 429, detail: '限流' };
  if (res.status >= 500) return { kind: 'server-error', code: res.status, detail: '厂商服务异常' };

  const b = bodyIssue(res);
  if (b) return b;

  if (!res.ok) return { kind: 'http-error', code: res.status, detail: j?.error?.message ?? j?.code };
  if (!j?.usage && !Array.isArray(j?.limits)) {
    return { kind: 'unexpected-shape', code: res.status, detail: 'HTTP 200 但既无 usage 也无 limits' };
  }
  return { kind: 'success', code: res.status, detail: `limits ${Array.isArray(j.limits) ? j.limits.length : 0} 项` };
}

/** 从本机凭据文件里找 OAuth access token。文件结构未知，递归搜索候选键名。 */
function findAccessToken(path) {
  let json;
  try {
    json = JSON.parse(readFileSync(path, 'utf8'));
  } catch (e) {
    return { error: e.code === 'ENOENT' ? '文件不存在' : e.message };
  }
  const wanted = /^(access_?token|accessToken|token|id_?token)$/i;
  const stack = [{ v: json, p: '' }];
  const seen = new Set();
  while (stack.length) {
    const { v, p } = stack.pop();
    if (!v || typeof v !== 'object' || seen.has(v)) continue;
    seen.add(v);
    for (const [k, val] of Object.entries(v)) {
      const path2 = p ? `${p}.${k}` : k;
      if (typeof val === 'string' && wanted.test(k) && val.length >= 16) return { token: val, at: path2 };
      if (val && typeof val === 'object') stack.push({ v: val, p: path2 });
    }
  }
  return { error: '文件可读，但未找到 access token 字段' };
}

export async function probeKimi() {
  const apiKey = envVar('KIMI_CODE_API_KEY');
  const credPath = envVar('KIMI_CREDENTIALS_PATH') ?? join(homedir(), '.kimi', 'credentials', 'kimi-code.json');
  const moonshot = envVar('MOONSHOT_API_KEY');

  const checks = [];
  const findings = { credentialType: 'unknown', credentialsFile: credPath };
  let success = null;

  // --- 说法 B：静态 sk-kimi-* API Key ---
  if (apiKey) {
    const res = await get({ url: KIMI_URL, headers: { Authorization: `Bearer ${apiKey}`, ...ACCEPT } });
    const cls = classifyKimi(res);
    checks.push(
      record({
        label: '说法 B：sk-kimi-* API Key 作为 Bearer',
        question: '凭据类型是静态 API Key 还是 OAuth token（决定 quota-secrets 的形状）',
        url: KIMI_URL,
        authVariant: 'api-key',
        res,
        classification: cls,
        outcome:
          cls.kind === 'success'
            ? '✅ 成功——说法 B 成立，静态 Key 模型即可，无需刷新流程'
            : `${cls.kind}：${cls.detail ?? ''}`,
        fixtureCase: cls.kind === 'success' ? 'success' : undefined,
      }),
    );
    if (cls.kind === 'success') {
      success = res;
      findings.credentialType = 'B: 静态 API Key（sk-kimi-*）';
    }
  } else {
    findings.apiKeyNote = '未设置 KIMI_CODE_API_KEY，跳过说法 B';
  }

  // --- 说法 A：本机 OAuth access token ---
  if (!success) {
    const cred = findAccessToken(credPath);
    if (cred.token) {
      await pace();
      const res = await get({ url: KIMI_URL, headers: { Authorization: `Bearer ${cred.token}`, ...ACCEPT } });
      const cls = classifyKimi(res);
      checks.push(
        record({
          label: `说法 A：本机 OAuth access token（取自 ${cred.at}）`,
          question: '凭据类型是静态 API Key 还是 OAuth token',
          url: KIMI_URL,
          authVariant: 'oauth',
          res,
          classification: cls,
          outcome:
            cls.kind === 'success'
              ? '✅ 成功——说法 A 成立。quota-secrets 必须支持可过期凭据与刷新流程'
              : `${cls.kind}：${cls.detail ?? ''}`,
          fixtureCase: cls.kind === 'success' ? 'success' : undefined,
        }),
      );
      if (cls.kind === 'success') {
        success = res;
        findings.credentialType = 'A: OAuth access token（需要刷新流程）';
      }
    } else {
      findings.credentialsFileNote = cred.error;
    }
  }

  // --- 窗口语义 ---
  if (success?.json) {
    const j = success.json;
    findings.windows = describeKimiWindows(j);
    findings.membershipLevel = j?.user?.membership?.level ?? null;
    findings._local = { usage: j?.usage, limits: j?.limits };
  }

  // --- 无需凭据的错误态 ---
  await pace();
  const bad = await get({ url: KIMI_URL, headers: { Authorization: `Bearer ${fakeKey('sk-kimi')}`, ...ACCEPT } });
  const badCls = classifyKimi(bad);
  checks.push(
    record({
      label: '无效凭据',
      question: '鉴权失败的状态码与响应体形态',
      url: KIMI_URL,
      authVariant: 'fake',
      res: bad,
      classification: badCls,
      outcome: `HTTP ${bad.status} / ${badCls.kind}，body.code 类型 = ${badCls.bodyCodeType ?? '无'}`,
      fixtureCase: bad.status ? 'error-invalid-token' : undefined,
    }),
  );
  findings.invalidTokenBodyCodeType = badCls.bodyCodeType ?? null;

  await pace();
  const noAuth = await get({ url: KIMI_URL, headers: { ...ACCEPT } });
  const noAuthCls = classifyKimi(noAuth);
  checks.push(
    record({
      label: '不带 Authorization 头',
      question: '缺少凭据与凭据无效是否可区分（实测两者响应体形态不同）',
      url: KIMI_URL,
      authVariant: 'none',
      res: noAuth,
      classification: noAuthCls,
      outcome: `HTTP ${noAuth.status} / ${noAuthCls.kind}`,
      fixtureCase: noAuth.status ? 'error-missing-auth' : undefined,
    }),
  );
  findings.twoErrorBodyShapes =
    bad.json !== undefined && noAuth.json !== undefined && JSON.stringify(Object.keys(bad.json)) !== JSON.stringify(Object.keys(noAuth.json));

  // --- Moonshot 开放平台余额：确认与套餐额度是两回事 ---
  if (moonshot) {
    await pace();
    const res = await get({ url: MOONSHOT_URL, headers: { Authorization: `Bearer ${moonshot}`, ...ACCEPT } });
    checks.push(
      record({
        label: 'Moonshot 开放平台 API 余额（对照项）',
        question: '确认 API 余额与 Kimi Code 套餐额度是两套独立数据',
        url: MOONSHOT_URL,
        authVariant: 'Bearer',
        res,
        classification: res.ok ? { kind: 'success', code: res.status } : { kind: 'http-error', code: res.status },
        outcome: res.ok ? '成功。字段与 /coding/v1/usages 无重叠即可确认两者独立' : `HTTP ${res.status ?? '无响应'}`,
        fixtureCase: res.ok ? 'moonshot-balance' : undefined,
      }),
    );
    findings.moonshotSeparate = res.ok ? '已取得，字段结构见结构描述' : '未取得';
  }

  const triedRealCredential = !!apiKey || !!findings.credentialsFileNote === false;
  return {
    id: 'kimi',
    name: 'Kimi Code',
    configured: !!apiKey || findings.credentialType !== 'unknown',
    checks,
    findings,
    conclusion:
      findings.credentialType !== 'unknown'
        ? `凭据类型 = ${findings.credentialType}`
        : triedRealCredential
          ? '⚠ 两种凭据方式均未成功。这是阶段 0 的阻塞项，quota-secrets 无法定稿。'
          : '仅完成错误态探测（未配置凭据，且本机无 kimi OAuth 凭据文件）。状态码语义正常。',
  };
}

export const PROBES = [probeDeepSeek, probeZhipu, probeKimi];
