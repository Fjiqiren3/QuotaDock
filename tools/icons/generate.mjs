#!/usr/bin/env node
/**
 * 生成外壳的托盘/应用图标。
 *
 *   node tools/icons/generate.mjs
 *
 * 为什么是脚本而不是提交几个二进制：图标是**构建输入**，需要可复现、
 * 可审阅。二进制文件在代码评审里是黑盒，改了也看不出改了什么。
 *
 * 产出：
 *   apps/desktop/src-tauri/icons/icon.png   Linux / macOS 托盘
 *   apps/desktop/src-tauri/icons/icon.ico   Windows 资源文件（tauri-build 必需）
 *
 * 图形是一个环形，呼应 docs/product/ui-sketches.md 里 Windows 动态图标的
 * 设计：环表示精确百分比，中心留给数字。当前阶段只需要形状，不画数字。
 *
 * 零依赖：手写 PNG（zlib 在 Node 标准库里）与 ICO 容器。为了一个占位图标
 * 引入图像库不值得。
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';

const OUT = join(dirname(fileURLToPath(import.meta.url)), '../../apps/desktop/src-tauri/icons');

/** 品牌色。与界面草图保持一致。 */
const RGB = [0x2f, 0x81, 0xf6];

/** 画一个环形，返回 RGBA 原始像素。 */
function ring(size) {
  const px = Buffer.alloc(size * size * 4);
  const c = (size - 1) / 2;
  const outer = size * 0.47;
  const inner = size * 0.28;

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const d = Math.hypot(x - c, y - c);
      // 边缘做一像素的软过渡，否则小尺寸下锯齿很明显。
      const a = Math.max(0, Math.min(1, outer - d)) * Math.max(0, Math.min(1, d - inner));
      const o = (y * size + x) * 4;
      px[o] = RGB[0];
      px[o + 1] = RGB[1];
      px[o + 2] = RGB[2];
      px[o + 3] = Math.round(a * 255);
    }
  }
  return px;
}

function crc32(buf) {
  return zlib.crc32(buf);
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(td) >>> 0);
  return Buffer.concat([len, td, crc]);
}

function png(size) {
  const px = ring(size);
  // PNG 每行前加一个 filter 字节。
  const raw = Buffer.alloc(size * (size * 4 + 1));
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0;
    px.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // 位深
  ihdr[9] = 6; // 颜色类型 RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', zlib.deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

/**
 * 打包 ICO。
 *
 * Vista 以后的 ICO 允许直接内嵌 PNG，不必转 BMP——省掉一大段位图头与
 * AND 掩码的手工拼装。
 */
function ico(sizes) {
  const images = sizes.map((s) => ({ size: s, data: png(s) }));

  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); // 保留
  header.writeUInt16LE(1, 2); // 类型 1 = 图标
  header.writeUInt16LE(images.length, 4);

  let offset = 6 + images.length * 16;
  const entries = [];
  for (const img of images) {
    const e = Buffer.alloc(16);
    // 256 用 0 表示；本项目用不到那么大，但保留这条规则免得将来踩坑。
    e[0] = img.size >= 256 ? 0 : img.size;
    e[1] = img.size >= 256 ? 0 : img.size;
    e[2] = 0; // 调色板颜色数
    e[3] = 0; // 保留
    e.writeUInt16LE(1, 4); // 色彩平面
    e.writeUInt16LE(32, 6); // 位深
    e.writeUInt32LE(img.data.length, 8);
    e.writeUInt32LE(offset, 12);
    entries.push(e);
    offset += img.data.length;
  }

  return Buffer.concat([header, ...entries, ...images.map((i) => i.data)]);
}

mkdirSync(OUT, { recursive: true });

const p = png(32);
writeFileSync(join(OUT, 'icon.png'), p);
console.log(`icon.png   32x32        ${p.length} 字节`);

// 三个尺寸覆盖任务栏、通知区域与文件属性对话框的常见需求。
const i = ico([16, 32, 48]);
writeFileSync(join(OUT, 'icon.ico'), i);
console.log(`icon.ico   16/32/48     ${i.length} 字节`);
