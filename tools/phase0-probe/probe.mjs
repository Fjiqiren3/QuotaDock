#!/usr/bin/env node
/**
 * QuotaDock 阶段 0 探测器。
 *
 * 用真实凭据实测三家厂商接口，回答 PROJECT_PLAN.md §13「阶段 0」的每条退出标准，
 * 并产出可提交的去敏 fixture。
 *
 *   node probe.mjs                 正常运行
 *   node probe.mjs --no-write      只探测与报告，不写 fixture
 *   node probe.mjs --keep-usage    fixture 中保留真实用量数值（默认替换为规范值）
 *
 * 安全保证：
 *   - 凭据经 stdin 传给 curl，不进入进程列表
 *   - 控制台与 fixture 都不含凭据；报告里只显示凭据指纹
 *   - 原始响应写入被 .gitignore 排除的 raw/，只有脱敏后的内容进 fixtures/
 */
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadEnv, envVar, fingerprint } from './env.mjs';
import { proxyInfo } from './http.mjs';
import { toFixture, sanitizeText } from './sanitize.mjs';
import { PROBES } from './providers.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '..', '..');
const RAW_DIR = join(HERE, 'raw');
const OUT_DIR = join(HERE, 'out');
const FIXTURE_DIR = join(REPO, 'fixtures');

const args = new Set(process.argv.slice(2));
if (args.has('--help') || args.has('-h')) {
  console.log(`用法：node probe.mjs [选项]

  --no-write     只探测与报告，不写 fixture 与原始响应
  --keep-usage   fixture 中保留真实用量数值（默认替换为规范值）
  --help         显示本说明

先复制 .env.example 为 .env 并填入你自己的凭据。只填手上有的，
未配置的厂商会被跳过——跳过不算失败。`);
  process.exit(0);
}
const WRITE = !args.has('--no-write');
const CANON_USAGE = !args.has('--keep-usage');

// 本次探测涉及的全部凭据，用于 fixture 的字面量清除。
const CRED_VARS = [
  'DEEPSEEK_API_KEY',
  'ZHIPU_API_KEY',
  'ZAI_API_KEY',
  'BIGMODEL_ORGANIZATION',
  'BIGMODEL_PROJECT',
  'KIMI_CODE_API_KEY',
  'MOONSHOT_API_KEY',
];

// ---------------------------------------------------------------------------

const h1 = (s) => `\n${'='.repeat(72)}\n${s}\n${'='.repeat(72)}`;
const h2 = (s) => `\n── ${s} ${'─'.repeat(Math.max(0, 68 - s.length))}`;

async function main() {
  const loaded = loadEnv(join(HERE, '.env'));
  const secrets = CRED_VARS.map(envVar).filter(Boolean);

  console.log(h1('QuotaDock 阶段 0 接口探测'));
  console.log(`Node        ${process.version}   平台 ${process.platform}`);
  console.log(`.env        ${loaded.loaded ? `已读取，注入 ${loaded.count} 个变量` : '未找到（将只用现有环境变量）'}`);
  console.log(`代理        ${proxyInfo()}`);
  console.log(`写入 fixture ${WRITE ? '是' : '否（--no-write）'}`);
  console.log(`用量数值    ${CANON_USAGE ? 'fixture 中替换为规范值' : '⚠ fixture 中保留真实值（--keep-usage）'}`);
  console.log(h2('凭据指纹（用于确认用的是哪个 key，不泄漏 key 本身）'));
  for (const v of CRED_VARS) {
    console.log(`  ${v.padEnd(24)} ${fingerprint(envVar(v))}`);
  }

  if (!secrets.length) {
    console.log(h2('未配置任何凭据 —— 进入错误态探测模式'));
    console.log('  成功路径会被跳过，但以下探测不需要凭据，仍会执行：');
    console.log('    · 无效凭据的响应形态');
    console.log('    · 不带 Authorization 头的响应形态');
    console.log('    · 各厂商是否用 HTTP 状态码表达错误');
    console.log('  这些 fixture 是实测得来的，比手工构造可信。');
    console.log('  要获得完整结论，请 cp .env.example .env 并填入你自己的 key。');
  }

  // --- 逐家探测 ---------------------------------------------------------
  const results = [];
  for (const probe of PROBES) {
    const r = await probe();
    results.push(r);
    printProvider(r);
  }

  // --- 写 fixture -------------------------------------------------------
  const manifest = WRITE ? writeArtifacts(results, secrets) : [];

  // --- 可分享摘要 -------------------------------------------------------
  console.log(h1('阶段 0 退出标准对照'));
  printExitCriteria(results);

  console.log(h1('接口结构描述（可直接分享，不含账号数据）'));
  for (const r of results) {
    for (const c of r.checks) {
      if (!c.shape?.length) continue;
      console.log(h2(`${r.name} · ${c.label} · HTTP ${c.httpStatus} → ${c.kind}`));
      for (const line of c.shape) console.log(`  ${line}`);
    }
    // 非 JSON 响应没有结构可描述，但这件事本身必须写进报告。
    for (const c of r.checks) {
      if (c.parseError) {
        console.log(h2(`${r.name} · ${c.label} · HTTP ${c.httpStatus}`));
        console.log(`  ⚠ 响应不是 JSON。适配器必须容忍这种情况，不得崩溃。`);
        console.log(`  内容见 fixtures/${r.id}/${c.fixtureCase}.txt`);
      }
    }
  }

  // --- 仅本地核对 -------------------------------------------------------
  console.log(h1('实际数值（仅供你本人与厂商控制台比对，请勿分享）'));
  let anyLocal = false;
  for (const r of results) {
    if (r.findings?._local) {
      anyLocal = true;
      console.log(h2(r.name));
      console.log(indent(JSON.stringify(r.findings._local, null, 2), 2));
    }
  }
  if (!anyLocal) console.log('  （无成功响应）');

  // --- 落盘报告 ---------------------------------------------------------
  if (WRITE) {
    mkdirSync(OUT_DIR, { recursive: true });
    const report = {
      ranAt: new Date().toISOString(),
      node: process.version,
      platform: process.platform,
      canonicalizeUsage: CANON_USAGE,
      credentialFingerprints: Object.fromEntries(CRED_VARS.map((v) => [v, fingerprint(envVar(v))])),
      providers: results,
      fixtures: manifest,
    };
    const path = join(OUT_DIR, 'report.json');
    // 报告含 _local 实际数值，因此 out/ 被 .gitignore 排除。
    writeFileSync(path, scrubReport(JSON.stringify(report, null, 2), secrets));
    console.log(h1('产出'));
    console.log(`  报告      ${rel(path)}（含实际数值，已被 .gitignore 排除）`);
    console.log(`  原始响应  ${rel(RAW_DIR)}/（已被 .gitignore 排除）`);
    console.log(`  fixture   ${rel(FIXTURE_DIR)}/  共 ${manifest.length} 份（已脱敏，可提交）`);
  }

  console.log(h1('下一步'));
  console.log(nextSteps(results));

  const blocked = results.some((r) => r.configured && String(r.conclusion).startsWith('⚠'));
  process.exit(blocked ? 1 : 0);
}

// ---------------------------------------------------------------------------

function printProvider(r) {
  console.log(h1(`${r.name}${r.configured ? '' : '（未配置凭据，仅错误态探测）'}`));
  for (const c of r.checks) {
    // HTTP 状态码与分类结果并列显示——两者不一致本身就是重要信息。
    const http = c.httpStatus ?? '———';
    const mark = c.ok ? '✓' : c.kind === 'auth-error' || c.kind === 'missing-credential' ? '·' : '✗';
    const time = c.timeMs != null ? `${c.timeMs}ms` : '';
    console.log(`  ${mark} [HTTP ${String(http).padEnd(3)} → ${c.kind}] ${c.label}  ${time}`);
    console.log(`         问题：${c.question}`);
    console.log(`         结论：${c.outcome}`);
    if (c.transportError) console.log(`         传输错误：${c.transportError}`);
    if (c.parseError) console.log(`         ⚠ ${c.parseError}`);
  }
  for (const [k, v] of Object.entries(r.findings)) {
    if (k.startsWith('_')) continue;
    if (k === 'note' || k.endsWith('Note')) console.log(`\n  注：${v}`);
  }
  console.log(`\n  结论：${r.conclusion}`);
}

function printExitCriteria(results) {
  const kimi = results.find((r) => r.id === 'kimi');
  const zhipu = results.find((r) => r.id === 'zhipu');
  const ds = results.find((r) => r.id === 'deepseek');

  const rows = [
    [
      'Kimi 凭据类型（阻塞 quota-secrets 定稿）',
      kimi?.findings?.credentialType !== 'unknown'
        ? kimi.findings.credentialType
        : '未确定——需配置 KIMI_CODE_API_KEY 或本机 kimi OAuth 凭据后重跑',
    ],
    [
      '智谱 Authorization 头格式',
      zhipu?.configured ? JSON.stringify(zhipu.findings.authHeaderFormat) : '未确定——需配置凭据后重跑',
    ],
    [
      '国内 / 国际站点可达性与错误码',
      zhipu ? JSON.stringify(zhipu.findings.sites, null, 2).split('\n').join('\n      ') : '未探测',
    ],
    [
      '⚠ 错误态能否由 HTTP 状态码判定',
      errorClassificationSummary(results),
    ],
    [
      '§7.3 空 limits 陷阱是否复现',
      zhipu?.findings?.emptyLimitsReproduced === undefined
        ? '未探测（需要团队版 BIGMODEL_ORGANIZATION + BIGMODEL_PROJECT）'
        : zhipu.findings.emptyLimitsReproduced
          ? '✅ 已复现，fixture 已生成'
          : '未复现',
    ],
    [
      'DeepSeek 金额是否为字符串',
      ds?.configured
        ? ds.findings.amountsAreStrings === undefined
          ? '未取得成功响应'
          : ds.findings.amountsAreStrings
            ? '✅ 是（必须按十进制解析）'
            : '⚠ 否，与计划 §7.2 记载不一致'
        : '未确定——需配置 DEEPSEEK_API_KEY 后重跑',
    ],
    [
      '窗口语义（需与控制台比对）',
      kimi?.findings?.windows
        ? kimi.findings.windows.map((w) => `${w.source} = ${w.declaredWindow}`).join('; ')
        : '未取得（需要成功响应）',
    ],
  ];

  for (const [k, v] of rows) {
    console.log(`\n  ${k}`);
    console.log(`    → ${v}`);
  }
}

/**
 * 汇总各厂商的错误表达方式。
 * 这是阶段 0 最重要的横向结论：能否共用一套错误分类逻辑。
 */
function errorClassificationSummary(results) {
  const lines = [];
  for (const r of results) {
    const errs = r.checks.filter((c) => c.authVariant === 'fake' || c.authVariant === 'none');
    if (!errs.length) continue;
    const statuses = [...new Set(errs.map((c) => c.httpStatus))];
    const byBody = statuses.every((s) => s === 200);
    lines.push(
      `${r.name}：鉴权失败时 HTTP ${statuses.join('/')} → ` +
        (byBody
          ? '⚠ 状态码无意义，必须读 body.code'
          : '状态码可用'),
    );
  }
  const mixed = new Set(lines.map((l) => l.includes('必须读 body.code'))).size > 1;
  if (mixed) {
    lines.push('结论：三家错误表达方式不一致，不得共用一套错误分类逻辑，每个适配器自带分类器。');
  }
  return lines.join('\n      ');
}

function nextSteps(results) {
  const steps = [];
  const kimi = results.find((r) => r.id === 'kimi');

  if (kimi?.configured && kimi.findings.credentialType === 'unknown') {
    steps.push(
      '1. ⚠ 阻塞：Kimi 两种凭据方式都失败。检查 key 是否来自 Kimi Code 控制台（sk-kimi-*，',
      '   不是开放平台的 sk-*），或先执行 kimi login 生成本机 OAuth 凭据后重跑。',
    );
  }
  const skipped = results.filter((r) => !r.configured);
  if (skipped.length) {
    steps.push(`${steps.length ? '2' : '1'}. 未配置的厂商：${skipped.map((r) => r.name).join('、')}。补齐 .env 后重跑可获得完整结论。`);
  }
  steps.push(
    `${steps.length + 1}. 把「阶段 0 退出标准对照」与「接口结构描述」两段贴回对话，据此回写 PROJECT_PLAN.md 第 7 节，`,
    '   并把 §7.2 中「待实测」的条目改为实测结论。',
    `${steps.length + 2}. 按 docs/testing/phase0.md 的模板记录结论，然后进入阶段 A 的范围确认。`,
  );
  return steps.map((s) => `  ${s}`).join('\n');
}

// ---------------------------------------------------------------------------

function writeArtifacts(results, secrets) {
  const manifest = [];
  for (const r of results) {
    // 未配置凭据的厂商同样有错误态 check，其 fixture 是实测得来的，必须写出。
    for (const c of r.checks) {
      if (c.body === undefined && !c.rawText) continue;

      // 原始响应：可能含账号标识，写入被排除的 raw/
      const slug = `${r.id}-${(c.fixtureCase ?? c.label).replace(/[^\w.-]+/g, '_')}`;
      mkdirSync(RAW_DIR, { recursive: true });
      writeFileSync(join(RAW_DIR, `${slug}.raw.json`), c.rawText ?? '');

      if (!c.fixtureCase) continue;

      // fixture：脱敏后可提交。非 JSON 响应存为 .txt——
      // 适配器不得因为响应不是 JSON 就崩溃，这类 fixture 同样必要。
      const dir = join(FIXTURE_DIR, r.id);
      mkdirSync(dir, { recursive: true });
      const isJson = c.body !== undefined;
      const file = join(dir, `${c.fixtureCase}.${isJson ? 'json' : 'txt'}`);
      writeFileSync(
        file,
        isJson
          ? toFixture(c.body, { secrets, canonicalizeUsage: CANON_USAGE }) + '\n'
          : sanitizeText(c.rawText, secrets),
      );

      manifest.push({
        provider: r.id,
        case: c.fixtureCase,
        path: rel(file),
        endpoint: c.url,
        authVariant: c.authVariant,
        httpStatus: c.httpStatus,
        apiCode: c.apiCode,
        classifiedAs: c.kind,
        contentType: isJson ? 'json' : 'text (⚠ 响应不是合法 JSON)',
        provenance: '实测（probe.mjs）',
        sanitized: true,
        usageCanonicalized: isJson ? CANON_USAGE : null,
      });
    }
  }
  if (manifest.length) mergeManifest(manifest);
  return manifest;
}

/** 合并进 fixtures/MANIFEST.json，保留手工构造条目的 provenance。 */
function mergeManifest(fresh) {
  const path = join(FIXTURE_DIR, 'MANIFEST.json');
  let existing = [];
  try {
    existing = JSON.parse(readFileSync(path, 'utf8')).fixtures ?? [];
  } catch {
    /* 首次运行 */
  }
  const key = (e) => `${e.provider}/${e.case}`;
  const map = new Map(existing.map((e) => [key(e), e]));
  for (const e of fresh) map.set(key(e), e);
  writeFileSync(
    path,
    JSON.stringify(
      {
        note: 'fixture 清单。provenance 标明每份数据是实测还是手工构造——解析器测试的可信度取决于此。',
        updatedAt: new Date().toISOString(),
        fixtures: [...map.values()].sort((a, b) => key(a).localeCompare(key(b))),
      },
      null,
      2,
    ) + '\n',
  );
}

/** 报告落盘前再做一次字面量清除，双重保险。 */
function scrubReport(text, secrets) {
  let out = text;
  for (const s of secrets) {
    if (typeof s === 'string' && s.length >= 8) out = out.split(s).join('<redacted>');
  }
  return out;
}

const rel = (p) => p.replace(REPO + '/', '');
const indent = (s, n) => s.split('\n').map((l) => ' '.repeat(n) + l).join('\n');

main().catch((e) => {
  console.error('\n探测器异常退出：', e?.stack ?? e);
  process.exit(3);
});
