# Taskbar dual-ring visual QA

- Source visual truth: `C:\Users\WEIJIA~1\AppData\Local\Temp\codex-clipboard-ebe573c9-6ba6-4a35-980d-49a77dc6a46b.png`
- Implementation screenshot: `E:\tccx\QuotaDock-win-work\design\qa\taskbar-rings-compact-344-v7.png`
- Combined comparison: `E:\tccx\QuotaDock-win-work\design\qa\taskbar-rings-compact-344-comparison.png`
- Source pixels: 448 × 93
- Implementation pixels / native window: 344 × 40 at Windows taskbar position `(1290, 1040)`
- Density normalization: implementation was inspected at native size and at 4× nearest layout scale in the combined comparison; the concept mock is not a 40 px Windows viewport, so proportions were compared component-by-component rather than by uniform whole-image scaling.
- State: all three providers enabled; Kimi 5h 0%, 7d 100%; DeepSeek balance ¥18.84; Zhipu 5h 0%, 7d 1%.

## Full-view comparison

The implementation preserves the reference hierarchy while addressing the annotated excess space: Kimi and Zhipu use a provider icon inside two concentric usage rings, DeepSeek uses a haloed balance icon, every quota row uses the compact `5h : 0%` form, and providers are separated by centered white dividers. The native strip shrank from 422 px to 364 px without changing its 40 px height.

## Focused-region comparison

The implementation crop was enlarged 4× in the combined image so ring order, stroke colors, provider icon masks, divider height, and tabular number alignment could be judged. A separate crop was not needed because the native implementation is itself only 422 × 40 and the enlarged full component keeps every critical detail readable.

## Required fidelity surfaces

- Fonts and typography: native Segoe UI / Microsoft YaHei at 12 px remains readable at taskbar height; labels and percentages use aligned tabular numerals. The concept's larger display type is intentionally reduced for the fixed 40 px viewport.
- Spacing and layout rhythm: rings fill 36 of 40 px, value rows are 16 px high, and 24 px centered dividers leave breathing room above and below. Provider widths remain within the notification-area budget.
- Colors and visual tokens: ring/dot colors reuse the existing used-quota thresholds—cyan below 70%, amber from 70%, red from 90%; unavailable values use the muted track color.
- Image quality and asset fidelity: Kimi, DeepSeek, and Zhipu use the existing user-supplied provider image assets. DeepSeek therefore retains its previously approved rounded white tile rather than replacing it with a drawn approximation.
- Copy and content: labels remain `5h`, `7d`, `余额`, percentages, and the currency amount. Tooltip reset-time behavior is unchanged.

## Comparison history

### Pass 1 — blocked

- [P1] Ring semantics were reversed. The reference places 7d on the outer ring and 5h on the inner ring, while the first implementation used the opposite order.
  - Fix: swapped the quota inputs so radius 17 is 7d and radius 13 is 5h; added a frontend assertion for outer amber / inner cyan with the fixture data.
- [P2] Provider dividers ran almost the full 40 px height and looked heavier than the centered dividers in the reference.
  - Fix: replaced the full-height border in ring mode with a 24 px centered divider.

### Pass 2 — passed

Post-fix evidence is `taskbar-rings-implementation-v2.png` and the combined comparison. No actionable P0, P1, or P2 differences remain. Current-data percentages intentionally differ from the concept data.

### Pass 3 — compactness refinement passed

- [P2] The annotated red regions showed excessive trailing space before dividers and at the right edge.
  - Fix: quota columns changed from 148 px to 125 px, the balance column from 116 px to 104 px, horizontal padding from 8 px to 6 px, and icon-to-value gaps from 7 px to 4 px.
- [P2] The annotated green regions showed an ambiguous gap between the window label and percentage.
  - Fix: each quota row now renders an explicit colon and uses a compact four-column grid, producing `5h : 0%` and `7d : 100%`.

Post-fix evidence is `taskbar-rings-compact-v3.png` and `taskbar-rings-compact-comparison.png`. The previously marked empty regions are removed, text remains readable, and no content clips at 100%.

### Pass 4 — colon spacing refinement passed

- [P2] Literal spaces and right-aligned short percentages left a visible gap around the colon.
  - Fix: removed the literal spaces, collapsed the label/colon/value grid gaps to zero, retained a separate 4 px dot-to-label gap, and left-aligned percentage text.

Post-fix evidence is `taskbar-rings-no-colon-spaces-v5.png`. Both DOM text and visible output now read `5h:0%` / `7d:100%`.

### Pass 5 — DPI-relative optical spacing passed

- [P3] A normal half-width space was visually too wide at the 12 px taskbar font size.
  - Fix: kept the DOM text free of whitespace and added `0.1em` optical padding only to the colon's right side. The gap now scales with the taskbar font and Windows DPI.

Post-fix evidence is `taskbar-rings-colon-01em-v6.png`; labels remain unclipped at both `0%` and `100%`.

### Pass 6 — trailing-space compression passed

- [P2] The latest red annotations showed the quota columns still retained excessive trailing space before a divider and at the strip's right edge.
  - Fix: reduced each quota provider column from 125 px to 115 px and ring-mode right padding from 6 px to 2 px. The DeepSeek column and legacy bar mode were left unchanged.

Post-fix evidence is `taskbar-rings-compact-344-v7.png` and `taskbar-rings-compact-344-comparison.png`. The native strip shrank from 364 × 40 to 344 × 40, all values remain visible, and the divider spacing stays distinct.

## Verification

- Native fixed-strip acceptance: passed; visible 344 × 40 strip, intersects the Windows taskbar, and remains owned by the taskbar window.
- Primary interaction: the settings model exposes `横向血条` and `双层圆环`; changing the style calls the persisted Tauri command and immediately resynchronizes native width.
- Browser console: not applicable to this native Tauri taskbar window. TypeScript build and Vitest completed without errors.

final result: passed
