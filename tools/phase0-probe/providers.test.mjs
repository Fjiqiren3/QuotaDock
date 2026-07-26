/**
 * 错误分类器与窗口分析的契约测试。
 *
 * 直接消费 fixtures/ 里的样本，把 fixture 变成可执行的契约。
 * 这是 PROJECT_PLAN.md §14.1「错误分类器测试」与「非 JSON 响应测试」的 Node 版实现；
 * 阶段 B 的 Rust 适配器应当逐条对应地重写这些断言。
 *
 * 运行：node --test tools/phase0-probe/providers.test.mjs
 *
 * 注意：这些测试也覆盖了**成功路径**。成功路径在真实网络上从未被执行过
 * （没有凭据），所以先用 fixture 把解析与分析逻辑验证到位，
 * 免得阶段 0 实测那十分钟浪费在低级错误上。
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  classifyDeepSeek,
  classifyZhipu,
  classifyKimi,
  describeZhipuLimits,
  zhipuWindowSeconds,
  ZHIPU_UNIT_UNCONFIRMED,
  describeKimiWindows,
  kimiUsed,
  humanWindow,
} from './providers.mjs';

const FIXTURES = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'fixtures');

/** 按 http.mjs 的返回形态构造一个响应对象。 */
function resFrom(provider, file, status) {
  const text = readFileSync(join(FIXTURES, provider, file), 'utf8');
  let json;
  let parseError;
  try {
    json = JSON.parse(text);
  } catch (e) {
    parseError = e.message;
  }
  return { ok: status >= 200 && status < 300, status, text, json, parseError, timeMs: 1 };
}

// ---------------------------------------------------------------------------
// 错误态：全部来自实测 fixture
// ---------------------------------------------------------------------------

test('DeepSeek 无效凭据 → auth-error', () => {
  const c = classifyDeepSeek(resFrom('deepseek', 'error-invalid-key.json', 401));
  assert.equal(c.kind, 'auth-error');
  assert.equal(c.detail, 'authentication_error');
});

test('DeepSeek 缺 Authorization 头返回纯文本 → 仍是 auth-error，不是 parse-error', () => {
  // §14.1 明确要求：不得把它归为「接口结构变化」。
  const res = resFrom('deepseek', 'error-missing-auth.txt', 401);
  assert.ok(res.parseError, '前提：这份 fixture 确实不是合法 JSON');

  const c = classifyDeepSeek(res);
  assert.equal(c.kind, 'auth-error', '状态码必须优先于响应体解析结果');
  assert.equal(c.bodyWasJson, false, '同时要如实记录响应体不是 JSON');
});

test('智谱无效凭据：HTTP 200 但必须分类为 auth-error', () => {
  // 这条测试的存在意义就是防止有人把判断写回 HTTP 状态码。
  for (const site of ['cn', 'global']) {
    const res = resFrom('zhipu', `error-invalid-key-${site}.json`, 200);
    assert.equal(res.status, 200, `${site}：前提是状态码为 200`);
    assert.equal(res.ok, true, `${site}：前提是 HTTP 层认为“成功”`);

    const c = classifyZhipu(res);
    assert.equal(c.kind, 'auth-error', `${site}：HTTP 200 不得被当作成功`);
    assert.equal(c.code, 401, `${site}：真实错误码在 body.code`);
  }
});

test('智谱缺 Authorization 头：HTTP 200 → missing-credential，与凭据无效可区分', () => {
  for (const site of ['cn', 'global']) {
    const c = classifyZhipu(resFrom('zhipu', `error-missing-auth-${site}.json`, 200));
    assert.equal(c.kind, 'missing-credential', `${site}`);
    assert.equal(c.code, 1001, `${site}：1001 与 401 必须区分，用户要看到不同的建议操作`);
  }
});

test('智谱两个站点的 msg 文案不同，因此不得解析 msg 判断语义', () => {
  const cn = resFrom('zhipu', 'error-invalid-key-cn.json', 200).json;
  const global = resFrom('zhipu', 'error-invalid-key-global.json', 200).json;
  assert.equal(cn.code, global.code, '两站点的 code 相同');
  assert.notEqual(cn.msg, global.msg, '两站点的 msg 不同（本地化），只能依据 code');
});

test('Kimi 的两种错误体形态都被分类为 auth-error', () => {
  const invalid = classifyKimi(resFrom('kimi', 'error-invalid-token.json', 401));
  assert.equal(invalid.kind, 'auth-error');
  assert.equal(invalid.bodyCodeType, 'string', 'Kimi 的 code 是字符串');

  const missing = classifyKimi(resFrom('kimi', 'error-missing-auth.json', 401));
  assert.equal(missing.kind, 'auth-error');
  assert.equal(missing.detail, 'invalid_authentication_error');
});

test('Kimi 与智谱的 code 类型不同，不能共用同一个错误结构', () => {
  const kimi = resFrom('kimi', 'error-invalid-token.json', 401).json;
  const zhipu = resFrom('zhipu', 'error-invalid-key-cn.json', 200).json;
  assert.equal(typeof kimi.code, 'string');
  assert.equal(typeof zhipu.code, 'number');
});

// ---------------------------------------------------------------------------
// 成功路径：真实网络上尚未执行过，先用 fixture 验证解析逻辑
// ---------------------------------------------------------------------------

test('DeepSeek 成功响应 → success，且金额保持字符串类型', () => {
  const res = resFrom('deepseek', 'success.json', 200);
  const c = classifyDeepSeek(res);
  assert.equal(c.kind, 'success');
  assert.equal(c.detail, 'balance_infos 1 项');

  const info = res.json.balance_infos[0];
  for (const k of ['total_balance', 'granted_balance', 'topped_up_balance']) {
    assert.equal(typeof info[k], 'string', `${k} 必须是字符串，不得按浮点解析`);
  }
});

test('DeepSeek 缺字段 → 不得报成功后静默补 0', () => {
  const res = resFrom('deepseek', 'missing-fields.json', 200);
  const c = classifyDeepSeek(res);
  // 顶层结构完整，所以分类器判成功是对的；缺字段的检测责任在解析层。
  assert.equal(c.kind, 'success', '顶层结构完整时分类器判成功');
  const info = res.json.balance_infos[0];
  assert.equal(info.granted_balance, undefined, '前提：这份 fixture 确实缺字段');
  assert.equal(
    info.topped_up_balance,
    undefined,
    '解析层必须把缺失表达为 None，不得代入 0——见 §4.4',
  );
});

test('Kimi 成功响应 → success，且 5 小时窗口能被正确解出', () => {
  const res = resFrom('kimi', 'success.json', 200);
  const c = classifyKimi(res);
  assert.equal(c.kind, 'success');

  const windows = describeKimiWindows(res.json);
  assert.equal(windows.length, 2, '顶层 usage + limits[0]');

  assert.equal(windows[0].source, 'usage（顶层）');
  assert.match(windows[0].declaredWindow, /7 天/, '顶层 usage 对应长窗口（现有插件确认）');

  assert.equal(windows[1].source, 'limits[0]');
  assert.match(windows[1].declaredWindow, /5 小时/, '300 分钟必须换算成 5 小时');
  assert.equal(windows[1].limitType, 'string', 'Kimi 的 limit 是字符串型数字');
  assert.equal(windows[1].resetKey, 'resetTime', '实测响应用的是 resetTime 写法');
  assert.equal(windows[1].usedResolved, 250, 'detail 只给 remaining，used = 1000 - 750');
  // 顶层 usage 三个字段都给了，used 应直接采用而非推导。
  assert.equal(res.json.usage.used, '250', '实测：顶层 usage 直接提供 used');
  assert.equal(windows[0].usedResolved, 250);
});

test('Kimi 声明自身鉴权方式为 API Key —— 说法 B 的自证', () => {
  // 接口在成功响应里自报 authentication.method，这是凭据类型最硬的证据。
  const json = resFrom('kimi', 'success.json', 200).json;
  assert.equal(json.authentication.method, 'METHOD_API_KEY',
    '接口自报鉴权方式为 API Key，无需 OAuth 刷新流程');
  assert.equal(json.authentication.scope, 'FEATURE_CODING');
});

test('Kimi 缺字段 → used 必须解出 null，绝不补 0', () => {
  // 现有 AIQuotaMonitor 的 ToQuotaRow() 在此处填 0，导致缺字段被渲染成 0%。
  // 这条测试就是防止 QuotaDock 重蹈覆辙——见 PROJECT_PLAN.md §4.4。
  const res = resFrom('kimi', 'missing-fields.json', 200);
  assert.equal(classifyKimi(res).kind, 'success', '顶层结构完整');

  const windows = describeKimiWindows(res.json);
  assert.equal(windows[0].remainingType, 'undefined', '前提：usage 缺 remaining');
  assert.equal(windows[0].usedResolved, null, 'limit 有而 remaining 无 → 无从推导，必须是 null');
  assert.notEqual(windows[0].usedResolved, 0, '填 0 会与「确实没用额度」无法区分');
  assert.equal(windows[1].usedResolved, null);
});

test('Kimi 的 used 由 limit - remaining 推导，且接受字符串型数字', () => {
  assert.equal(kimiUsed({ limit: '100', remaining: '74' }), 26, '字符串型数字必须能算');
  assert.equal(kimiUsed({ limit: 100, remaining: 74 }), 26);
  assert.equal(kimiUsed({ used: '30', limit: '100' }), 30, 'used 直接给出时优先采用');
  assert.equal(kimiUsed({ limit: '100' }), null, '只有 limit 无法推导');
  assert.equal(kimiUsed({ remaining: '74' }), null, '只有 remaining 无法推导');
  assert.equal(kimiUsed({}), null);
  assert.equal(kimiUsed(undefined), null);
  assert.equal(kimiUsed({ limit: 'abc', remaining: '74' }), null, '非数字字符串不得当成 0');
});

test('Kimi 顶层 usage 是 7 天窗口，短窗口靠时长匹配而非下标', () => {
  const windows = describeKimiWindows(resFrom('kimi', 'success.json', 200).json);
  assert.match(windows[0].declaredWindow, /7 天/, '顶层 usage 对应长窗口');
  assert.equal(windows[1].isFiveHourWindow, true, 'limits 中 5 小时那条被时长匹配识别');
});

test('Kimi 短窗口识别不依赖数组顺序', () => {
  // limits 的顺序与条目数都没有保证，把 5 小时那条放在后面也必须能认出来。
  const shuffled = {
    limits: [
      { window: { duration: 7, timeUnit: 'TIME_UNIT_DAY' }, detail: { limit: '100', remaining: '50' } },
      { window: { duration: 300, timeUnit: 'TIME_UNIT_MINUTE' }, detail: { limit: '100', remaining: '90' } },
    ],
  };
  const windows = describeKimiWindows(shuffled);
  assert.equal(windows[1].isFiveHourWindow, false, 'limits[0] 是 7 天窗口');
  assert.equal(windows[2].isFiveHourWindow, true, 'limits[1] 才是 5 小时窗口');
});

test('Kimi 的 detail 缺失时回退到条目本身', () => {
  const flat = { limits: [{ window: { duration: 300, timeUnit: 'TIME_UNIT_MINUTE' }, limit: '100', remaining: '90' }] };
  const windows = describeKimiWindows(flat);
  assert.equal(windows[1].usedResolved, 10, 'detail 缺失时字段直接挂在条目上');
  assert.equal(windows[1].isFiveHourWindow, true);
});

test('Kimi 重置时间的字段名有四种写法，都要认', () => {
  for (const key of ['reset_at', 'resetAt', 'reset_time', 'resetTime']) {
    const json = { usage: { limit: '100', remaining: '74', [key]: '2026-01-15T08:00:00Z' } };
    assert.equal(describeKimiWindows(json)[0].resetKey, key, `${key} 必须被识别`);
  }
  const none = describeKimiWindows({ usage: { limit: '100', remaining: '74' } });
  assert.equal(none[0].resetKey, null, '四种都没有时如实返回 null');
});

test('DeepSeek 多币种：CNY 优先，否则取首项', () => {
  // 现有插件的选择策略。QuotaDock 应把它做成显式行为并在 UI 标明币种。
  const multi = {
    is_available: true,
    balance_infos: [
      { currency: 'USD', total_balance: '10.00' },
      { currency: 'CNY', total_balance: '20.00' },
    ],
  };
  const pick = (infos) => infos.find((i) => i.currency === 'CNY') ?? infos[0];
  assert.equal(pick(multi.balance_infos).currency, 'CNY');
  assert.equal(pick([{ currency: 'USD', total_balance: '10.00' }]).currency, 'USD', '无 CNY 时取首项');
});

test('智谱成功响应 → success', () => {
  const res = resFrom('zhipu', 'success-cn.json', 200);
  const c = classifyZhipu(res);
  assert.equal(c.kind, 'success');
  assert.equal(c.code, 200);
  assert.equal(c.detail, 'limits 3 项');
  assert.equal(res.json.data.level, 'lite', '套餐层级在 data.level，不是 planName');
});

test('智谱 limits 三个条目字段数各不相同，禁止按下标或统一形状假设', () => {
  // 实测：4 / 5 / 9 个字段。按下标取值或假设同构都会出错。
  const limits = describeZhipuLimits(resFrom('zhipu', 'success-cn.json', 200).json);
  const counts = limits.map((l) => l.fieldCount);
  assert.equal(new Set(counts).size, 3, `三个条目应有三种不同字段数，实为 ${counts}`);
});

test('智谱 5 小时窗口不带 nextResetTime —— 重置时间必须能表达为不可得', () => {
  // 这是实测发现的产品级约束：§5.1 承诺显示重置时间，但该窗口接口不提供。
  const limits = describeZhipuLimits(resFrom('zhipu', 'success-cn.json', 200).json);
  const short = limits.find((l) => l.unit === 3);
  const week = limits.find((l) => l.unit === 6);

  assert.equal(short.hasResetTime, false, '5 小时窗口没有 nextResetTime');
  assert.equal(short.resetTimeCarrier, '未提供');
  assert.equal(week.hasResetTime, true, '周窗口有 nextResetTime');
  assert.equal(week.resetTimeCarrier, 'epoch 毫秒');
});

test('智谱 unit=5 已观测但含义未确认 → 必须解出 null', () => {
  const limits = describeZhipuLimits(resFrom('zhipu', 'success-cn.json', 200).json);
  const timeLimit = limits.find((l) => l.type === 'TIME_LIMIT');
  assert.equal(timeLimit.unit, 5, '实测 TIME_LIMIT 使用 unit=5');
  assert.equal(timeLimit.unitConfirmed, false, '含义未确认');
  assert.equal(timeLimit.windowSeconds, null, '未确认的编码不得参与换算');
  assert.equal(timeLimit.declaredWindow, null);
  assert.ok(ZHIPU_UNIT_UNCONFIRMED[5], '缺口必须在代码里可见');
});

test('智谱 TIME_LIMIT 带原始计数与 usageDetails，TOKENS_LIMIT 只有百分比', () => {
  const json = resFrom('zhipu', 'success-cn.json', 200).json;
  const limits = describeZhipuLimits(json);
  const tokens = limits.filter((l) => l.type === 'TOKENS_LIMIT');
  const time = limits.find((l) => l.type === 'TIME_LIMIT');

  for (const t of tokens) {
    assert.equal(t.valueCarrier.hasRawUsage, false, 'TOKENS_LIMIT 不给原始 token 数');
    assert.equal(t.valueCarrier.hasPercentage, true);
  }
  assert.equal(time.valueCarrier.hasRawUsage, true, 'TIME_LIMIT 给原始计数');

  const raw = json.data.limits.find((l) => l.type === 'TIME_LIMIT');
  assert.ok(Array.isArray(raw.usageDetails) && raw.usageDetails.length > 0);
  assert.ok(raw.usageDetails.every((d) => typeof d.modelCode === 'string'),
    'usageDetails 按 modelCode 分项（search-prime / web-reader / zread）');
});

test('智谱空 limits → empty-quota，禁止当成 0%', () => {
  const res = resFrom('zhipu', 'empty-limits-cn.json', 200);
  assert.equal(res.json.success, true, '前提：接口自称成功');
  const c = classifyZhipu(res);
  assert.equal(c.kind, 'empty-quota', 'success=true 且 limits 为空必须是配置不完整错误');
  assert.notEqual(c.kind, 'success');
});

test('智谱的两个 TOKENS_LIMIT 靠 unit + number 区分', () => {
  // 字段位置与 unit 编码来自现有 AIQuotaMonitor 插件的 UsageParser.cpp。
  const limits = describeZhipuLimits(resFrom('zhipu', 'success-cn.json', 200).json, 'cn');
  assert.equal(limits.length, 3);

  const tokenLimits = limits.filter((l) => l.type === 'TOKENS_LIMIT');
  assert.equal(tokenLimits.length, 2);

  const short = tokenLimits.find((l) => l.unit === 3);
  assert.ok(short, 'unit=3 的条目存在');
  assert.equal(short.number, 5);
  assert.equal(short.unitName, 'hour');
  assert.equal(short.windowSeconds, 5 * 3600);
  assert.equal(short.declaredWindow, '5 小时');

  const long = tokenLimits.find((l) => l.unit === 6);
  assert.ok(long, 'unit=6 的条目存在');
  assert.equal(long.number, 1);
  assert.equal(long.unitName, 'week');
  assert.equal(long.windowSeconds, 7 * 86400);
  assert.equal(long.declaredWindow, '7 天');
});

test('未知 unit 取值必须解出 null，不得折算成 0', () => {
  assert.equal(zhipuWindowSeconds(3, 5), 18000);
  assert.equal(zhipuWindowSeconds(6, 1), 604800);
  assert.equal(zhipuWindowSeconds(99, 1), null, '未观测过的 unit 编码不得瞎猜');
  assert.equal(zhipuWindowSeconds(undefined, undefined), null, '缺字段不得当成 0');
  assert.equal(zhipuWindowSeconds(3, 0), null, 'number 为 0 无意义');
});

test('TIME_LIMIT 条目解不出窗口，调用方必须能识别', () => {
  // 现有插件直接跳过 TIME_LIMIT，因此其 unit/number 取值无一手证据，
  // fixture 中刻意不填。解析器必须把这种情况表达为 null 而不是 0。
  const limits = describeZhipuLimits(resFrom('zhipu', 'success-cn.json', 200).json);
  const timeLimit = limits.find((l) => l.type === 'TIME_LIMIT');
  assert.ok(timeLimit);
  assert.equal(timeLimit.windowSeconds, null);
  assert.equal(timeLimit.declaredWindow, null, '解不出就是 null，不是 0 小时');
});

test('data 缺失时回退到根对象', () => {
  // 现有插件有这条回退逻辑，说明实际响应可能没有 data 包装。
  const flat = { limits: [{ type: 'TOKENS_LIMIT', unit: 3, number: 5, percentage: 1 }] };
  const limits = describeZhipuLimits(flat);
  assert.equal(limits.length, 1);
  assert.equal(limits[0].declaredWindow, '5 小时');
});

test('智谱所有条目都给 percentage，这是唯一跨条目一致的额度载体', () => {
  // 原先断言「所有条目都不给原始数、重置时间都是 epoch 毫秒」——
  // 实测推翻了后两条，见上面两条更精确的测试。percentage 是唯一普遍成立的。
  const limits = describeZhipuLimits(resFrom('zhipu', 'success-cn.json', 200).json);
  assert.equal(limits.length, 3);
  for (const l of limits) {
    assert.equal(l.valueCarrier.hasPercentage, true, '每个条目都有 percentage');
  }
});

// ---------------------------------------------------------------------------
// 窗口换算
// ---------------------------------------------------------------------------

test('humanWindow 换算', () => {
  assert.match(humanWindow(300, 'TIME_UNIT_MINUTE'), /5 小时/);
  assert.match(humanWindow(7, 'TIME_UNIT_DAY'), /7 天/);
  assert.match(humanWindow(24, 'TIME_UNIT_HOUR'), /1 天/);
  assert.equal(humanWindow(undefined, 'TIME_UNIT_MINUTE'), '未声明', '缺时长不得假装知道');
  assert.match(humanWindow(5, 'TIME_UNIT_UNKNOWN'), /TIME_UNIT_UNKNOWN/, '未知单位要原样暴露');
});

// ---------------------------------------------------------------------------
// 传输层
// ---------------------------------------------------------------------------

test('三家都把传输失败与鉴权失败分开', () => {
  const dead = { ok: false, status: null, text: '', json: undefined, transportError: '连接失败' };
  for (const [name, fn] of [
    ['deepseek', classifyDeepSeek],
    ['zhipu', classifyZhipu],
    ['kimi', classifyKimi],
  ]) {
    const c = fn(dead);
    assert.equal(c.kind, 'transport-error', `${name}：网络问题不得报成鉴权问题`);
  }
});
