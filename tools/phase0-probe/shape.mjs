/**
 * 响应结构描述器。
 *
 * 这是阶段 0 最有价值的产出：我们对智谱 usageDetails 之类的字段
 * 只有二手信息，不该照着猜想去写解析器。与其断言一套 schema，
 * 不如把实际返回的结构原样描述出来。
 *
 * 输出被设计成**可以直接粘贴分享**的：
 *   - 字段路径与 JSON 类型：全部保留
 *   - 枚举式值（全大写常量、货币码、短标识）：保留，它们描述套餐结构
 *   - 其它一切值：只报类型，不报内容
 *
 * 于是这份输出既能让人看懂接口长什么样，又不含账号数据。
 */

/** 值是否属于“可安全显示的枚举式常量”。 */
function isSafeEnum(v) {
  if (typeof v !== 'string') return false;
  if (v.length > 40) return false;
  // TOKENS_LIMIT / TIME_UNIT_MINUTE / LEVEL_INTERMEDIATE
  if (/^[A-Z][A-Z0-9_]*$/.test(v)) return true;
  // CNY / USD
  if (/^[A-Z]{3}$/.test(v)) return true;
  // authentication_error / invalid_request_error
  if (/^[a-z][a-z0-9_]*$/.test(v) && v.includes('_')) return true;
  return false;
}

/**
 * 描述值的结构。
 *
 * @param {unknown} value
 * @param {{revealNumbers?: boolean}} [opts]
 *   revealNumbers 为 true 时显示数字的量级说明（用于时间戳载体判断），
 *   但绝不显示用量类数字的具体值。
 * @returns {string[]} 每行形如 `data.limits[].type: string = "TOKENS_LIMIT"`
 */
export function describeShape(value, opts = {}) {
  const lines = [];
  walk(value, '', lines, opts, new Set());
  return lines;
}

function walk(value, path, lines, opts, seen) {
  if (value === null) {
    lines.push(`${path || '(root)'}: null`);
    return;
  }

  if (Array.isArray(value)) {
    lines.push(`${path || '(root)'}: array[${value.length}]`);
    // 只描述第一项的结构；数组内元素结构不一致时补充说明。
    if (value.length) {
      walk(value[0], `${path}[]`, lines, opts, seen);
      const shapes = new Set(value.map((v) => structuralKey(v)));
      if (shapes.size > 1) {
        lines.push(`${path}[]: ⚠ 数组内元素结构不一致（${shapes.size} 种），解析器不得按下标假设含义`);
      }
    }
    return;
  }

  if (typeof value === 'object') {
    if (seen.has(value)) {
      lines.push(`${path}: (循环引用)`);
      return;
    }
    seen.add(value);
    const keys = Object.keys(value);
    if (path) lines.push(`${path}: object{${keys.length}}`);
    for (const k of keys) {
      walk(value[k], path ? `${path}.${k}` : k, lines, opts, seen);
    }
    return;
  }

  lines.push(`${path || '(root)'}: ${scalarDesc(value, path, opts)}`);
}

function scalarDesc(value, path, opts) {
  const t = typeof value;

  if (t === 'boolean') return `boolean = ${value}`;

  if (t === 'number') {
    const notes = [];
    if (Number.isInteger(value)) notes.push('integer');
    else notes.push('float');
    // 时间戳载体判断是阶段 0 的明确目标，值本身不显示。
    if (value >= 1e12 && value < 1e14) notes.push('量级 = epoch 毫秒');
    else if (value >= 1e9 && value < 1e12) notes.push('量级 = epoch 秒');
    if (opts.revealNumbers && isStructuralPath(path)) notes.push(`= ${value}`);
    return `number (${notes.join(', ')})`;
  }

  if (t === 'string') {
    if (isSafeEnum(value)) return `string = ${JSON.stringify(value)}`;
    const notes = [`len=${value.length}`];
    if (/^-?\d+$/.test(value)) notes.push('内容为整数（注意：类型是字符串）');
    else if (/^-?\d+\.\d+$/.test(value)) {
      notes.push(`内容为小数，${value.split('.')[1].length} 位（注意：类型是字符串）`);
    } else if (/^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(value)) {
      const frac = /\.(\d+)/.exec(value);
      notes.push(`ISO8601${frac ? `，亚秒 ${frac[1].length} 位` : '，无亚秒'}`);
      notes.push(/[Zz]$|[+-]\d{2}:?\d{2}$/.test(value) ? '带时区' : '⚠ 无时区标识');
    }
    return `string (${notes.join(', ')})`;
  }

  return t;
}

/** 结构性路径上的数字可以显示具体值（窗口时长是核心事实）。 */
function isStructuralPath(path) {
  return /\.(duration|number|code|level)$|^(code)$/.test(path ?? '');
}

/** 用于判断数组内元素结构是否一致。 */
function structuralKey(v) {
  if (v === null) return 'null';
  if (Array.isArray(v)) return 'array';
  if (typeof v === 'object') return `object:${Object.keys(v).sort().join(',')}`;
  return typeof v;
}
