//! 托盘图标绘制。
//!
//! 规则在 `quota_core::summary`（可测），这里只负责把它画成位图。
//!
//! # 为什么手画而不是用图形库
//!
//! 要画的东西只有一个环和一个字符，尺寸 32×32。引入字体渲染或矢量库
//! 会为这点内容带上一整套依赖，而 §4.5 要求「小而稳定」。
//! 字符用手写的 5×7 点阵——十几个字形，一次写完不会再改。

use quota_core::{Summary, SummaryState};

/// 图标边长。
///
/// Windows 通知区域在 100% DPI 下用 16×16、200% 下用 32×32。渲染成 32
/// 让高 DPI 清晰，低 DPI 由系统缩小——反过来（渲染 16 放大）会糊。
const SIZE: usize = 32;

/// 5×7 点阵字形。每个 u8 是一行的低 5 位，从左到右。
///
/// 只收录 [`Summary::glyph`] 可能产出的字符：0-9、`—`、`!`、`?`、`F`。
fn glyph_bitmap(c: &str) -> [u8; 7] {
    match c {
        "0" => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        "1" => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        "2" => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        "3" => [
            0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110,
        ],
        "4" => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        "5" => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        "6" => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        "7" => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        "8" => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        "9" => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        "F" => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        "!" => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        "?" => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100,
        ],
        // "—" 与任何未收录字符都画成一横：宁可显示一个明确的「没有数据」，
        // 也不要显示空白让人以为图标坏了。
        _ => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
    }
}

/// 各状态的配色（RGB）。
///
/// 对应 `docs/product/ui-sketches.md` 里的失败态表：
/// 正常蓝、陈旧灰蓝、失败警示红、未配置纯灰。
fn colors(state: SummaryState) -> (Rgb, Rgb) {
    match state {
        // (环的已用部分, 字符)
        SummaryState::Ok => ([0x2f, 0x81, 0xf6], [0x2f, 0x81, 0xf6]),
        SummaryState::Stale => ([0x8a, 0x9a, 0xb0], [0x8a, 0x9a, 0xb0]),
        SummaryState::Failed => ([0xd1, 0x34, 0x38], [0xd1, 0x34, 0x38]),
        SummaryState::NotConfigured => ([0x8a, 0x8a, 0x8a], [0x8a, 0x8a, 0x8a]),
    }
}

type Rgb = [u8; 3];

/// 环的未用部分。始终是低对比灰，在深浅两种系统主题下都能看见。
const TRACK: Rgb = [0x9a, 0x9a, 0x9a];

/// 画出图标，返回 RGBA 像素。
pub fn render(summary: &Summary) -> Vec<u8> {
    let mut px = vec![0u8; SIZE * SIZE * 4];
    let (ring_color, glyph_color) = colors(summary.state);

    let center = (SIZE as f32 - 1.0) / 2.0;
    let outer = SIZE as f32 * 0.47;
    let inner = SIZE as f32 * 0.34;

    // 已用比例决定环画多长。没有数值时画整圈轨道色——
    // 空环表示「没有数据」，与「0%」（会画出一段极短的彩色弧）不同。
    let fraction = summary.used_percent.map(|p| p as f32 / 100.0);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();

            // 一像素软过渡，否则 16×16 缩放后锯齿明显。
            let alpha = ((outer - dist).clamp(0.0, 1.0) * (dist - inner).clamp(0.0, 1.0)).min(1.0);
            if alpha <= 0.0 {
                continue;
            }

            // 从 12 点方向顺时针的角度，0..1。
            let angle = (dy.atan2(dx) + std::f32::consts::FRAC_PI_2)
                .rem_euclid(std::f32::consts::PI * 2.0)
                / (std::f32::consts::PI * 2.0);

            let color = match fraction {
                Some(f) if angle <= f => ring_color,
                _ => TRACK,
            };
            put(&mut px, x, y, color, alpha);
        }
    }

    draw_glyph(&mut px, summary.glyph(), glyph_color);
    px
}

/// 把 5×7 字形放大 2 倍画在中心。
fn draw_glyph(px: &mut [u8], glyph: &str, color: Rgb) {
    const SCALE: usize = 2;
    let bitmap = glyph_bitmap(glyph);
    let w = 5 * SCALE;
    let h = 7 * SCALE;
    let x0 = (SIZE - w) / 2;
    let y0 = (SIZE - h) / 2;

    for (row, bits) in bitmap.iter().enumerate() {
        for col in 0..5 {
            // 高位在左：第 0 列对应 bit 4。
            if bits & (1 << (4 - col)) == 0 {
                continue;
            }
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    put(px, x0 + col * SCALE + dx, y0 + row * SCALE + dy, color, 1.0);
                }
            }
        }
    }
}

fn put(px: &mut [u8], x: usize, y: usize, color: Rgb, alpha: f32) {
    if x >= SIZE || y >= SIZE {
        return;
    }
    let o = (y * SIZE + x) * 4;
    px[o] = color[0];
    px[o + 1] = color[1];
    px[o + 2] = color[2];
    // 取较大值：字形画在环上时不该被环的半透明边缘冲淡。
    px[o + 3] = px[o + 3].max((alpha * 255.0) as u8);
}

pub const ICON_SIZE: u32 = SIZE as u32;

#[cfg(test)]
mod tests {
    use quota_core::{summary::Summary, SummaryState};

    use super::*;

    fn summary(state: SummaryState, percent: Option<u8>) -> Summary {
        Summary {
            state,
            provider: None,
            used_percent: percent,
            tooltip_lines: Vec::new(),
        }
    }

    fn opaque_pixels(px: &[u8]) -> usize {
        px.chunks_exact(4).filter(|p| p[3] > 0).count()
    }

    #[test]
    fn 输出尺寸正确() {
        let px = render(&summary(SummaryState::Ok, Some(50)));
        assert_eq!(px.len(), SIZE * SIZE * 4);
    }

    #[test]
    fn 各状态都画得出可见内容() {
        // 空图标会被当成「程序坏了」，任何状态都必须有东西。
        for state in [
            SummaryState::Ok,
            SummaryState::Stale,
            SummaryState::Failed,
            SummaryState::NotConfigured,
        ] {
            let px = render(&summary(state, Some(50)));
            assert!(opaque_pixels(&px) > 100, "{state:?} 画出来是空的");
        }
    }

    #[test]
    fn 失败与正常的配色不同() {
        // 光靠字符区分不够——一眼扫过去时颜色比字形先被看到。
        let ok = render(&summary(SummaryState::Ok, Some(50)));
        let failed = render(&summary(SummaryState::Failed, None));
        assert_ne!(ok, failed);
    }

    #[test]
    fn 无数值时不画彩色弧() {
        // 这是 §4.4 在像素上的落地：0% 会画出一小段彩色，
        // 「没有数据」必须是整圈轨道色，两者不能长得像。
        let none = render(&summary(SummaryState::Ok, None));
        let zero = render(&summary(SummaryState::Ok, Some(0)));
        let full = render(&summary(SummaryState::Ok, Some(100)));

        assert_ne!(none, full, "没有数据不该画成满环");
        // 0% 与「没有数据」的环都几乎全是轨道色，但字形不同（"0" vs "—"）。
        assert_ne!(none, zero, "0% 与不可得必须能分辨");
    }

    #[test]
    fn 百分比越大彩色像素越多() {
        let count = |p: u8| {
            render(&summary(SummaryState::Ok, Some(p)))
                .chunks_exact(4)
                .filter(|px| px[3] > 0 && px[0] == 0x2f && px[1] == 0x81)
                .count()
        };
        assert!(count(80) > count(20), "环长应随百分比增长");
    }

    #[test]
    fn 未收录字符画成横线而不是空白() {
        // 宁可显示一个明确的「没有数据」，也不要空白让人以为图标坏了。
        let bitmap = glyph_bitmap("完全没见过的字");
        assert!(bitmap.iter().any(|&row| row != 0));
    }
}

#[cfg(test)]
mod arc_tests {
    use super::*;
    use quota_core::{Summary, SummaryState};

    fn ring_pixels(percent: Option<u8>) -> usize {
        let s = Summary {
            state: SummaryState::Ok,
            provider: None,
            used_percent: percent,
            tooltip_lines: Vec::new(),
        };
        // 只数环上的「已用」色，排除中心字形（字形也是同色，
        // 但它在内圈之内，用距离过滤掉）。
        let px = render(&s);
        let center = (SIZE as f32 - 1.0) / 2.0;
        let inner = SIZE as f32 * 0.34;
        let mut n = 0;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let d = ((x as f32 - center).powi(2) + (y as f32 - center).powi(2)).sqrt();
                if d < inner {
                    continue;
                }
                let o = (y * SIZE + x) * 4;
                if px[o + 3] > 128 && px[o] == 0x2f && px[o + 1] == 0x81 {
                    n += 1;
                }
            }
        }
        n
    }

    #[test]
    fn 弧长与百分比成正比() {
        // 眼睛在 16×16 上看不准比例，用像素数验证。
        let full = ring_pixels(Some(100)) as f32;
        for pct in [10u8, 25, 50, 75, 90] {
            let ratio = ring_pixels(Some(pct)) as f32 / full;
            let expected = pct as f32 / 100.0;
            assert!(
                (ratio - expected).abs() < 0.08,
                "{pct}% 的弧长占比为 {ratio:.2}，应接近 {expected:.2}"
            );
        }
    }

    #[test]
    fn 零与不可得的环都不含已用色() {
        assert_eq!(ring_pixels(Some(0)), 0, "0% 不该画出任何已用弧");
        assert_eq!(ring_pixels(None), 0, "不可得同样不画弧");
    }
}
