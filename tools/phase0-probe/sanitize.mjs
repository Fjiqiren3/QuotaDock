/**
 * 响应脱敏器。
 *
 * 目标：把真实接口响应转换成可以提交到版本库的 fixture。
 *
 * 保留（fixture 的价值所在）：
 *   - 全部字段名与嵌套结构
 *   - JSON 类型（"100" 与 100 的区别是解析器测试的关键，必须保住）
 *   - 枚举值、单位、窗口时长等描述套餐结构而非用户行为的字段
 *
 * 替换（按键名、值形态或显式 secret 列表命中）：
 *   - 凭据、token、签名、cookie
 *   - 账号标识：用户 ID、组织 ID、项目 ID、邮箱、手机号
 *   - 金额
 *   - 时间戳（真实重置时间会暴露用户的活跃时段）
 *   - 用量数值（默认替换，见 canonicalizeUsage）
 *
 * 最后一道防线是 scrubSecrets()：对序列化后的文本做字面量清除，
 * 即使某个凭据以我们没预料到的形式被接口回显，也不会残留。
 */

// ---------------------------------------------------------------------------
// 命中规则
// ---------------------------------------------------------------------------

/** 凭据类键名：值一律清除，不保留任何形态线索。 */
const CREDENTIAL_KEY = [
  /key$/i,
  /token/i,
  /secret/i,
  /passw|pwd/i,
  /^authorization$|^auth$/i,
  /cookie/i,
  /session/i,
  /signature|^sign$/i,
  /nonce/i,
  /refresh/i,
  /access/i,
];

/** 身份标识类键名：换成规范占位符，保留“这里是个 ID”的可读性。 */
const IDENTITY_KEY = [
  /e?mail/i,
  /phone|mobile/i,
  /^(uid|userid|user_id|openid|open_id)$/i,
  /^(account|account_id|accountid)$/i,
  /organi[sz]ation|^org(_?id)?$/i,
  /^project(_?id)?$/i,
  /tenant/i,
];

/** 两类合并，用于请求头脱敏等不需要区分的场合。 */
const SENSITIVE_KEY = [...CREDENTIAL_KEY, ...IDENTITY_KEY];

/** 值形态命中即视为敏感，无论键名叫什么。 */
const SENSITIVE_VALUE = [
  /^sk-[A-Za-z0-9_-]{6,}$/,                       // sk-xxx / sk-kimi-xxx
  /^ey[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+\./,       // JWT
  /^[A-Fa-f0-9]{32,}$/,                           // hex 摘要 / 无横线 uuid
  /^[A-Za-z0-9+/]{40,}={0,2}$/,                   // base64 块
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i, // uuid
  /^[^\s@]+@[^\s@]+\.[^\s@]+$/,                   // 邮箱
  /^\+?\d{10,15}$/,                               // 手机号
];

/** 金额：键名命中且值是数字或数字字符串。 */
const MONEY_KEY = /balance|amount|money|credit|fee|cost|price|charge/i;

/** 时间戳。 */
const TIME_KEY = /time$|_at$|date|expire|reset/i;

/**
 * 结构性字段：描述套餐本身而不是用户行为，必须原样保留，
 * 否则 fixture 会丢掉“5 小时窗口 = duration 300 + TIME_UNIT_MINUTE”这类关键事实。
 */
const STRUCTURAL_KEY = /^(type|unit|timeUnit|time_unit|duration|number|currency|level|planName|plan_name|code|scode|status|success|is_available|isAvailable)$/i;

/** 用量数值：真实值会暴露使用情况，默认换成规范值，但保住 JSON 类型。 */
const USAGE_KEY = /^(limit|remaining|used|usage|percentage|percent|current|currentValue|current_value|total|count|quota)$/i;

// ---------------------------------------------------------------------------
// 规范替换值
// ---------------------------------------------------------------------------

const CANON = {
  redacted: '<redacted>',
  id: 'id-0001',
  email: 'user@example.com',
  phone: '13800000000',
  isoTime: '2026-01-15T08:00:00Z',
  epochMs: 1768464000000,   // 2026-01-15T08:00:00Z
  epochSec: 1768464000,
  money: '123.45',
  moneyNum: 123.45,
  usageNum: 42,
  usageStr: '42',
};

/**
 * 用量字段的规范值。
 *
 * 按字段语义给不同的值，让 fixture 里的算术保持自洽：
 *   limit 1000 - remaining 750 = used 250，对应 percentage 25。
 * 全部换成同一个数会让 `used = limit - remaining` 退化成 0，
 * fixture 就测不出推导逻辑的对错了。
 */
function canonUsageValue(key) {
  switch (key.toLowerCase()) {
    case 'limit':
    case 'total':
    case 'quota':
      return 1000;
    case 'remaining':
      return 750;
    case 'used':
    case 'usage':
    case 'current':
    case 'currentvalue':
    case 'current_value':
      return 250;
    case 'percentage':
    case 'percent':
      return 25;
    case 'count':
      return 3;
    default:
      return CANON.usageNum;
  }
}

/**
 * 金额的规范值，按字段语义取不同的数，保住 fixture 内部的不变量：
 *   granted 23.46 + topped_up 100.00 = total 123.46
 * 全部取同一个数会让「总额 = 赠金 + 充值」不成立，
 * 解析器测试就查不出把三者搞混的 bug。
 */
function canonMoneyBase(key) {
  const k = String(key ?? '').toLowerCase();
  if (k.includes('granted')) return 23.456789;
  if (k.includes('topped') || k.includes('topup')) return 100;
  if (k.includes('total')) return 123.456789;
  return 123.456789;
}

/** 保住小数位数，让 "110.00" 这类固定两位小数的格式在 fixture 中依然可见。 */
function canonMoneyString(original, key) {
  const m = /^-?\d+(?:\.(\d+))?$/.exec(original);
  if (!m) return CANON.money;
  const decimals = m[1] ? m[1].length : 0;
  const base = canonMoneyBase(key);
  return decimals === 0 ? String(Math.round(base)) : base.toFixed(decimals);
}

/** 保住亚秒精度，让 ISO8601 的具体形态在 fixture 中依然可见。 */
function canonIsoString(original) {
  const m = /\.(\d+)/.exec(original);
  if (!m) return CANON.isoTime;
  return `2026-01-15T08:00:00.${'1'.padEnd(m[1].length, '0')}Z`;
}

function looksIso(v) {
  return typeof v === 'string' && /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(v);
}

function isNumericString(v) {
  return typeof v === 'string' && /^-?\d+(\.\d+)?$/.test(v);
}

function matchesAny(patterns, s) {
  return patterns.some((re) => re.test(s));
}

// ---------------------------------------------------------------------------
// 主体
// ---------------------------------------------------------------------------

/**
 * @param {unknown} value 待脱敏的值
 * @param {{canonicalizeUsage?: boolean}} [opts]
 *        canonicalizeUsage 为 false 时保留真实用量数值（仅在你确认不介意时使用）
 * @returns {unknown} 脱敏后的深拷贝
 */
export function sanitize(value, opts = {}) {
  const { canonicalizeUsage = true } = opts;
  return walk(value, null, canonicalizeUsage);
}

function walk(value, key, canonUsage) {
  if (Array.isArray(value)) {
    return value.map((v) => walk(v, key, canonUsage));
  }
  if (value && typeof value === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(value)) out[k] = walk(v, k, canonUsage);
    return out;
  }
  return scalar(value, key, canonUsage);
}

function scalar(value, key, canonUsage) {
  if (value === null || typeof value === 'boolean') return value;

  // 结构性字段优先于其它规则。TIME_UNIT_MINUTE 会被 /time$/ 之外的规则误伤，
  // duration=300 会被当成用量数字，都必须在这里拦下。
  if (key && STRUCTURAL_KEY.test(key)) return value;

  const isString = typeof value === 'string';

  // 1. 值形态命中：不管键名叫什么，长得像凭据就替换。
  if (isString && matchesAny(SENSITIVE_VALUE, value)) {
    if (/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value)) return CANON.email;
    if (/^\+?\d{10,15}$/.test(value)) return CANON.phone;
    return CANON.redacted;
  }

  // 2a. 凭据类键名：一律清除。
  if (key && matchesAny(CREDENTIAL_KEY, key)) return CANON.redacted;

  // 2b. 身份标识类键名：换成规范占位符。
  if (key && matchesAny(IDENTITY_KEY, key)) {
    if (/e?mail/i.test(key)) return CANON.email;
    if (/phone|mobile/i.test(key)) return CANON.phone;
    return typeof value === 'number' ? 10001 : CANON.id;
  }

  // 3. 金额。按语义取不同规范值，保住「总额 = 赠金 + 充值」。
  if (key && MONEY_KEY.test(key)) {
    if (isNumericString(value)) return canonMoneyString(value, key);
    if (typeof value === 'number') return Number(canonMoneyBase(key).toFixed(2));
  }

  // 4. 时间戳。保住原始载体形式：ISO 字符串 / epoch 毫秒 / epoch 秒。
  if (key && TIME_KEY.test(key)) {
    if (looksIso(value)) return canonIsoString(value);
    if (typeof value === 'number') {
      if (value >= 1e12) return CANON.epochMs;
      if (value >= 1e9) return CANON.epochSec;
    }
    if (isNumericString(value)) {
      const n = Number(value);
      if (n >= 1e12) return String(CANON.epochMs);
      if (n >= 1e9) return String(CANON.epochSec);
    }
  }

  // 5. 用量数值。按语义给不同规范值，保住 fixture 内部的算术自洽。
  if (canonUsage && key && USAGE_KEY.test(key)) {
    const canon = canonUsageValue(key);
    if (isNumericString(value)) return String(canon);
    if (typeof value === 'number') return canon;
  }

  // 6. 掩码回显。实测发现 DeepSeek 的 401 响应体形如
  //    "Your api key: ****-key is invalid"，即回显凭据末尾若干字符。
  //    保留错误文案（对 fixture 有价值），只清掉掩码后跟的真实片段。
  if (isString && /\*{3,}/.test(value)) {
    return value.replace(/\*{3,}[A-Za-z0-9_-]*/g, '****');
  }

  // 7. 兜底：过长的自由文本可能夹带标识信息。
  if (isString && value.length > 200) return CANON.redacted;

  return value;
}

/**
 * 最后一道防线：对序列化文本做字面量清除。
 *
 * 即使凭据以我们没有预料到的键名或形态被接口回显，也会在这里被清掉。
 * 同时清除 URL 编码与去掉 "sk-" 前缀后的主体，覆盖常见的变形回显。
 *
 * @param {string} text 序列化后的 JSON 文本
 * @param {Array<string|undefined|null>} secrets 本次探测用到的全部凭据
 */
export function scrubSecrets(text, secrets) {
  let out = text;
  for (const raw of secrets) {
    if (typeof raw !== 'string') continue;
    const s = raw.trim();
    // 太短的字符串做全局替换会误伤正常内容。
    if (s.length < 8) continue;

    for (const variant of secretVariants(s)) {
      if (variant.length < 8) continue;
      out = out.split(variant).join(CANON.redacted);
    }
  }
  return out;
}

function secretVariants(s) {
  const v = new Set([s, encodeURIComponent(s), s.replace(/^sk-(kimi-)?/, '')]);
  // 部分接口只回显后半段，例如 sk-****abcd。
  if (s.length >= 16) v.add(s.slice(-12));
  return [...v];
}

/**
 * 生成可提交的 fixture 文本：结构脱敏 + 字面量清除。
 *
 * @param {unknown} body 解析后的响应体
 * @param {{secrets: Array<string|undefined|null>, canonicalizeUsage?: boolean}} opts
 * @returns {string} 可直接写入 fixtures/ 的 JSON 文本
 */
export function toFixture(body, opts) {
  const cleaned = sanitize(body, opts);
  return scrubSecrets(JSON.stringify(cleaned, null, 2), opts.secrets ?? []);
}

/**
 * 纯文本响应的脱敏。
 *
 * 部分接口在某些错误下返回非 JSON 文本（实测：DeepSeek 缺 Authorization 头时
 * 返回纯文本）。这类响应同样需要 fixture——适配器不得因为响应不是 JSON 就崩溃。
 *
 * @param {string} text 原始响应文本
 * @param {Array<string|undefined|null>} secrets
 */
export function sanitizeText(text, secrets = []) {
  let out = scrubSecrets(String(text), secrets);
  out = out.replace(/\*{3,}[A-Za-z0-9_-]*/g, '****');
  out = out.replace(/[^\s@]+@[^\s@]+\.[^\s@]+/g, CANON.email);
  out = out.replace(/\b\+?\d{10,15}\b/g, CANON.phone);
  return out;
}

/** 请求头脱敏，用于探测报告。Authorization 一律不保留原值。 */
export function sanitizeHeaders(headers) {
  const out = {};
  for (const [k, v] of Object.entries(headers ?? {})) {
    out[k] = matchesAny(SENSITIVE_KEY, k) ? CANON.redacted : v;
  }
  return out;
}

export const _internal = {
  CREDENTIAL_KEY,
  IDENTITY_KEY,
  SENSITIVE_KEY,
  SENSITIVE_VALUE,
  STRUCTURAL_KEY,
  CANON,
  canonMoneyString,
  canonIsoString,
};
