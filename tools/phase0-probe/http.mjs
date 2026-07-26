/**
 * 探测用的 HTTP 客户端。
 *
 * 为什么走 curl 子进程而不是 Node 内建 fetch：
 *   1. 代理。curl 原生认 HTTPS_PROXY / ALL_PROXY / NO_PROXY；
 *      Node 22 的 fetch 默认忽略环境变量代理（NODE_USE_ENV_PROXY 要 Node 24+）。
 *      国内访问部分厂商接口大概率需要代理，这是决定性因素。
 *   2. 凭据不进 argv。curl 的 `-K -` 从 stdin 读配置，
 *      Authorization 头不会出现在进程列表里被 `ps` 看到。
 *
 * 本模块只在阶段 0 使用。正式实现走 Rust HTTP 客户端（PROJECT_PLAN.md §8.1）。
 */
import { spawn } from 'node:child_process';

const MARKER = '__QUOTADOCK_PROBE_STATUS__';

/** curl 配置文件里的双引号字符串需要转义反斜杠与引号。 */
function quote(s) {
  return `"${String(s).replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
}

/**
 * 发一个 GET 请求。
 *
 * @param {object} o
 * @param {string} o.url            必须是 https://
 * @param {Record<string,string>} [o.headers]
 * @param {number} [o.timeoutMs]
 * @returns {Promise<{ok:boolean, status:number|null, text:string, json:unknown|undefined,
 *                    parseError?:string, timeMs:number|null, transportError?:string}>}
 */
export async function get({ url, headers = {}, timeoutMs = 20000 }) {
  // PROJECT_PLAN.md §10.3：明文 http 在附加凭据之前就拒绝。
  if (!url.startsWith('https://')) {
    return {
      ok: false,
      status: null,
      text: '',
      json: undefined,
      timeMs: null,
      transportError: `拒绝非 HTTPS 地址：${url}`,
    };
  }

  const lines = [
    `url = ${quote(url)}`,
    'silent',
    'show-error',
    'proto = "=https"',
    'proto-redir = "=https"',
    `max-time = ${Math.ceil(timeoutMs / 1000)}`,
    `write-out = ${quote(`\\n${MARKER}%{http_code} %{time_total}`)}`,
  ];
  for (const [k, v] of Object.entries(headers)) {
    lines.push(`header = ${quote(`${k}: ${v}`)}`);
  }

  const { stdout, stderr, code, spawnError } = await run('curl', ['-K', '-'], lines.join('\n') + '\n');

  if (spawnError) {
    return { ok: false, status: null, text: '', json: undefined, timeMs: null, transportError: spawnError };
  }

  const at = stdout.lastIndexOf(MARKER);
  if (at === -1) {
    return {
      ok: false,
      status: null,
      text: stdout,
      json: undefined,
      timeMs: null,
      transportError: stderr.trim() || `curl 退出码 ${code}，未取得状态码`,
    };
  }

  const [statusStr, timeStr] = stdout.slice(at + MARKER.length).trim().split(/\s+/);
  const status = Number(statusStr);
  // 去掉 marker 及其前置换行
  const text = stdout.slice(0, at).replace(/\n$/, '');

  let json;
  let parseError;
  if (text.trim()) {
    try {
      json = JSON.parse(text);
    } catch (e) {
      parseError = e.message;
    }
  }

  return {
    ok: status >= 200 && status < 300,
    status: Number.isFinite(status) && status > 0 ? status : null,
    text,
    json,
    parseError,
    timeMs: Math.round(Number(timeStr) * 1000) || null,
    transportError: status === 0 ? stderr.trim() || '连接失败' : undefined,
  };
}

function run(cmd, args, stdin) {
  return new Promise((resolve) => {
    let child;
    try {
      child = spawn(cmd, args, { stdio: ['pipe', 'pipe', 'pipe'] });
    } catch (e) {
      resolve({ stdout: '', stderr: '', code: null, spawnError: e.message });
      return;
    }
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (d) => (stdout += d));
    child.stderr.on('data', (d) => (stderr += d));
    child.on('error', (e) =>
      resolve({ stdout, stderr, code: null, spawnError: `无法执行 ${cmd}：${e.message}` }),
    );
    child.on('close', (code) => resolve({ stdout, stderr, code }));
    child.stdin.on('error', () => {});
    child.stdin.end(stdin);
  });
}

/** 请求之间的节流。阶段 0 全程串行，避免触发厂商限流。 */
export function pace(ms = 700) {
  return new Promise((r) => setTimeout(r, ms));
}

/** 报告代理配置状态，便于排查“连不上”类问题。 */
export function proxyInfo() {
  const vars = ['HTTPS_PROXY', 'https_proxy', 'ALL_PROXY', 'all_proxy', 'NO_PROXY', 'no_proxy'];
  const found = vars.filter((v) => process.env[v]);
  if (!found.length) return '未设置代理环境变量';
  // 代理地址可能含内网主机名，只报告变量名，不报告值。
  return `已设置：${found.join(', ')}（curl 会自动使用；此处不打印其值）`;
}
