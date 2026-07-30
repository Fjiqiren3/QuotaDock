//! 托盘图标绘制。
//!
//! 规则在 `quota_core::summary`（可测），这里只负责把它画成位图。
//!
//! # 为什么手画而不是用图形库
//!
//! 要画的东西只有一个环和一个字符。引入字体渲染或矢量库会为这点内容带上
//! 一整套依赖，而 §4.5 要求「小而稳定」。字符用手写的 5×7 点阵——
//! 十几个字形，一次写完不会再改。
//!
//! # 为什么按 DPI 换尺寸而不是画一张大的让系统缩
//!
//! Windows 通知区域按 `SM_CXSMICON` 取图标：100% DPI 要 16×16，
//! 125% 要 20×20，150% 要 24×24，200% 要 32×32。交给系统缩放意味着
//! **把一个 1 像素笔画的点阵字重采样到非整数倍**——20/32 = 0.625，
//! 24/32 = 0.75，笔画会被摊成半透明的灰边，数字就糊了。
//!
//! 所以这里按目标尺寸直接画，一次重采样都不发生。
//! `图标按目标尺寸直接画比缩放更清晰` 那条测试量化了这个差别。

use quota_core::{Summary, SummaryState, TrayDisplay};

/// 100% DPI 下通知区域的图标边长。
pub const BASE_SIZE: u32 = 16;

/// 拿不到显示器信息时用的边长。
///
/// 取 200% 那一档而不是 100%：猜小了会被系统放大（糊得最厉害），
/// 猜大了只是缩小（还能看）。不确定时往清晰的方向偏。
pub const FALLBACK_SIZE: u32 = BASE_SIZE * 2;

/// 按显示器缩放倍率算出通知区域实际要的边长。
///
/// Windows 的缩放档位不止 100/150/200，还有 125、175 以及自定义值，
/// 因此这里算而不是查表。
pub fn size_for_scale(scale: f64) -> u32 {
    if !scale.is_finite() || scale <= 0.0 {
        return FALLBACK_SIZE;
    }
    ((BASE_SIZE as f64 * scale).round() as u32).clamp(BASE_SIZE, 64)
}

/// 一张图标的几何。全部按边长成比例，因此换尺寸不需要再调一遍参数。
struct Geometry {
    size: usize,
    center: f32,
    outer: f32,
    inner: f32,
    /// 5×7 点阵放大的**整数**倍率。
    ///
    /// 必须是整数：分数倍率会让笔画宽度在 1 和 2 像素之间跳，
    /// 那正是要避免的糊。
    glyph_scale: usize,
}

impl Geometry {
    fn new(size: u32) -> Self {
        let size = size.max(BASE_SIZE) as usize;
        let f = size as f32;
        let inner = f * 0.36;

        // 字形的外接矩形是 5S×7S，对角线的一半是 S·√74/2 ≈ 4.301·S。
        // 让它落在内圈之内，字与环就不会糊在一起。
        let glyph_scale = ((inner / 4.301) as usize).max(1);

        Self {
            size,
            center: (f - 1.0) / 2.0,
            outer: f * 0.48,
            inner,
            glyph_scale,
        }
    }
}

/// 5×7 点阵字形。每个 u8 是一行的低 5 位，从左到右。
///
/// 只收录 [`Summary::glyph`] 可能产出的字符：0-9、`—`、`!`、`?`、`F`。
fn glyph_bitmap(c: &str) -> [u8; 7] {
    match c {
        // 带斜杠的零。**别把斜杠删掉**——它不是装饰。
        //
        // 这里的数字是十位：0 表示用了 0–9%，8 表示用了 80–89%。而 5×7 点阵
        // 的 "0" 与 "8" 只差中间一行，16×16 图标缩到通知区域里那一行几乎看不见，
        // 于是「几乎没用」和「快用完了」长得一模一样。斜杠把两者拉开。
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

/// 这个字形是不是一个**读数**。
///
/// 关掉百分比显示时不画读数，但 `?` `!` `—` 照画——它们说的是
/// 「有问题 / 没数据 / 没配置」，用户关掉的是「我用了多少」，不是
/// 「这东西是不是坏的」。把后者一起藏掉就成了 §4.4 说的「看起来一切正常」。
fn is_reading(glyph: &str) -> bool {
    matches!(
        glyph,
        // F = 用尽，同样是读数。
        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "F"
    )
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

/// 画出图标，返回 `size × size` 的 RGBA 像素。
pub fn render(summary: &Summary, size: u32, mode: TrayDisplay) -> Vec<u8> {
    debug_assert_ne!(
        mode,
        TrayDisplay::AppIcon,
        "软件图标由桌面外壳直接使用打包资源"
    );
    let g = Geometry::new(size);
    let mut px = vec![0u8; g.size * g.size * 4];
    let (ring_color, glyph_color) = colors(summary.state);

    // 已用比例决定环画多长。没有数值时画整圈轨道色——
    // 空环表示「没有数据」，与「0%」（会画出一段极短的彩色弧）不同。
    //
    // 仅状态图标模式下整圈都用状态色：这个模式里环不表示任何比例，
    // 它只是状态的载体。
    let fraction = match mode {
        TrayDisplay::Percent => summary.used_percent.map(|p| p as f32 / 100.0),
        TrayDisplay::AppIcon | TrayDisplay::StatusOnly => Some(1.0),
    };

    for y in 0..g.size {
        for x in 0..g.size {
            let dx = x as f32 - g.center;
            let dy = y as f32 - g.center;
            let dist = (dx * dx + dy * dy).sqrt();

            // 一像素软过渡，否则圆环边缘锯齿明显。
            let alpha =
                ((g.outer - dist).clamp(0.0, 1.0) * (dist - g.inner).clamp(0.0, 1.0)).min(1.0);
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
            put(&mut px, &g, x, y, color, alpha);
        }
    }

    let glyph = summary.glyph();
    if mode == TrayDisplay::Percent || !is_reading(glyph) {
        draw_glyph(&mut px, &g, glyph, glyph_color);
    }
    px
}

/// 把 5×7 字形按整数倍放大画在中心。
fn draw_glyph(px: &mut [u8], g: &Geometry, glyph: &str, color: Rgb) {
    let scale = g.glyph_scale;
    let bitmap = glyph_bitmap(glyph);
    let x0 = (g.size - 5 * scale) / 2;
    let y0 = (g.size - 7 * scale) / 2;

    for (row, bits) in bitmap.iter().enumerate() {
        for col in 0..5 {
            // 高位在左：第 0 列对应 bit 4。
            if bits & (1 << (4 - col)) == 0 {
                continue;
            }
            for dy in 0..scale {
                for dx in 0..scale {
                    put(
                        px,
                        g,
                        x0 + col * scale + dx,
                        y0 + row * scale + dy,
                        color,
                        1.0,
                    );
                }
            }
        }
    }
}

fn put(px: &mut [u8], g: &Geometry, x: usize, y: usize, color: Rgb, alpha: f32) {
    if x >= g.size || y >= g.size {
        return;
    }
    let o = (y * g.size + x) * 4;
    px[o] = color[0];
    px[o + 1] = color[1];
    px[o + 2] = color[2];
    // 取较大值：字形画在环上时不该被环的半透明边缘冲淡。
    px[o + 3] = px[o + 3].max((alpha * 255.0) as u8);
}

#[cfg(test)]
mod tests {
    use quota_core::{summary::Summary, SummaryState};

    use super::*;

    /// Windows 上会真实出现的四档：100% / 125% / 150% / 200%。
    const DPI_SIZES: [u32; 4] = [16, 20, 24, 32];

    fn summary(state: SummaryState, percent: Option<u8>) -> Summary {
        Summary {
            state,
            provider: None,
            used_percent: percent,
            tooltip_lines: Vec::new(),
        }
    }

    fn pct(s: &Summary, size: u32) -> Vec<u8> {
        render(s, size, TrayDisplay::Percent)
    }

    fn opaque_pixels(px: &[u8]) -> usize {
        px.chunks_exact(4).filter(|p| p[3] > 0).count()
    }

    #[test]
    fn 输出尺寸随请求变化() {
        for size in DPI_SIZES {
            let px = pct(&summary(SummaryState::Ok, Some(50)), size);
            assert_eq!(px.len(), (size * size * 4) as usize, "{size}px");
        }
    }

    #[test]
    fn 缩放倍率映射到通知区域的实际尺寸() {
        assert_eq!(size_for_scale(1.0), 16);
        assert_eq!(size_for_scale(1.25), 20);
        assert_eq!(size_for_scale(1.5), 24);
        assert_eq!(size_for_scale(1.75), 28);
        assert_eq!(size_for_scale(2.0), 32);
        // 拿不到显示器信息时不能算出 0 或负数尺寸。
        assert_eq!(size_for_scale(0.0), FALLBACK_SIZE);
        assert_eq!(size_for_scale(f64::NAN), FALLBACK_SIZE);
        // 极端缩放也要落在能画的范围内。
        assert!((16..=64).contains(&size_for_scale(100.0)));
    }

    #[test]
    fn 各状态在各尺寸下都画得出可见内容() {
        // 空图标会被当成「程序坏了」，任何状态、任何 DPI 都必须有东西。
        for size in DPI_SIZES {
            for state in [
                SummaryState::Ok,
                SummaryState::Stale,
                SummaryState::Failed,
                SummaryState::NotConfigured,
            ] {
                let px = pct(&summary(state, Some(50)), size);
                let n = opaque_pixels(&px);
                assert!(
                    n > (size * size / 8) as usize,
                    "{state:?} 在 {size}px 下几乎是空的（{n} 像素）"
                );
            }
        }
    }

    #[test]
    fn 失败与正常的配色不同() {
        // 光靠字符区分不够——一眼扫过去时颜色比字形先被看到。
        let ok = pct(&summary(SummaryState::Ok, Some(50)), 32);
        let failed = pct(&summary(SummaryState::Failed, None), 32);
        assert_ne!(ok, failed);
    }

    #[test]
    fn 无数值时不画彩色弧() {
        // 这是 §4.4 在像素上的落地：0% 会画出一小段彩色，
        // 「没有数据」必须是整圈轨道色，两者不能长得像。
        for size in DPI_SIZES {
            let none = pct(&summary(SummaryState::Ok, None), size);
            let zero = pct(&summary(SummaryState::Ok, Some(0)), size);
            let full = pct(&summary(SummaryState::Ok, Some(100)), size);

            assert_ne!(none, full, "{size}px：没有数据不该画成满环");
            // 0% 与「没有数据」的环都几乎全是轨道色，但字形不同（"0" vs "?"）。
            assert_ne!(none, zero, "{size}px：0% 与不可得必须能分辨");
        }
    }

    #[test]
    fn 百分比越大彩色像素越多() {
        let count = |p: u8| {
            pct(&summary(SummaryState::Ok, Some(p)), 32)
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

    #[test]
    fn 字形不会随dpi变小() {
        // 用户调高缩放是为了让东西变大。字形的绝对像素数只能增不能减。
        let mut last = 0;
        for size in DPI_SIZES {
            let g = Geometry::new(size);
            let area = g.glyph_scale * g.glyph_scale;
            assert!(area >= last, "{size}px 的字形比更低 DPI 还小");
            last = area;
        }
        // 200% 下必须真的比 100% 大，否则等于没做这件事。
        assert!(Geometry::new(32).glyph_scale > Geometry::new(16).glyph_scale);
    }

    #[test]
    fn 字形外接框落在内圈之内() {
        // 挡住的是「字压到环上」这种明显的失败。注意它**不**保证字与环之间
        // 有肉眼可见的间隙：环的内缘还有 1 像素抗锯齿过渡，150% 与 200% 下
        // 字形的四角与环实际上是贴着的。
        //
        // 贴着可以接受，这一条是照着 target/tray-preview/sheet-percent.png
        // 逐格看过之后定的：四角贴边不影响辨认，而为了留出那 1 像素间隙
        // 就得把 150% 的字形砍回 5×7，那是实打实地更难认。
        for size in DPI_SIZES {
            let g = Geometry::new(size);
            let half_diag = (g.glyph_scale as f32) * 4.301;
            assert!(
                half_diag <= g.inner,
                "{size}px：字形对角 {half_diag:.2} 超出内圈 {:.2}",
                g.inner
            );
        }
    }
}

/// 「按目标尺寸画」到底值不值——用像素说话。
#[cfg(test)]
mod dpi_tests {
    use super::tests_support::*;
    use super::*;
    use quota_core::{Summary, SummaryState};

    fn digit(percent: u8) -> Summary {
        Summary {
            state: SummaryState::Ok,
            provider: None,
            used_percent: Some(percent),
            tooltip_lines: Vec::new(),
        }
    }

    /// 字形笔画有多「实」：内圈里画出来的像素中，完全不透明的占多少。
    ///
    /// 直接按目标尺寸画时字形每个像素都是 alpha=255，这个值应当是 1.0。
    /// 被重采样过的图里笔画会摊成半透明，值随之下降——这就是「糊」。
    fn glyph_solidity(px: &[u8], size: u32) -> f32 {
        let g = Geometry::new(size);
        let (mut ink, mut solid) = (0u32, 0u32);
        for y in 0..g.size {
            for x in 0..g.size {
                let d = ((x as f32 - g.center).powi(2) + (y as f32 - g.center).powi(2)).sqrt();
                // 只看内圈，把环排除掉——环本来就有抗锯齿的软边。
                if d >= g.inner {
                    continue;
                }
                let a = px[(y * g.size + x) * 4 + 3];
                if a > 0 {
                    ink += 1;
                    if a >= 230 {
                        solid += 1;
                    }
                }
            }
        }
        if ink == 0 {
            return 0.0;
        }
        solid as f32 / ink as f32
    }

    #[test]
    fn 图标按目标尺寸直接画比缩放更清晰() {
        // 125% 与 150% 是 20/32 = 0.625、24/32 = 0.75，非整数倍缩放，
        // 1 像素的笔画一定会被摊开。这两档是这次改动的正当理由。
        for size in [20u32, 24] {
            let native = glyph_solidity(&render(&digit(70), size, TrayDisplay::Percent), size);
            let scaled = glyph_solidity(
                &box_downscale(&render(&digit(70), 32, TrayDisplay::Percent), 32, size),
                size,
            );

            assert!(
                native > 0.99,
                "{size}px 直接画出来的字形本就该是实心的，实测 {native:.2}"
            );
            assert!(
                scaled < 0.75,
                "{size}px 缩放后的字形若也是实心的，这次改动就没必要了，实测 {scaled:.2}"
            );
        }
    }

    #[test]
    fn 连整数倍缩放也保不住字形() {
        // 本来以为 32→16 是干净的 2:1，缩放不会毁字形，写这条测试是想
        // 说明「按尺寸画」只赢在 125%/150% 两档、别夸大收益。结果它挂了。
        //
        // 原因是字形起点算出来是奇数：32px 图上 5×7 放大 2 倍是 10×14，
        // 居中后 x0 = (32-10)/2 = 11、y0 = (32-14)/2 = 9。于是每个目标像素
        // 都横跨两行/两列源像素，**没有一个**能落在纯笔画上。
        //
        // 换句话说 2:1 也照糊。字形能否对齐取决于「图标边长 − 字形边长」
        // 是不是 4 的倍数，这是个没人会去维护的巧合。
        let scaled = glyph_solidity(
            &box_downscale(&render(&digit(70), 32, TrayDisplay::Percent), 32, 16),
            16,
        );
        assert!(
            scaled < 0.1,
            "若 2:1 缩放能保住字形，这条注释的结论就得重写，实测 {scaled:.2}"
        );

        // 而直接按 16px 画出来的字形是完全实心的。
        let native = glyph_solidity(&render(&digit(70), 16, TrayDisplay::Percent), 16);
        assert!(native > 0.99, "16px 直接画应当是实心的，实测 {native:.2}");
    }
}

#[cfg(test)]
mod tests_support {
    /// 箱式滤波缩放，用来模拟系统缩放图标时会发生什么。
    ///
    /// Windows 具体用哪种滤波不由我们决定，也无从断言。这里取箱式滤波
    /// 只是要说明一件与滤波器无关的事：**任何**重采样都会把 1 像素的
    /// 笔画摊成半透明。箱式滤波已经算温和的了。
    pub fn box_downscale(src: &[u8], from: u32, to: u32) -> Vec<u8> {
        let (from, to) = (from as usize, to as usize);
        let mut out = vec![0u8; to * to * 4];
        let ratio = from as f32 / to as f32;

        for y in 0..to {
            for x in 0..to {
                let (x0, x1) = (
                    (x as f32 * ratio) as usize,
                    ((x + 1) as f32 * ratio) as usize,
                );
                let (y0, y1) = (
                    (y as f32 * ratio) as usize,
                    ((y + 1) as f32 * ratio) as usize,
                );
                let mut acc = [0f32; 4];
                let mut n = 0f32;
                for sy in y0..y1.max(y0 + 1).min(from) {
                    for sx in x0..x1.max(x0 + 1).min(from) {
                        let o = (sy * from + sx) * 4;
                        for c in 0..4 {
                            acc[c] += src[o + c] as f32;
                        }
                        n += 1.0;
                    }
                }
                let o = (y * to + x) * 4;
                for c in 0..4 {
                    out[o + c] = (acc[c] / n.max(1.0)) as u8;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod display_mode_tests {
    use super::*;
    use quota_core::{Summary, SummaryState};

    fn s(state: SummaryState, percent: Option<u8>) -> Summary {
        Summary {
            state,
            provider: None,
            used_percent: percent,
            tooltip_lines: Vec::new(),
        }
    }

    /// 内圈里有没有画东西——即有没有字形。
    fn has_glyph(px: &[u8], size: u32) -> bool {
        let g = Geometry::new(size);
        (0..g.size).any(|y| {
            (0..g.size).any(|x| {
                let d = ((x as f32 - g.center).powi(2) + (y as f32 - g.center).powi(2)).sqrt();
                d < g.inner - 1.0 && px[(y * g.size + x) * 4 + 3] > 0
            })
        })
    }

    #[test]
    fn 仅状态图标模式不显示读数() {
        for p in [0u8, 37, 100] {
            let px = render(&s(SummaryState::Ok, Some(p)), 32, TrayDisplay::StatusOnly);
            assert!(!has_glyph(&px, 32), "{p}% 仍然把读数画了出来");
        }
    }

    #[test]
    fn 仅状态图标模式仍然显示故障() {
        // 用户关掉的是「我用了多少」，不是「这东西是不是坏的」（§4.4）。
        for state in [SummaryState::Failed, SummaryState::NotConfigured] {
            let px = render(&s(state, None), 32, TrayDisplay::StatusOnly);
            assert!(has_glyph(&px, 32), "{state:?} 的警示被一起藏掉了");
        }
        // 「有数据但算不出百分比」同样是必须说出来的情况。
        let unknown = render(&s(SummaryState::Ok, None), 32, TrayDisplay::StatusOnly);
        assert!(has_glyph(&unknown, 32), "算不出百分比时不能装作没事");
    }

    #[test]
    fn 仅状态图标模式下不同状态依然可分辨() {
        let px = |st| render(&s(st, Some(50)), 32, TrayDisplay::StatusOnly);
        assert_ne!(px(SummaryState::Ok), px(SummaryState::Stale));
        assert_ne!(px(SummaryState::Ok), px(SummaryState::Failed));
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
        let g = Geometry::new(32);
        let px = render(&s, 32, TrayDisplay::Percent);
        let mut n = 0;
        for y in 0..g.size {
            for x in 0..g.size {
                let d = ((x as f32 - g.center).powi(2) + (y as f32 - g.center).powi(2)).sqrt();
                if d < g.inner {
                    continue;
                }
                let o = (y * g.size + x) * 4;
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
