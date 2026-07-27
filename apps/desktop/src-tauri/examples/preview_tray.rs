//! 把托盘图标的各种状态导成 PNG，用来肉眼检查。
//!
//! ```text
//! cargo run --example preview_tray
//! ```
//!
//! 测试能保证「不是空的」「颜色不同」「环随百分比变长」，但保证不了
//! **好不好认**——16×16 缩下去之后数字是否还读得出、环和字会不会糊在一起，
//! 这些只能看。导出 PNG 比截图省事，而且可以并排比较。
//!
//! 输出到 `target/tray-preview/`，不入库。

use std::fs;
use std::path::PathBuf;

use quota_core::{Summary, SummaryState, TrayDisplay};

// 这个例子只用到 tray 的一部分；把整个模块搬进来自然会有用不上的东西，
// 那不是死代码，是本例不关心的那一半。
#[allow(dead_code)]
#[path = "../src/tray.rs"]
mod tray;

/// Windows 上真实会出现的四档缩放。
const SIZES: [(u32, &str); 4] = [(16, "100%"), (20, "125%"), (24, "150%"), (32, "200%")];

fn main() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/tray-preview");
    fs::create_dir_all(&out).expect("创建输出目录");

    let cases: Vec<(&str, Summary)> = vec![
        ("ok-05", s(SummaryState::Ok, Some(5))),
        ("ok-25", s(SummaryState::Ok, Some(25))),
        ("ok-72", s(SummaryState::Ok, Some(72))),
        ("ok-99", s(SummaryState::Ok, Some(99))),
        ("ok-100", s(SummaryState::Ok, Some(100))),
        // 这两个必须一眼能分辨——§4.4 的核心。
        ("ok-0", s(SummaryState::Ok, Some(0))),
        ("ok-unavailable", s(SummaryState::Ok, None)),
        ("stale-40", s(SummaryState::Stale, Some(40))),
        ("failed", s(SummaryState::Failed, None)),
        ("not-configured", s(SummaryState::NotConfigured, None)),
    ];

    let mut n = 0;
    for (size, dpi) in SIZES {
        for (name, summary) in &cases {
            for (mode, suffix) in [
                (TrayDisplay::Percent, ""),
                (TrayDisplay::StatusOnly, "-statusonly"),
            ] {
                let png = to_png(&tray::render(summary, size, mode), size);
                let path = out.join(format!("{size:02}-{name}{suffix}.png"));
                fs::write(&path, png).expect("写入 PNG");
                n += 1;
            }
        }
        println!("{dpi:>5} → {size}px：{} 个状态已导出", cases.len());
    }

    // 16px 的字符点阵图，用来跟真机截图逐像素比对。
    //
    // 「图标在 Windows 上有没有被缩放」这件事，肉眼看截图只能看个大概，
    // 但把两边都摊成字符网格就能逐格对。缩放过的图形状必然对不上。
    let mut ascii = String::new();
    for (name, summary) in &cases {
        ascii.push_str(&format!("== {name} (16px)\n"));
        ascii.push_str(&to_ascii(
            &tray::render(summary, 16, TrayDisplay::Percent),
            16,
        ));
        ascii.push('\n');
    }
    let ascii_path = out.join("ascii-16.txt");
    fs::write(&ascii_path, ascii).expect("写入点阵图");
    println!("\n点阵图：{}", ascii_path.display());

    for (mode, name) in [
        (TrayDisplay::Percent, "sheet-percent"),
        (TrayDisplay::StatusOnly, "sheet-status-only"),
    ] {
        let path = out.join(format!("{name}.png"));
        fs::write(&path, contact_sheet(&cases, mode)).expect("写入 PNG");
        println!("\n拼版：{}", path.display());
    }

    println!("\n共 {} 张，在 {}", n + 2, out.display());
    println!("重点看三组：");
    println!("  16-ok-0 与 16-ok-unavailable —— 100% DPI 下必须一眼能分辨");
    println!("  16/20/24/32-ok-72            —— 各 DPI 下数字是否都读得出");
    println!("  sheet-status-only            —— 关掉读数后故障是否仍然明显");
}

/// 摊成字符网格：`#` 不透明，`+` 半透明（抗锯齿边），`.` 空。
fn to_ascii(rgba: &[u8], size: u32) -> String {
    let size = size as usize;
    let mut s = String::new();
    for y in 0..size {
        for x in 0..size {
            s.push(match rgba[(y * size + x) * 4 + 3] {
                0..=20 => '.',
                21..=200 => '+',
                _ => '#',
            });
        }
        s.push('\n');
    }
    s
}

/// 每个像素放大到 8×8，方便肉眼看清点阵；不做任何插值。
const ZOOM: usize = 8;
/// 单元格按最大的图标留位，各行才对得齐。
const CELL: usize = 32 * ZOOM + 8;

/// 把所有状态 × 所有 DPI 拼成一张图。
///
/// 分开 80 个文件没法比较，而「哪个更好认」只有并排看才判断得了。
/// 行是 DPI 档位，列是状态；每格按真实像素放大，不插值——插值会把
/// 「点阵到底糊不糊」这个唯一要看的信息抹掉。
fn contact_sheet(cases: &[(&str, Summary)], mode: TrayDisplay) -> Vec<u8> {
    let w = CELL * cases.len();
    let h = CELL * SIZES.len();
    let mut sheet = vec![0u8; w * h * 4];

    for (row, (size, _)) in SIZES.iter().enumerate() {
        for (col, (_, summary)) in cases.iter().enumerate() {
            let icon = tray::render(summary, *size, mode);
            let s = *size as usize;
            // 在单元格里居中，各 DPI 的图标就以同一个中心排列。
            let ox = col * CELL + (CELL - s * ZOOM) / 2;
            let oy = row * CELL + (CELL - s * ZOOM) / 2;

            for y in 0..s * ZOOM {
                for x in 0..s * ZOOM {
                    let src = ((y / ZOOM) * s + x / ZOOM) * 4;
                    let dst = ((oy + y) * w + ox + x) * 4;
                    sheet[dst..dst + 4].copy_from_slice(&icon[src..src + 4]);
                }
            }
        }
    }

    to_png_sized(&sheet, w as u32, h as u32)
}

fn s(state: SummaryState, used_percent: Option<u8>) -> Summary {
    Summary {
        state,
        provider: None,
        used_percent,
        tooltip_lines: Vec::new(),
    }
}

/// 最小 PNG 编码器。与 tools/icons/generate.mjs 同样的理由：
/// 为一张预览图引入图像库不值得。
fn to_png(rgba: &[u8], size: u32) -> Vec<u8> {
    to_png_sized(rgba, size, size)
}

fn to_png_sized(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    use std::io::Write;

    let mut raw = Vec::with_capacity((h * (w * 4 + 1)) as usize);
    for y in 0..h as usize {
        raw.push(0); // filter: none
        let row = y * w as usize * 4;
        raw.extend_from_slice(&rgba[row..row + w as usize * 4]);
    }

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8bit RGBA

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IDAT", &deflate_stored(&raw)));
    png.extend(chunk(b"IEND", &[]));
    let _ = std::io::stdout().flush();
    png
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// zlib 的「存储」模式：不压缩，但格式合法。预览图不在乎体积。
fn deflate_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01]; // zlib header
    for (i, block) in data.chunks(65_535).enumerate() {
        let last = (i + 1) * 65_535 >= data.len();
        out.push(if last { 1 } else { 0 });
        out.extend_from_slice(&(block.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}
