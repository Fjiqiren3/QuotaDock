/**
 * .env 读取与凭据指纹。
 *
 * 零依赖：不引入 dotenv，探测工具必须能在只有 Node 的机器上直接跑。
 */
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';

/**
 * 读取 .env 并合并到 process.env（已存在的环境变量优先，不被文件覆盖）。
 * 文件不存在不是错误——用户可以直接用环境变量。
 */
export function loadEnv(path) {
  let text;
  try {
    text = readFileSync(path, 'utf8');
  } catch {
    return { loaded: false, count: 0 };
  }

  let count = 0;
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#')) continue;
    const eq = line.indexOf('=');
    if (eq === -1) continue;

    const key = line.slice(0, eq).trim();
    let value = line.slice(eq + 1).trim();
    // 去掉可选的包裹引号
    if (
      (value.startsWith('"') && value.endsWith('"') && value.length >= 2) ||
      (value.startsWith("'") && value.endsWith("'") && value.length >= 2)
    ) {
      value = value.slice(1, -1);
    }
    if (!value) continue;
    if (process.env[key] === undefined) {
      process.env[key] = value;
      count++;
    }
  }
  return { loaded: true, count };
}

/**
 * 凭据指纹：用于在报告里区分“用的是哪个 key”，且不泄漏 key 本身。
 *
 * 输出形如 `sk-kimi-… len=40 fp=3f9a1c22`。
 * 只保留可见前缀（到第二个连字符为止）、长度和 sha256 前 8 位十六进制。
 * 不含 key 的任何尾部字符——尾部是常见的掩码展示位，仍属可关联信息。
 */
export function fingerprint(secret) {
  if (typeof secret !== 'string' || !secret) return '(未配置)';
  const s = secret.trim();
  const m = /^([A-Za-z]+-(?:[a-z]+-)?)/.exec(s);
  const prefix = m ? `${m[1]}…` : '…';
  const fp = createHash('sha256').update(s).digest('hex').slice(0, 8);
  return `${prefix} len=${s.length} fp=${fp}`;
}

/** 读取环境变量，空串视为未配置。 */
export function envVar(name) {
  const v = process.env[name];
  if (typeof v !== 'string') return undefined;
  const t = v.trim();
  return t === '' ? undefined : t;
}

/**
 * 401 探测用的假凭据。
 *
 * 刻意不从真实 key 派生（不做“改最后一位”这类操作），
 * 避免把近似真实的凭据发到网络上。
 */
export function fakeKey(shape = 'sk') {
  const body = '0'.repeat(32);
  return shape === 'sk-kimi' ? `sk-kimi-${body}` : `${shape}-${body}`;
}
