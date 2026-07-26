#!/usr/bin/env node
/**
 * 接口金丝雀测试（PROJECT_PLAN.md §14.2）。
 *
 * fixture 会随时间与现实脱节，对未公开接口尤其如此。本工具用真实凭据请求
 * 真实接口，把响应**结构**与已提交的 fixture 结构比对，检出漂移。
 *
 *   node canary.mjs            比对，有漂移则退出码 1
 *   node canary.mjs --update   比对并用最新响应刷新 fixture
 *
 * 为什么这道防线对本项目特别必要：
 *
 *   - Kimi 的 /coding/v1/usages 是未公开接口，无版本承诺，随时可能变。
 *   - 智谱的端点**错误时仍返回 HTTP 200**，接口漂移不会触发任何网络层告警，
 *     只会表现为额度显示异常。没有金丝雀就只能等用户报障。
 *
 * 输出纪律：只报字段路径与 JSON 类型，**不报字段值**。
 * 因此输出可以直接贴进 issue，不含账号数据。
 */
import { readFileSync, existsSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadEnv, envVar } from './env.mjs';
import { get, pace, proxyInfo } from './http.mjs';
import { describeShape } from './shape.mjs';
import { toFixture } from './sanitize.mjs';
import { classifyDeepSeek, classifyZhipu, classifyKimi } from './providers.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '..', '..');
const FIXTURES = join(REPO, 'fixtures');

const UPDATE = process.argv.includes('--update');
const ACCEPT = { Accept: 'application/json' };

/**
 * 金丝雀只覆盖**成功路径**。
 * 错误路径的 fixture 由 probe.mjs 维护，且不需要凭据即可重现。
 */
const TARGETS = [
  {
    id: 'deepseek',
    name: 'DeepSeek',
    fixture: 'deepseek/success.json',
    credVar: 'DEEPSEEK_API_KEY',
    url: 'https://api.deepseek.com/user/balance',
    auth: (k) => `Bearer ${k}`,
    classify: classifyDeepSeek,
  },
  {
    id: 'zhipu',
    name: '智谱 Coding Plan（国内站）',
    fixture: 'zhipu/success-cn.json',
    credVar: 'ZHIPU_API_KEY',
    url: 'https://open.bigmodel.cn/api/monitor/usage/quota/limit',
    // 实测裸 key 与 Bearer 均可，与现有实现保持一致用裸 key。
    auth: (k) => k,
    classify: classifyZhipu,
  },
  {
    id: 'kimi',
    name: 'Kimi Code',
    fixture: 'kimi/success.json',
    credVar: 'KIMI_CODE_API_KEY',
    url: 'https://api.kimi.com/coding/v1/usages',
    auth: (k) => `Bearer ${k}`,
    classify: classifyKimi,
  },
];

// ---------------------------------------------------------------------------

/** 把 describeShape 的输出转成 路径 → 类型描述 的映射，便于逐项比对。 */
function shapeMap(json) {
  const map = new Map();
  for (const line of describeShape(json)) {
    const at = line.indexOf(': ');
    if (at === -1) continue;
    map.set(line.slice(0, at), line.slice(at + 2));
  }
  return map;
}

/**
 * 比对两份结构。
 *
 * 注意：**只比对结构，不比对值**。fixture 里的值是规范化后的假值，
 * 与线上真实值本就不同，比对值只会产生噪音。
 */
function diffShapes(fixtureJson, liveJson) {
  const a = shapeMap(fixtureJson);
  const b = shapeMap(liveJson);

  const removed = [...a.keys()].filter((k) => !b.has(k));
  const added = [...b.keys()].filter((k) => !a.has(k));
  const changed = [...a.keys()]
    .filter((k) => b.has(k))
    .map((k) => ({ path: k, was: a.get(k), now: b.get(k) }))
    .filter((c) => normalize(c.was) !== normalize(c.now));

  return { removed, added, changed };
}

/**
 * 归一化类型描述，滤掉与结构无关的差异。
 *
 * 字符串长度、数组元素个数会随真实数据变化，不构成接口漂移；
 * 但 JSON 类型本身、以及「内容为整数/小数」这类形态信息必须保留比对。
 */
function normalize(desc) {
  return desc
    .replace(/len=\d+/g, 'len=N')
    .replace(/array\[\d+\]/g, 'array[N]')
    .replace(/object\{\d+\}/g, 'object{N}')
    .replace(/小数，\d+ 位/g, '小数，N 位')
    .replace(/亚秒 \d+ 位/g, '亚秒 N 位')
    .replace(/ = .*$/, ''); // 枚举值变化单独看待，不算结构漂移
}

// ---------------------------------------------------------------------------

async function main() {
  loadEnv(join(HERE, '.env'));

  console.log('接口金丝雀测试（PROJECT_PLAN.md §14.2）');
  console.log(`代理  ${proxyInfo()}`);
  console.log(UPDATE ? '模式  比对并刷新 fixture（--update）' : '模式  仅比对');
  console.log('');

  let drift = 0;
  let checked = 0;
  let skipped = 0;

  for (const t of TARGETS) {
    const key = envVar(t.credVar);
    const fixturePath = join(FIXTURES, t.fixture);

    if (!key) {
      console.log(`⊘ ${t.name}  跳过：未设置 ${t.credVar}`);
      skipped++;
      continue;
    }
    if (!existsSync(fixturePath)) {
      console.log(`⊘ ${t.name}  跳过：缺少 fixture ${t.fixture}`);
      skipped++;
      continue;
    }

    await pace();
    const res = await get({ url: t.url, headers: { Authorization: t.auth(key), ...ACCEPT } });
    const cls = t.classify(res);

    if (cls.kind !== 'success') {
      // 请求本身失败不等于接口漂移——可能是网络、限流或凭据过期。
      // 单独报出来，不计入 drift，避免误报。
      console.log(`✗ ${t.name}  请求未成功：${cls.kind}${cls.detail ? `（${cls.detail}）` : ''}`);
      console.log(`    这不一定是接口漂移。请先排除网络、限流与凭据过期。`);
      skipped++;
      continue;
    }

    checked++;
    const fixtureJson = JSON.parse(readFileSync(fixturePath, 'utf8'));
    const d = diffShapes(fixtureJson, res.json);
    const total = d.removed.length + d.added.length + d.changed.length;

    if (total === 0) {
      console.log(`✓ ${t.name}  结构一致`);
      continue;
    }

    drift++;
    console.log(`⚠ ${t.name}  检出 ${total} 处结构差异`);
    for (const p of d.removed) console.log(`    − 字段消失   ${p}`);
    for (const p of d.added) console.log(`    ＋ 新增字段   ${p}`);
    for (const c of d.changed) console.log(`    ~ 类型变化   ${c.path}\n        was: ${c.was}\n        now: ${c.now}`);

    if (UPDATE) {
      const secrets = TARGETS.map((x) => envVar(x.credVar)).filter(Boolean);
      writeFileSync(fixturePath, toFixture(res.json, { secrets }) + '\n');
      console.log(`    → 已刷新 ${t.fixture}`);
    }
  }

  console.log('');
  console.log(`已比对 ${checked} 家，跳过 ${skipped} 家，检出漂移 ${drift} 家`);

  if (drift > 0 && !UPDATE) {
    console.log('');
    console.log('下一步：');
    console.log('  1. 上面的字段路径不含账号数据，可直接贴进 issue 或对话。');
    console.log('  2. 确认差异是厂商接口变更后，更新对应适配器与契约测试，');
    console.log('     再运行 node canary.mjs --update 刷新 fixture。');
    console.log('  3. 「字段消失」比「新增字段」严重得多——前者会让解析失败，');
    console.log('     后者按 §12 的规则原样保留即可。');
    process.exit(1);
  }

  if (checked === 0) {
    console.log('没有任何厂商被实际比对。配置 .env 后重跑。');
    // 无凭据时不算失败，便于在 CI 中无条件运行。
    process.exit(0);
  }
}

main().catch((e) => {
  console.error('金丝雀测试异常退出：', e?.stack ?? e);
  process.exit(2);
});
