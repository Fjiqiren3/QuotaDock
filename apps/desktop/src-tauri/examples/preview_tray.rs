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

use quota_core::{Summary, SummaryState};

#[path = "../src/tray.rs"]
mod tray;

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

    for (name, summary) in &cases {
        let png = to_png(&tray::render(summary), tray::ICON_SIZE);
        let path = out.join(format!("{name}.png"));
        fs::write(&path, png).expect("写入 PNG");
        println!(
            "{:<18} glyph={:<3} {}",
            name,
            summary.glyph(),
            path.display()
        );
    }

    println!("\n共 {} 张。重点看两组：", cases.len());
    println!("  ok-0 与 ok-unavailable —— 必须一眼能分辨");
    println!("  ok-99 与 ok-100        —— 十位数与「用尽」");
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
    use std::io::Write;

    let mut raw = Vec::with_capacity((size * (size * 4 + 1)) as usize);
    for y in 0..size as usize {
        raw.push(0); // filter: none
        let row = y * size as usize * 4;
        raw.extend_from_slice(&rgba[row..row + size as usize * 4]);
    }

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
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
