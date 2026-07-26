/**
 * 脱敏器测试。
 *
 * 这些测试是凭据防泄漏的自动化保证（PROJECT_PLAN.md §14.3）。
 * 任何修改 sanitize.mjs 的改动都必须让本文件保持全绿。
 *
 * 运行：node --test tools/phase0-probe/
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { sanitize, scrubSecrets, toFixture, sanitizeHeaders } from './sanitize.mjs';

/**
 * 测试用的假凭据。
 *
 * 必须匹配 sanitize.mjs 的形态检测正则，否则测不到检测规则；
 * 同时刻意写成人眼一望即知是占位符的样子，避免仓库秘密扫描（§14.3）误报。
 * 不要改成随机十六进制——那正是真实 key 的样子。
 */
const FAKE = {
  deepseek: 'sk-000000000000000000000EXAMPLE',
  kimi: 'sk-kimi-00000000000000000EXAMPLE',
  zhipu: '00000000EXAMPLE.00000000EXAMPLE',
  jwt: 'eyJ00000000000000EXAMPLE.eyJ00000000EXAMPLE.00000000EXAMPLE',
};

// ---------------------------------------------------------------------------
// 结构与类型保留
// ---------------------------------------------------------------------------

test('保留字段名与嵌套结构', () => {
  const input = { data: { limits: [{ type: 'TOKENS_LIMIT', usageDetails: [] }] } };
  const out = sanitize(input);
  assert.ok('data' in out);
  assert.ok('limits' in out.data);
  assert.ok(Array.isArray(out.data.limits));
  assert.ok('usageDetails' in out.data.limits[0]);
});

test('保留 JSON 类型：字符串数字不得变成数字，反之亦然', () => {
  const out = sanitize({ limit: '100', remaining: 74, percentage: 16 });
  assert.equal(typeof out.limit, 'string', 'Kimi 的 limit 是字符串，类型必须保住');
  assert.equal(typeof out.remaining, 'number');
  assert.equal(typeof out.percentage, 'number');
});

test('保留描述套餐结构的字段原值', () => {
  const input = {
    window: { duration: 300, timeUnit: 'TIME_UNIT_MINUTE' },
    type: 'TOKENS_LIMIT',
    currency: 'CNY',
    level: 'LEVEL_INTERMEDIATE',
    code: 200,
    success: true,
    is_available: true,
  };
  const out = sanitize(input);
  assert.equal(out.window.duration, 300, '300 分钟 = 5 小时窗口，是 fixture 的核心事实');
  assert.equal(out.window.timeUnit, 'TIME_UNIT_MINUTE');
  assert.equal(out.type, 'TOKENS_LIMIT');
  assert.equal(out.currency, 'CNY');
  assert.equal(out.level, 'LEVEL_INTERMEDIATE');
  assert.equal(out.code, 200);
  assert.equal(out.success, true);
  assert.equal(out.is_available, true);
});

test('保留金额的小数位数形态', () => {
  const out = sanitize({ total_balance: '110.00', granted_balance: '10.0', topped_up_balance: '100' });
  assert.match(out.total_balance, /^\d+\.\d{2}$/, '两位小数的字符串形态必须可见');
  assert.match(out.granted_balance, /^\d+\.\d{1}$/);
  assert.match(out.topped_up_balance, /^\d+$/);
  assert.notEqual(out.total_balance, '110.00', '真实金额必须被替换');
});

test('保留时间戳的载体形式：ISO 字符串 vs epoch 毫秒', () => {
  const out = sanitize({
    resetTime: '2026-02-11T17:32:50.757941Z',
    nextResetTime: 1753500000000,
    created_at: 1753500000,
  });
  assert.match(out.resetTime, /^\d{4}-\d{2}-\d{2}T[\d:]+\.\d{6}Z$/, 'ISO 且保住 6 位亚秒精度');
  assert.equal(typeof out.nextResetTime, 'number');
  assert.ok(out.nextResetTime >= 1e12, 'epoch 毫秒必须仍是毫秒量级');
  assert.ok(out.created_at >= 1e9 && out.created_at < 1e12, 'epoch 秒必须仍是秒量级');
  assert.notEqual(out.resetTime, '2026-02-11T17:32:50.757941Z', '真实重置时间会暴露活跃时段');
});

// ---------------------------------------------------------------------------
// 敏感值替换
// ---------------------------------------------------------------------------

test('按值形态命中凭据，与键名无关', () => {
  const out = sanitize({
    harmless_looking_field: FAKE.deepseek,
    another: FAKE.kimi,
    third: FAKE.jwt,
  });
  for (const v of Object.values(out)) {
    assert.equal(v, '<redacted>');
  }
});

test('凭据类键名一律清除', () => {
  const out = sanitize({
    api_key: 'placeholder-value-EXAMPLE',
    access_token: 'placeholder-value-EXAMPLE',
    refresh_token: 'placeholder-value-EXAMPLE',
    sessionId: 'placeholder-value-EXAMPLE',
    Authorization: 'placeholder-value-EXAMPLE',
  });
  for (const [k, v] of Object.entries(out)) {
    assert.equal(v, '<redacted>', `${k} 应被完全清除`);
  }
});

test('身份标识类键名换成规范占位符，不残留原值片段', () => {
  const out = sanitize({
    email: 'weijian@example.org',
    phone: '13912345678',
    user_id: 'u-999',
    organization: 'org-abc',
    project: 'proj-xyz',
    tenant_id: 'tenant-777',
  });
  assert.equal(out.email, 'user@example.com');
  assert.equal(out.phone, '13800000000');
  for (const k of ['user_id', 'organization', 'project', 'tenant_id']) {
    assert.equal(out[k], 'id-0001', `${k} 应为规范占位符`);
    assert.doesNotMatch(String(out[k]), /999|abc|xyz|777/, `${k} 残留了原值片段`);
  }
});

test('邮箱与手机号在任意键名下都被替换', () => {
  const out = sanitize({ contact: 'someone@company.cn', backup: '+8613912345678' });
  assert.equal(out.contact, 'user@example.com');
  assert.equal(out.backup, '13800000000');
});

test('掩码回显被清除，但错误文案保留', () => {
  // 实测的 DeepSeek 401 响应体形态：回显凭据末尾字符。
  const body = {
    error: {
      message: 'Authentication Fails, Your api key: ****-key is invalid',
      type: 'authentication_error',
      param: null,
      code: 'invalid_request_error',
    },
  };
  const out = sanitize(body);
  assert.equal(out.error.message, 'Authentication Fails, Your api key: **** is invalid');
  assert.ok(!out.error.message.includes('-key'), '掩码后的真实片段必须清除');
  assert.equal(out.error.type, 'authentication_error', '错误类型对 fixture 有价值，必须保留');
  assert.equal(out.error.param, null, 'null 必须保留');
});

test('超长自由文本被替换，避免夹带标识信息', () => {
  const out = sanitize({ note: 'x'.repeat(300) });
  assert.equal(out.note, '<redacted>');
});

test('数组内的标量按父键名判定', () => {
  const out = sanitize({ tokens: ['aaaaaaaaaaaa', 'bbbbbbbbbbbb'] });
  assert.deepEqual(out.tokens, ['<redacted>', '<redacted>'], 'token 数组的每一项都要清除');
});

// ---------------------------------------------------------------------------
// 字面量清除（最后一道防线）
// ---------------------------------------------------------------------------

test('scrubSecrets 清除被接口回显的凭据', () => {
  const text = JSON.stringify({ echoed: FAKE.deepseek, nested: { deep: FAKE.kimi } });
  const out = scrubSecrets(text, [FAKE.deepseek, FAKE.kimi]);
  assert.ok(!out.includes(FAKE.deepseek));
  assert.ok(!out.includes(FAKE.kimi));
});

test('scrubSecrets 清除去掉 sk- 前缀后的主体', () => {
  const body = FAKE.kimi.replace(/^sk-kimi-/, '');
  const out = scrubSecrets(JSON.stringify({ hint: body }), [FAKE.kimi]);
  assert.ok(!out.includes(body), '只回显主体的情况也必须被清除');
});

test('scrubSecrets 清除 URL 编码形式', () => {
  const encoded = encodeURIComponent(FAKE.zhipu);
  const out = scrubSecrets(JSON.stringify({ q: encoded }), [FAKE.zhipu]);
  assert.ok(!out.includes(encoded));
});

test('scrubSecrets 忽略过短的字符串，避免误伤正常内容', () => {
  const text = JSON.stringify({ currency: 'CNY', type: 'TOKENS_LIMIT' });
  const out = scrubSecrets(text, ['CNY', 'ab']);
  assert.ok(out.includes('CNY'), '短字符串不得触发全局替换');
});

test('scrubSecrets 容忍 undefined / null 凭据（未配置的厂商）', () => {
  const out = scrubSecrets('{"a":1}', [undefined, null, '']);
  assert.equal(out, '{"a":1}');
});

// ---------------------------------------------------------------------------
// 端到端：三家真实响应形状
// ---------------------------------------------------------------------------

test('DeepSeek 响应形状：结构留下，金额换掉，无凭据残留', () => {
  const body = {
    is_available: true,
    balance_infos: [
      { currency: 'CNY', total_balance: '110.00', granted_balance: '10.00', topped_up_balance: '100.00' },
    ],
  };
  const text = toFixture(body, { secrets: [FAKE.deepseek] });
  const out = JSON.parse(text);

  assert.equal(out.is_available, true);
  assert.equal(out.balance_infos[0].currency, 'CNY');
  assert.equal(typeof out.balance_infos[0].total_balance, 'string', '金额是字符串，这是解析器必须知道的事实');
  assert.match(out.balance_infos[0].total_balance, /^\d+\.\d{2}$/);
  assert.ok(!text.includes('110.00'));
});

test('Kimi 响应形状：窗口时长留下，用量与时间换掉', () => {
  const body = {
    usage: { limit: '100', remaining: '74', resetTime: '2026-02-11T17:32:50.757941Z' },
    limits: [
      {
        window: { duration: 300, timeUnit: 'TIME_UNIT_MINUTE' },
        detail: { limit: '100', remaining: '85', resetTime: '2026-02-07T12:32:50.757941Z' },
      },
    ],
    user: { membership: { level: 'LEVEL_INTERMEDIATE' } },
  };
  const text = toFixture(body, { secrets: [FAKE.kimi] });
  const out = JSON.parse(text);

  assert.equal(out.limits[0].window.duration, 300);
  assert.equal(out.limits[0].window.timeUnit, 'TIME_UNIT_MINUTE');
  assert.equal(out.user.membership.level, 'LEVEL_INTERMEDIATE');
  assert.equal(typeof out.usage.limit, 'string');
  assert.ok(!text.includes('74'), '真实剩余量不应残留');
  assert.ok(!text.includes('2026-02-11'), '真实重置时间不应残留');
});

test('智谱响应形状：type 与 nextResetTime 载体形式留下', () => {
  const body = {
    code: 200,
    success: true,
    data: {
      planName: 'GLM Coding Plan',
      limits: [
        { type: 'TOKENS_LIMIT', nextResetTime: 1753500000000, percentage: 16, usageDetails: [] },
        { type: 'TIME_LIMIT', nextResetTime: 1755000000000, percentage: 4, usageDetails: [] },
      ],
    },
  };
  const text = toFixture(body, { secrets: [FAKE.zhipu] });
  const out = JSON.parse(text);

  assert.equal(out.data.limits[0].type, 'TOKENS_LIMIT');
  assert.equal(out.data.limits[1].type, 'TIME_LIMIT');
  assert.equal(typeof out.data.limits[0].nextResetTime, 'number');
  assert.ok(out.data.limits[0].nextResetTime >= 1e12);
  assert.ok(!text.includes('1753500000000'), '真实重置时间戳不应残留');
});

// ---------------------------------------------------------------------------
// 请求头
// ---------------------------------------------------------------------------

test('sanitizeHeaders 永不保留 Authorization 原值', () => {
  const out = sanitizeHeaders({
    Authorization: `Bearer ${FAKE.deepseek}`,
    Accept: 'application/json',
    'Bigmodel-Organization': 'org-real-id',
  });
  assert.equal(out.Authorization, '<redacted>');
  assert.equal(out.Accept, 'application/json', '非敏感头应保留，便于排查');
  assert.equal(out['Bigmodel-Organization'], '<redacted>');
});
