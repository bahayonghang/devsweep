---
version: alpha
name: 轻盈毛玻璃
description: "轻盈毛玻璃 is airy frosted glass: a light field, white paper, and two semantic colors, one for input and one for output, in a colourway picked for the project."
colors:
  field-start: "#E7F6F1"
  field-end: "#EDE7F8"
  blob-start: "#CDEEE2"
  blob-end: "#DCD8F6"
  blob-mid: "#D8EBF6"
  sheet: "rgba(255,255,255,0.62)"
  sheet-solid: "rgba(255,255,255,0.96)"
  sheet-edge: "rgba(255,255,255,0.70)"
  overlay: "rgba(255,255,255,0.82)"
  well: "rgba(36,48,58,0.04)"
  control-fill: "rgba(36,48,58,0.08)"
  control-edge: "rgba(36,48,58,0.54)"
  on-input: "#FFFFFF"
  ink: "#24303A"
  muted: "#5C6B76"
  input: "#187A56"
  input-wash: "#E7F7F0"
  output: "#6D4BD6"
  output-wash: "#F3EEFC"
  field-start-dark: "#0F1B1F"
  field-end-dark: "#18172B"
  blob-start-dark: "#12302A"
  blob-end-dark: "#2A2550"
  blob-mid-dark: "#142536"
  sheet-dark: "rgba(28,37,48,0.60)"
  sheet-solid-dark: "rgba(28,37,48,0.96)"
  sheet-edge-dark: "rgba(255,255,255,0.08)"
  overlay-dark: "rgba(30,40,52,0.84)"
  well-dark: "rgba(231,237,243,0.04)"
  control-fill-dark: "rgba(231,237,243,0.08)"
  control-edge-dark: "rgba(255,255,255,0.36)"
  on-input-dark: "#1C2530"
  ink-dark: "#E7EDF3"
  muted-dark: "#A3AFBD"
  input-dark: "#5FD6A8"
  input-wash-dark: "#243B31"
  output-dark: "#B3A8FF"
  output-wash-dark: "#353346"
typography:
  display-num:
    fontFamily: 'Figtree, "PingFang SC", "Noto Sans SC", sans-serif'
    fontSize: 32px
    fontWeight: 700
    letterSpacing: -0.02em
    fontVariantNumeric: tabular-nums
  title:
    fontFamily: 'Figtree, "PingFang SC", "Noto Sans SC", sans-serif'
    fontSize: 16px
    fontWeight: 650
    letterSpacing: 0
  body:
    fontFamily: 'Figtree, "PingFang SC", "Noto Sans SC", sans-serif'
    fontSize: 14px
    fontWeight: 400
    lineHeight: 1.7
    letterSpacing: 0
  meta:
    fontFamily: 'Figtree, "PingFang SC", "Noto Sans SC", sans-serif'
    fontSize: 12px
    fontWeight: 400
    letterSpacing: 0
rounded:
  check: 4px
  control: 12px
  image: 12px
  well: 16px
  sheet: 20px
  pill: 999px
spacing:
  min: 8px
  sm: 12px
  md: 16px
  lg: 24px
  xl: 32px
  xxl: 48px
material:
  field-angle: 160deg
  blob-opacity: 0.70
  blob-fade: 70%
  blob-max: 3
  overlay-blur: 20px
  overlay-blur-min: 16px
  overlay-blur-max: 24px
  overlay-saturate: 1.15
  backdrop-max: 6
elevation:
  sheet-highlight: "inset 0 1px 0 rgba(255,255,255,0.55)"
  sheet-shadow: "0 12px 40px -16px rgba(30,60,90,0.14)"
  overlay-highlight: "inset 0 1px 0 rgba(255,255,255,0.65)"
  overlay-shadow: "0 24px 64px -24px rgba(30,60,90,0.22)"
  sheet-highlight-dark: "inset 0 1px 0 rgba(255,255,255,0.06)"
  sheet-shadow-dark: "0 12px 40px -16px rgba(0,0,0,0.45)"
  overlay-highlight-dark: "inset 0 1px 0 rgba(255,255,255,0.08)"
  overlay-shadow-dark: "0 24px 64px -24px rgba(0,0,0,0.60)"
motion:
  press-scale: 0.98
  press-duration: 120ms
---
<!-- design-atlas: entry=style:airy-glass; source=first-party; license=MIT -->
<!-- palette: mint; reason: explicit --palette mint -->

## Overview

轻盈毛玻璃 is airy frosted glass for a workbench, and it holds with no blur at all. It has four layers: the field, paper, wells, and overlays. The field is bright, low-chroma air: a gradient from `{colors.field-start}` to `{colors.field-end}`, with up to three soft blobs on it. Translucent white paper floats on the field, and the field shows between the papers and at the window edge. Read status, then the number, then the action. There is no marketing hero.

语义色只有两个. `{colors.input}` means input or completion. `{colors.output}` means output. Text sits on paper or on a well. `{colors.ink}` may also sit directly on the field, for example as a page title.

Blur is not the material. Paper, wells, and the field never blur. This file does not define a component library. Do not import the glassmorphism palette, fonts, or radii.

The file carries two groups, light and dark. The sections below describe the light group, and Dark Group describes the dark one. A token whose name ends in `-dark` replaces the token of the same name without the suffix. Follow the system appearance, and let an explicit choice by the user win over it.

## Colourway

The colourway is a dial. `apply` sets it from the project: an accent token the project already has, then the project content, then the default. The roles, the material, and the contrast gates are the same in every colourway. Only the hex values below change: nine in the light group and nine in the dark group.

<!-- palette:begin colourway -->
Colourway: `mint` (薄荷 → 薰衣草 / mint to lavender).

- Field: `#E7F6F1` to `#EDE7F8`.
- Blobs: `#CDEEE2`, `#DCD8F6`, `#D8EBF6`, each at opacity 0.70.
- Input: `#187A56` on `#E7F7F0`.
- Output: `#6D4BD6` on `#F3EEFC`.
- Other colourways: `mint`, `sky`, `apricot`, `slate`, or `hue:<0-359>`.
<!-- palette:end colourway -->

<!-- palette:begin colourway-dark -->
Dark group of `mint`.

- Field: `#0F1B1F` to `#18172B`.
- Blobs: `#12302A`, `#2A2550`, `#142536`, each at opacity 0.70.
- Input: `#5FD6A8` on `#243B31`.
- Output: `#B3A8FF` on `#353346`.
<!-- palette:end colourway-dark -->

To switch, rerun `apply --force --palette <preset|hue:N>`. It rewrites both groups together. Do not edit one hex by hand. The contrast tables under Accessibility are measured for this colourway only.

## Colors

Field, the bottom layer:

- `{colors.field-start}` (`#E7F6F1`) to `{colors.field-end}` (`#EDE7F8`), about 160deg. Both ends stay low-chroma (OKLCH C at most 0.03) in every colourway.
- At most 3 blobs: `{colors.blob-start}` (`#CDEEE2`), `{colors.blob-end}` (`#DCD8F6`), and `{colors.blob-mid}` (`#D8EBF6`), each at opacity 0.70 (`{material.blob-opacity}`).
- A blob is a radial falloff: its color at the center, transparent at 70% of the radius (`{material.blob-fade}`). Draw the falloff as a radial gradient, or as an image of one where the stack has no radial gradient. Do not use a blur filter for it.
- Put `{colors.blob-start}` near the corner where the field starts, `{colors.blob-end}` near the corner where it ends, and `{colors.blob-mid}` near a third corner. Each blob is about a third to a half of the window wide.

Paper, for the sidebar and for cards. Paper does not blur:

- Fill `{colors.sheet}` (`rgba(255,255,255,0.62)`).
- 1px edge `{colors.sheet-edge}` (`rgba(255,255,255,0.70)`). This is a light edge, not an opaque fence, and not a control boundary.
- A 1px highlight along the top, inside the edge: `{elevation.sheet-highlight}`.
- One soft shadow with a negative spread: `{elevation.sheet-shadow}`.

Paper and the field have almost the same lightness. The Accessibility table reports the ratio. The layers separate through the blobs that show between the papers, the white edge, the highlight, and the shadow. They do not separate through a lighter or darker fill.

Wells are flat fills inside paper. A well does not blur and has no gray outline:

- `{colors.input-wash}` (`#E7F7F0`) is the input and completion well.
- `{colors.output-wash}` (`#F3EEFC`) is the output well.
- `{colors.well}` (`rgba(36,48,58,0.04)`) is the neutral well: `{colors.ink}` at low opacity over paper.

Overlays are popovers, menus, dialogs, and sticky bars:

- Fill `{colors.overlay}` (`rgba(255,255,255,0.82)`), the same 1px `{colors.sheet-edge}`, the highlight `{elevation.overlay-highlight}`, and one heavier shadow, `{elevation.overlay-shadow}`.
- An overlay may blur only when content scrolls beneath it. Then the overlay takes `backdrop-filter: blur(20px) saturate(1.15)`. The allowed overlay blur is 16px to 24px. The default is 20px. Saturation stays 1.15.
- Where the stack has no backdrop blur, raise the overlay fill to `{colors.sheet-solid}` (`rgba(255,255,255,0.96)`).

Controls:

- `{colors.control-edge}` (`rgba(36,48,58,0.54)`) is the 1px boundary of inputs, checkboxes, radios, and switches.
- `{colors.control-fill}` (`rgba(36,48,58,0.08)`) fills a secondary button, a neutral tag, and the track of a segmented control. Its label is `{colors.ink}`.
- `{colors.on-input}` (`#FFFFFF`) is the label, the check mark, and the switch thumb on a `{colors.input}` fill.

Text:

- `{colors.ink}` (`#24303A`) for titles and body. It is the same neutral in every colourway. It sits on paper, on a well, on `{colors.control-fill}`, or directly on the field.
- `{colors.muted}` (`#5C6B76`) for 12px secondary text. It is also fixed. It sits on paper or on a well. The Accessibility table says whether this colourway lets it sit on the field.
- `{colors.input}` (`#187A56`) for input, completion, links, and the focus ring. It sits on paper or on `{colors.input-wash}`.
- `{colors.output}` (`#6D4BD6`) for output and secondary figures. It sits on paper or on `{colors.output-wash}`.

减少透明度时 (`prefers-reduced-transparency: reduce`),以及系统高对比度时,纸和浮层都改为 `{colors.sheet-solid}` (`rgba(255,255,255,0.96)`),浮层不再模糊. 保持同一色相,只提高不透明度. 纸的填充是 0.62. 轻来自底场的色斑、纸之间露出的底场、白描边、内高光和柔影,不来自模糊.

## Dark Group

The dark group is the same material with the lightness turned over: a dark field, dark paper, and light text. Paper and the field still have almost the same lightness, and the layers still separate through the blobs, the edge, the highlight, and the shadow. Every rule in this file holds for the dark group unless this section changes it.

Use the dark group when the system appearance is dark (`prefers-color-scheme: dark`). An explicit choice by the user wins over the system appearance, in both directions. Typography, radii, spacing, `material`, and motion have no dark twin: both groups use the same values.

| Role | Light token | Dark token | Dark value |
| --- | --- | --- | --- |
| Field ends | `{colors.field-start}`, `{colors.field-end}` | `{colors.field-start-dark}`, `{colors.field-end-dark}` | `#0F1B1F`, `#18172B` |
| Blobs | `{colors.blob-start}`, `{colors.blob-end}`, `{colors.blob-mid}` | `{colors.blob-start-dark}`, `{colors.blob-end-dark}`, `{colors.blob-mid-dark}` | `#12302A`, `#2A2550`, `#142536` |
| Paper fill | `{colors.sheet}` | `{colors.sheet-dark}` | `rgba(28,37,48,0.60)` |
| Opaque fallback | `{colors.sheet-solid}` | `{colors.sheet-solid-dark}` | `rgba(28,37,48,0.96)` |
| Paper edge | `{colors.sheet-edge}` | `{colors.sheet-edge-dark}` | `rgba(255,255,255,0.08)` |
| Paper highlight | `{elevation.sheet-highlight}` | `{elevation.sheet-highlight-dark}` | `inset 0 1px 0 rgba(255,255,255,0.06)` |
| Paper shadow | `{elevation.sheet-shadow}` | `{elevation.sheet-shadow-dark}` | `0 12px 40px -16px rgba(0,0,0,0.45)` |
| Overlay fill | `{colors.overlay}` | `{colors.overlay-dark}` | `rgba(30,40,52,0.84)` |
| Overlay highlight | `{elevation.overlay-highlight}` | `{elevation.overlay-highlight-dark}` | `inset 0 1px 0 rgba(255,255,255,0.08)` |
| Overlay shadow | `{elevation.overlay-shadow}` | `{elevation.overlay-shadow-dark}` | `0 24px 64px -24px rgba(0,0,0,0.60)` |
| Neutral well | `{colors.well}` | `{colors.well-dark}` | `rgba(231,237,243,0.04)` |
| Control fill | `{colors.control-fill}` | `{colors.control-fill-dark}` | `rgba(231,237,243,0.08)` |
| Control boundary | `{colors.control-edge}` | `{colors.control-edge-dark}` | `rgba(255,255,255,0.36)` |
| Label on an input fill | `{colors.on-input}` | `{colors.on-input-dark}` | `#1C2530` |
| Text | `{colors.ink}` | `{colors.ink-dark}` | `#E7EDF3` |
| Secondary text | `{colors.muted}` | `{colors.muted-dark}` | `#A3AFBD` |
| Input and its well | `{colors.input}`, `{colors.input-wash}` | `{colors.input-dark}`, `{colors.input-wash-dark}` | `#5FD6A8`, `#243B31` |
| Output and its well | `{colors.output}`, `{colors.output-wash}` | `{colors.output-dark}`, `{colors.output-wash-dark}` | `#B3A8FF`, `#353346` |

What the dark group changes:

- Paper is `{colors.sheet-dark}`: a dark color of its own, at 0.60. It is not white at a low alpha. White at a low alpha only grays the field, and it leaves no color for the opaque fallback.
- The paper edge and the two highlights stay white, at a far lower alpha. The two shadows are black and heavier.
- Both field ends stay dark and low-chroma: OKLCH L at most 0.23, C at most 0.045. A blob is lighter than both ends, and a blob stays at C 0.08 or less.
- An overlay is lighter than paper, so it is the weaker surface for light text. The dark contrast table measures text and the control boundary on the worst overlay as well as on the worst paper.
- `{colors.well-dark}` is `{colors.ink-dark}` at 0.04 over paper. The two semantic wells are dark tints of their accent, a little lighter than the paper color.
- `{colors.input-dark}` and `{colors.output-dark}` are light enough to be text on dark paper. A fill of `{colors.input-dark}` takes a dark label, check mark, and switch thumb: `{colors.on-input-dark}`, which is the paper color.
- Under 减少透明度 and under system high contrast, paper and overlays use `{colors.sheet-solid-dark}`: the paper color at 0.96. An overlay with no backdrop blur uses it too.

The recipe below is written for an explicit dark choice: `data-theme="dark"` on the root. Bind the same values when `prefers-color-scheme: dark` matches and the root carries no `data-theme="light"`. Radii, the press scale, and the rule for which overlay may blur come from the light recipe under Elevation & Depth.

```css
:root[data-theme="dark"] .field {
  background:
    radial-gradient(42rem 32rem at 12% 6%, color-mix(in srgb, #12302A 70%, transparent), transparent 70%),
    radial-gradient(40rem 32rem at 92% 96%, color-mix(in srgb, #2A2550 70%, transparent), transparent 70%),
    radial-gradient(30rem 24rem at 82% 10%, color-mix(in srgb, #142536 70%, transparent), transparent 70%),
    linear-gradient(160deg, #0F1B1F, #18172B);
}
:root[data-theme="dark"] .sheet {
  background: rgba(28,37,48,0.60);
  border-color: rgba(255,255,255,0.08);
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.06), 0 12px 40px -16px rgba(0,0,0,0.45);
}
:root[data-theme="dark"] .well {
  background: rgba(231,237,243,0.04);
}
:root[data-theme="dark"] .overlay {
  background: rgba(30,40,52,0.84);
  border-color: rgba(255,255,255,0.08);
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.08), 0 24px 64px -24px rgba(0,0,0,0.60);
}
@supports not (backdrop-filter: blur(1px)) {
  :root[data-theme="dark"] .overlay {
    background: rgba(28,37,48,0.96);
  }
}
@media (prefers-reduced-transparency: reduce), (prefers-contrast: more) {
  :root[data-theme="dark"] .sheet,
  :root[data-theme="dark"] .overlay {
    background: rgba(28,37,48,0.96);
  }
}
```

## Typography

Family: `Figtree, "PingFang SC", "Noto Sans SC", sans-serif`. Do not use Inter, Plus Jakarta Sans, or DM Sans.

| Role | Token | Size | Weight | Notes |
| --- | --- | --- | --- | --- |
| Large numbers | `{typography.display-num}` | 32px | 700 | `tabular-nums`. Latin digits may use -0.02em |
| Title | `{typography.title}` | 16px | 650 | No negative tracking |
| Body | `{typography.body}` | 14px | 400 | Chinese running text line-height 1.7 |
| Secondary | `{typography.meta}` | 12px | 400 | Color `{colors.muted}` |

The -0.02em tracking belongs only to large Latin numerals. Chinese running text does not use negative letter-spacing.

## Layout

Spacing is 8 / 12 / 16 / 24 / 32 / 48 (`{spacing.min}` through `{spacing.xxl}`). The minimum gap is 8px.

At least two papers sit directly on the field, for example a sidebar and one or more cards. Leave the field visible between the papers and between a paper and the window edge: a gap of at least `{spacing.md}` (16px). Do not cover the window with one paper. Do not nest paper inside paper. Group content inside a paper with wells.

A page title may sit directly on the field in `{colors.ink}`.

Order on the workbench is status, number, action. Do not add a marketing hero.

When the paper padding is 8px, an inner image uses a 12px radius, because outer radius = inner radius + padding.

Icons are linear, about a 1.5px stroke, in `currentColor`. Do not add illustrated characters.

## Elevation & Depth

Depth has four sources: the field and its blobs showing between the papers, the white edge, the top highlight, and one soft shadow with a negative spread. Do not stack outer shadows or add a glow.

```css
.field {
  background:
    radial-gradient(42rem 32rem at 12% 6%, color-mix(in srgb, #CDEEE2 70%, transparent), transparent 70%),
    radial-gradient(40rem 32rem at 92% 96%, color-mix(in srgb, #DCD8F6 70%, transparent), transparent 70%),
    radial-gradient(30rem 24rem at 82% 10%, color-mix(in srgb, #D8EBF6 70%, transparent), transparent 70%),
    linear-gradient(160deg, #E7F6F1, #EDE7F8);
}
.sheet {
  background: rgba(255,255,255,0.62);
  border: 1px solid rgba(255,255,255,0.70);
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.55), 0 12px 40px -16px rgba(30,60,90,0.14);
  border-radius: 20px;
}
.well {
  background: rgba(36,48,58,0.04);
  border-radius: 16px;
}
.overlay {
  background: rgba(255,255,255,0.82);
  border: 1px solid rgba(255,255,255,0.70);
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.65), 0 24px 64px -24px rgba(30,60,90,0.22);
  border-radius: 16px;
}
.overlay.is-scrolled-under {
  backdrop-filter: blur(20px) saturate(1.15);
}
@supports not (backdrop-filter: blur(1px)) {
  .overlay {
    background: rgba(255,255,255,0.96);
  }
}
@media (prefers-reduced-transparency: reduce), (prefers-contrast: more) {
  .sheet,
  .overlay {
    background: rgba(255,255,255,0.96);
  }
  .overlay.is-scrolled-under {
    backdrop-filter: none;
  }
}
.sheet:active {
  transform: scale(0.98);
  transition: transform 120ms;
}
@media (prefers-reduced-motion: reduce) {
  .sheet:active {
    transform: none;
  }
}
```

The 1px border is the light edge only. CSS `border-style: solid` here only paints the translucent color. It is not an opaque fence and it is not the control boundary.

The inset highlight and the outer shadow are one `box-shadow` value in CSS. On a stack that draws them apart, keep the outer shadow outside the paper, so it does not darken the paper fill.

Pointer press uses `transform: scale(0.98)` for about 120ms, and animates `transform` only. Keyboard state changes do not animate. `prefers-reduced-motion: reduce` cancels the scale. Do not animate the overlay blur radius.

One viewport holds at most 6 overlays that use `backdrop-filter`. Do not nest paper inside paper. Paper, wells, list rows, and tables never blur.

## Shapes

| Token | Radius | Use |
| --- | --- | --- |
| `{rounded.check}` | 4px | Checkbox |
| `{rounded.control}` | 12px | Text input, textarea, select |
| `{rounded.image}` | 12px | Image inside paper when padding is 8px |
| `{rounded.well}` | 16px | Wells, popovers, menus |
| `{rounded.sheet}` | 20px | Paper, dialogs |
| `{rounded.pill}` | 999px | Buttons, tags, segmented controls, switches |

Buttons and tags are pills. Paper is 20px. With 8px padding, the inner image is 12px so that outer = inner + padding.

## Accessibility

Meet WCAG 2.2 AA on the worst specified background, not on an average of the field. The field has eight backgrounds: its two ends, and each blob at opacity 0.70 over each end. Paper is white 0.62 over one of them. A neutral well is `{colors.ink}` 0.04 over that paper. A row marked 最差 uses the background with the lowest ratio for that pair. Layers are mixed per sRGB channel, then WCAG 2.x relative luminance is used. An overlay is white 0.82 over the same backgrounds, which is lighter than paper, so text that passes on paper passes on an overlay.

These ratios were measured for this colourway. Do not replace them with a new calculation in this file. Change the colourway with `apply --force --palette`, which measures again.

<!-- palette:begin contrast -->
Inputs, checkboxes, radios, and switches draw their boundary in `{colors.control-edge}`. On the worst paper that edge is 3.17:1; the non-text minimum is 3:1. The 2px focus ring is `{colors.input}` (`#187A56`): 5.31:1 on white and 4.79:1 on the worst paper. The white paper edge on the field start is 1.11:1, so it cannot be a control boundary.

`{colors.ink}` may sit directly on the field: 10.19:1 on the worst blob. `{colors.muted}` on the field is 4.16:1 at worst, below 4.5:1, so secondary text stays on paper or a well in this colourway.

| 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- |
| `#24303A` | `#FFFFFF` | 13.47 | 4.5 | 正文,不透明回退 |
| `#24303A` | 白 0.62 叠 `#E7F6F1` | 12.97 | 4.5 | 正文,纸在底场起点上 |
| `#24303A` | 白 0.62 叠 `#EDE7F8` | 12.56 | 4.5 | 正文,纸在底场终点上 |
| `#5C6B76` | 白 0.62 叠 `#E7F6F1` | 5.29 | 4.5 | 次要文字,纸在底场起点上 |
| `#5C6B76` | 白 0.62 叠 `#EDE7F8` | 5.13 | 4.5 | 次要文字,纸在底场终点上 |
| `#24303A` | 白 0.62 叠 (`#DCD8F6` 0.70 叠 `#EDE7F8`) | 12.16 | 4.5 | 正文,最差的纸 |
| `#5C6B76` | 白 0.62 叠 (`#DCD8F6` 0.70 叠 `#EDE7F8`) | 4.96 | 4.5 | 次要文字,最差的纸 |
| `#5C6B76` | `#24303A` 0.04 叠 白 0.62 叠 (`#DCD8F6` 0.70 叠 `#EDE7F8`) | 4.62 | 4.5 | 次要文字,最差的纸上的中性内容块 |
| `#24303A` | `#DCD8F6` 0.70 叠 `#EDE7F8` | 10.19 | 4.5 | 正文直接落在底场上,最差的色斑 |
| `#5C6B76` | `#DCD8F6` 0.70 叠 `#EDE7F8` | 4.16 | 只报告 | 次要文字落在底场上,只报告,本色板不可 |
| `#24303A` 0.54 叠纸 | 白 0.62 叠 (`#DCD8F6` 0.70 叠 `#EDE7F8`) | 3.17 | 3 | 输入框、复选框、单选、开关的边界,最差的纸 |
| `#187A56` | `#E7F7F0` | 4.79 | 4.5 | 输入或完成,正文与大号数字 |
| `#187A56` | 白 0.62 叠 (`#DCD8F6` 0.70 叠 `#EDE7F8`) | 4.79 | 4.5 | 链接,最差的纸 |
| `#187A56` | `#FFFFFF` | 5.31 | 4.5 | 主要按钮上的白字,不透明回退上的链接 |
| `#6D4BD6` | `#F3EEFC` | 5.08 | 4.5 | 输出,正文与大号数字 |
| `#6D4BD6` | 白 0.62 叠 (`#DCD8F6` 0.70 叠 `#EDE7F8`) | 5.22 | 4.5 | 输出色的文字,最差的纸 |
| `#6D4BD6` | `#FFFFFF` | 5.79 | 4.5 | 输出色,不透明回退 |
| `#FFFFFF` | `#E7F6F1` | 1.11 | 只报告 | 白描边,不能当控件边界 |
| 白 0.62 叠 `#E7F6F1` | `#E7F6F1` | 1.07 | 只报告 | 纸与底场的明度比,只报告,层次不靠它 |
<!-- palette:end contrast -->

A lighter tint of `{colors.input}` or `{colors.output}` that falls under 4.5:1 on its well is not a token. Use the measured value and keep the well light.

### Dark group contrast

The dark group is measured the same way, on its own eight backgrounds. Paper is `{colors.sheet-dark}` over one of them, and a neutral well is `{colors.ink-dark}` 0.04 over that paper. An overlay is `{colors.overlay-dark}` over the same backgrounds. It is lighter than paper, so the text rows and the control boundary are measured on the worst overlay as well. The opaque fallback is the paper color.

<!-- palette:begin contrast-dark -->
In the dark group, inputs, checkboxes, radios, and switches draw their boundary in `{colors.control-edge-dark}`. That edge is 3.24:1 on the worst paper and 3.22:1 on the worst overlay; the non-text minimum is 3:1. The 2px focus ring is `{colors.input-dark}` (`#5FD6A8`): 8.55:1 on the worst paper and 8.31:1 on the worst overlay. The paper edge on the field start is 1.36:1, so it cannot be a control boundary.

`{colors.ink-dark}` may sit directly on the field: 12.86:1 on the worst blob. `{colors.muted-dark}` on the field is 6.81:1 at worst, so 12px secondary text may sit on the field in this colourway.

| 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- |
| `#E7EDF3` | `#1C2530` | 13.12 | 4.5 | 正文,不透明回退 |
| `#E7EDF3` | `#1C2530` 0.60 叠 `#0F1B1F` | 13.85 | 4.5 | 正文,纸在底场起点上 |
| `#E7EDF3` | `#1C2530` 0.60 叠 `#18172B` | 13.92 | 4.5 | 正文,纸在底场终点上 |
| `#A3AFBD` | `#1C2530` 0.60 叠 `#0F1B1F` | 7.33 | 4.5 | 次要文字,纸在底场起点上 |
| `#A3AFBD` | `#1C2530` 0.60 叠 `#18172B` | 7.37 | 4.5 | 次要文字,纸在底场终点上 |
| `#E7EDF3` | `#1C2530` 0.60 叠 (`#12302A` 0.70 叠 `#0F1B1F`) | 13.04 | 4.5 | 正文,最差的纸 |
| `#A3AFBD` | `#1C2530` 0.60 叠 (`#12302A` 0.70 叠 `#0F1B1F`) | 6.90 | 4.5 | 次要文字,最差的纸 |
| `#A3AFBD` | `#E7EDF3` 0.04 叠 `#1C2530` 0.60 叠 (`#12302A` 0.70 叠 `#0F1B1F`) | 6.21 | 4.5 | 次要文字,最差的纸上的中性内容块 |
| `#E7EDF3` | `#12302A` 0.70 叠 `#0F1B1F` | 12.86 | 4.5 | 正文直接落在底场上,最差的色斑 |
| `#A3AFBD` | `#12302A` 0.70 叠 `#0F1B1F` | 6.81 | 只报告 | 次要文字落在底场上,只报告,本色板可以 |
| 白 0.36 叠纸 | `#1C2530` 0.60 叠 (`#2A2550` 0.70 叠 `#18172B`) | 3.24 | 3 | 输入框、复选框、单选、开关的边界,最差的纸 |
| `#5FD6A8` | `#243B31` | 6.69 | 4.5 | 输入或完成,正文与大号数字 |
| `#5FD6A8` | `#1C2530` 0.60 叠 (`#12302A` 0.70 叠 `#0F1B1F`) | 8.55 | 4.5 | 链接,最差的纸 |
| `#5FD6A8` | `#1C2530` | 8.60 | 4.5 | 主要按钮上的深色字,不透明回退上的链接 |
| `#B3A8FF` | `#353346` | 5.81 | 4.5 | 输出,正文与大号数字 |
| `#B3A8FF` | `#1C2530` 0.60 叠 (`#12302A` 0.70 叠 `#0F1B1F`) | 7.30 | 4.5 | 输出色的文字,最差的纸 |
| `#B3A8FF` | `#1C2530` | 7.34 | 4.5 | 输出色,不透明回退 |
| 白 0.08 叠纸 | `#0F1B1F` | 1.36 | 只报告 | 纸的描边,不能当控件边界 |
| `#1C2530` 0.60 叠 (`#12302A` 0.70 叠 `#18172B`) | `#12302A` 0.70 叠 `#18172B` | 1.01 | 只报告 | 纸与底场的明度比,只报告,层次不靠它 |
| `#E7EDF3` | `#1E2834` 0.84 叠 (`#2A2550` 0.70 叠 `#18172B`) | 12.69 | 4.5 | 正文,最差的浮层 |
| `#A3AFBD` | `#1E2834` 0.84 叠 (`#2A2550` 0.70 叠 `#18172B`) | 6.71 | 4.5 | 次要文字,最差的浮层 |
| 白 0.36 叠浮层 | `#1E2834` 0.84 叠 (`#12302A` 0.70 叠 `#0F1B1F`) | 3.22 | 3 | 输入框、复选框、单选、开关的边界,最差的浮层 |
| `#5FD6A8` | `#1E2834` 0.84 叠 (`#2A2550` 0.70 叠 `#18172B`) | 8.31 | 4.5 | 链接,最差的浮层 |
| `#B3A8FF` | `#1E2834` 0.84 叠 (`#2A2550` 0.70 叠 `#18172B`) | 7.10 | 4.5 | 输出色的文字,最差的浮层 |
<!-- palette:end contrast-dark -->

A darker shade of `{colors.input-dark}` or `{colors.output-dark}` that falls under 4.5:1 on its well is not a token. Use the measured value and keep the well dark.

### Control boundaries

WCAG 1.4.11 asks for 3:1 on the visual information that identifies a control and its state. It does not ask for an outline on a control that a fill and a text label already identify.

| Control | Identified by | Boundary |
| --- | --- | --- |
| Text input, textarea, select | 1px `{colors.control-edge}` | Required: 3:1 on paper |
| Checkbox or radio, off | 1px `{colors.control-edge}` | Required: 3:1 on paper |
| Checkbox or radio, on | Fill `{colors.input}` with a mark in `{colors.on-input}` | The fill is the boundary |
| Switch, off | 1px `{colors.control-edge}` on the track, thumb in `{colors.muted}` | Required: 3:1 on paper |
| Switch, on | Track fill `{colors.input}`, thumb in `{colors.on-input}` | The fill is the boundary |
| Primary button | Fill `{colors.input}`, label `{colors.on-input}` | No outline |
| Secondary button | Fill `{colors.control-fill}`, label `{colors.ink}` | No outline |
| Tag | Fill `{colors.input-wash}` or `{colors.output-wash}` with its semantic color as the label, or fill `{colors.control-fill}` with label `{colors.ink}` | No outline |
| Segmented item | Track `{colors.control-fill}`. The selected item is `{colors.input-wash}` with label `{colors.input}`. Other items have label `{colors.ink}` | No outline |
| Focus ring, every control | 2px `{colors.input}`, offset 2px | Same in every state |

The table names the light tokens. In the dark group each one becomes its `-dark` twin, and the boundary must reach 3:1 on paper and on an overlay.

The inside of a text input, an unchecked box, and an off switch is paper. Give it no fill of its own, so the edge mixes over paper as measured. An icon-only button has no text label. Its icon is the identifying information and must reach 3:1 on its background. Do not draw a gray outline around a button, a tag, a segmented item, or a well.

## Writing Tone

State the status, then the number, then the action. Keep labels short. No slogan and no marketing headline. Do not tighten Chinese text to match the Latin number tracking.

## Do's and Don'ts

### Do

- Put text on paper or on a well. `{colors.ink}` may also sit directly on the field.
- Put at least two papers directly on the field, and leave the field visible between them and at the window edge.
- Give paper its four parts: the fill `{colors.sheet}`, the 1px `{colors.sheet-edge}`, the top highlight, and the one soft shadow.
- Use `{colors.input}` for input, completion, links, and the 2px focus ring.
- Use `{colors.output}` for output and secondary figures.
- Draw the boundary of inputs, checkboxes, radios, and switches in `{colors.control-edge}`.
- Use `{colors.sheet-solid}` for paper and overlays under 减少透明度 and under system high contrast.
- Ship the light group and the dark group together. Follow the system appearance, and let an explicit choice by the user win.
- Set numbers in `tabular-nums`.
- On pointer press, scale to 0.98 for about 120ms on `transform` only. Skip that motion for keyboard activation and for `prefers-reduced-motion`.

### Don't

- Don't blur paper, wells, list rows, or tables. Only an overlay with content scrolling beneath it may blur.
- Don't cover the window with one paper. Without the field showing, the material is a white page.
- Don't nest paper, and don't put more than 6 blurred overlays in one viewport.
- Don't draw a blob with a blur filter, and don't give a blob a new hex.
- Don't use the 1px `rgba(255,255,255,0.70)` edge as a control boundary or as an opaque fence. On the field it is far below 3:1. The Accessibility table has the ratio. The dark paper edge is not a control boundary either.
- Don't make dark paper from white at a low alpha. Dark paper is `{colors.sheet-dark}`.
- Don't put a `-dark` token on a light surface, or a light token on a dark one.
- Don't outline a button, a tag, a segmented item, or a well in gray. A fill and a text label identify them.
- Don't animate blur.
- Don't use Inter, Plus Jakarta Sans, or DM Sans.
- Don't set body text in a lighter tint of `{colors.input}` or `{colors.output}`. Under 4.5:1 on its well, it fails.
- Don't apply negative letter-spacing to Chinese running text.
- Don't add a second outer shadow, a neon glow, or a saturated neon gradient.
- Don't put `{colors.muted}`, `{colors.input}`, or `{colors.output}` text on the field. The one exception is `{colors.muted}` in a group whose contrast table allows it.
- Don't put accent-colored text on the neutral well. `{colors.input}` and `{colors.output}` are measured on paper and on their own wash.
- Don't turn this field gradient off as decoration, and don't paste it onto another DESIGN.md. Choosing this style means the gradient is the material.
- Don't change one hex of the colourway by hand, and don't raise the chroma of a field end. Switch the whole colourway with `apply --force --palette`.

## Responsive Behavior

| Condition | Paper | Overlay |
| --- | --- | --- |
| Transparency allowed, at every width | `{colors.sheet}`, no blur | `{colors.overlay}`. Blur 20px only when content scrolls beneath it |
| The stack has no backdrop blur | Unchanged | `{colors.sheet-solid}` |
| `prefers-reduced-transparency: reduce`, or system high contrast | 减少透明度时的不透明回退: `{colors.sheet-solid}` | `{colors.sheet-solid}`, blur none |

The dark group follows the same table with its `-dark` tokens.

At a narrow width the papers stack in one column. Keep the gap between them and the margin at the window edge, so the field still shows.

Pills stay pills. The focus ring stays 2px `{colors.input}`. Keyboard focus does not scale.

## GPUI Native Adaptation

Everything above this heading is the unedited output of
`design-atlas apply style:airy-glass --palette mint` (design-atlas 0.7.0). This
section is written by hand for `desktop-gpui` (GPUI on Windows) and follows
`implementation-gpui.md` of that skill. Production tokens live in
`desktop-gpui/src/ui.rs`; `LIGHT` and `DARK` there equal the front matter of
this file and `palette style:airy-glass --palette mint --format json`
(checked by `evidence/check_tokens.py` of task
`11-18-gpui-clean-airy-glass-material`).

### Adaptation Boundary

- Keep: the opaque Windows client, hand-painted mint field, Figtree, installed
  font preference and DirectWrite CJK fallback, five named modes, window menu,
  native caption hit areas, keyboard shortcuts, and explicit scan consent.
- Replace: a fixed-width title row with a reserved caption strip and a wrapping
  text tab group. Replace the two full-width landing papers and duplicate Scan
  button with a single start sheet. In reading order: choose a scope, see what
  it covers, check the actual folders, then take one primary action. Put the AI
  tools shortcut after that decision, with secondary emphasis.
- Never Copy: another cleaner's assets, copy, deletion rules or selection
  defaults. No system backdrop, captured blur, animated field or looping meter.

### Interaction and grouping

Use `ui.rs` for surfaces, type, spacing, focus and state colours. On the 4px
base grid, use 8px between an icon and label, 12px within a control group,
16px between related blocks, 24px between groups, 32px and 48px for larger
breaks. These are rem tokens, not device pixels. Hairlines, focus rings and
native caption targets are optical or system geometry, not text spacing.

- Buttons, tabs, segments, menu items, interactive list rows and checkboxes
  retain their real tab stops. Selection is a persistent wash or check mark;
  keyboard focus is a separate inset ring. Hover and press change the fill,
  not the layout. A disabled control does not advertise activation. Pair each
  action icon with text or a native accessible name.
- Keep inputs and search on paper with a visible control edge. Match the
  text baseline of adjacent controls. Use compact meta labels for tags and
  legend entries; align quantities with tabular figures. Identify categories
  by text, not only by swatches.
- Use flat wells inside paper. Group status and its explanation in the same
  block. Pair errors with a reason and recovery action, progress with the
  observed phase, empty states with the next step. Do not show a capacity
  until there is a measurement. Menus, dialogs and pinned actions use solid
  paper. Text including filled button labels needs 4.5:1 contrast; required
  edges and focus need 3:1 against the adjacent surface.
- On Clean, Project and All require a folder. Before one is selected, only
  Choose folder is primary. With folders, show complete paths and make Scan
  primary; editing or dismissing the picker never starts a scan. All defaults
  to projects only. Global access needs fresh consent per scan. Downloads is
  independent. Show the effective scope beside the control, not in a tooltip.
  A short underline marks the chosen scope independently of the focus ring.
  Within that group Left and Right wrap focus without changing the selection
  or invalidating a review. Enter or Space selects the focused scope. Alt+Left
  and Alt+Right still switch modes.
- At 720 by 560 logical px and 125% text, keep a drag target, the window menu,
  theme, settings and caption controls on the first row. Move modes below
  when needed; omit decorative icons before ever omitting a word. Wrap long
  paths and let the page scroll. Preserve unscaled labels at every DPI by
  scaling geometry with the same rem as the text.
- Check both locales at 100/110/125% text, 125/150% DPI, minimum and regular
  windows, both palettes, system appearance, solid paper and high contrast.
  Verify selection versus focus with native keyboard and UIA. Compare like
  screenshots for primary count, helper distance and overflow. Validate
  the document separately; only real foreground presents count toward the
  idle limit (Release, five seconds warm-up, at most one in sixty seconds).

### Material as built

- The window is opaque. It requests no system backdrop, acrylic or Mica; the
  vendored `gpui_windows` no longer carries a blur call.
- Layer 1, field: an opaque 160deg gradient across the whole window, with
  three blobs drawn as one SVG `radialGradient` image each (`ui::field`). GPUI
  has no element blur, so the blob softness is the gradient's own falloff.
- Layer 2, paper (`ui::paper`): `{colors.sheet}` fill, 1px `{colors.sheet-edge}`,
  an inset top highlight and one ground shadow. Paper has no backdrop blur; the
  field under it is smooth, so nothing needs blurring. Paper is not nested.
- Layer 3, wells (`ui::card`, rows, tiles): a flat fill, no outline.
- Layer 4, overlays (`ui::overlay`, menus, tooltips, the Clean action bar):
  the RGB of `{colors.sheet-solid}` at full opacity, because the stack has
  no backdrop blur. The catalogue alpha of 0.96 would still let underlying
  content show through. `{colors.overlay}` stays in `Theme` and is not painted.
- Windows "Transparency effects" off: use the same opaque RGB for paper.
- Clean lays its papers directly on the field. The other pages still sit in one
  paper that fills the window below the top bar; they have not been reworked.
- Press feedback is one fill step. GPUI elements do not scale, so the press
  scale does not apply. Decorative animations remain permanently disabled;
  active Clean scan progress motion respects Reduced Motion, Windows
  `SPI_GETCLIENTAREAANIMATION` (conservative static fallback on failure) and
  Windows high contrast, switching to static feedback while static pages remain
  unchanged.

### Product extensions

- Background work uses the owning page's status, notice or empty state. Name
  the task and distinguish a start failure, a cancellation request, a stopped
  read and an unknown execution outcome. A long-running change stays locked
  until its receipt arrives. Offer read retries in place, never a timed retry
  of a change. Keep icon failures secondary to readable Software rows.
  Announce changed states without decorative redraws.

- Risk tones. `warning` (`#805413` light, `#EDC37E` dark) and `danger`
  (`#9F3B45`, `#FFA6A9`) mark risk, failure and destructive confirmation only,
  always with an icon or a word. A risk tag or banner sits on its own tone at
  alpha 0.12. `ui::tests::product_pairs_meet_contrast_on_the_worst_background`
  holds each pair to 4.5:1 on the worst composite background.
- Completion uses `{colors.input}`. There is no separate success colour.
- Chart hues. The seven category hues in `Theme::category` colour treemap
  cells and their legend only. In index order (build output, safe to clear,
  agent history, AI models, Docker, system and apps, other): light `#2F6FE4`,
  `#169C55`, `#7C4DDB`, `#D63B66`, `#0E9AAB`, `#6B7591`, `#C77D00`; dark
  `#6E9BFF`, `#3DD68C`, `#B28CFF`, `#FF7A9C`, `#45D1E0`, `#A3ADC2`, `#F5B649`.
- High contrast. Under a Windows contrast theme `ui::HIGH_CONTRAST` replaces
  the colour group: black opaque surfaces, white text, 1px white borders on
  every surface and control, yellow for input, cyan for output. This goes
  further than "Responsive Behavior", which only makes paper opaque.
- Fixed colours: `CAPTION_CLOSE_HOVER` `#C42B1C` with `CAPTION_CLOSE_INK`
  `#FFFFFF` for the title-bar close button; `SCREEN_COVER` `#000000` with
  `SCREEN_COVER_TEXT` `#91999F` for the Clean screen cover.
- Selected rows and segments use `{colors.input-wash}` with the label in
  `{colors.input}`; hovered rows use `{colors.well}`.
- Keyboard focus is two rings: a 1px `{colors.on-input}` border and a 3px
  inset `{colors.input}` ring. A 2px `{colors.input}` ring alone cannot be seen
  on the primary button, whose fill is `{colors.input}`.

### AI tools in Clean

- Lead with the isolated folder status and reason, then the provider and one
  scan control. Keep that control visibly disabled without an eligible folder.
  Do not print a refused path. Use the same mint paper, wells and focus rings
  as project review, with no animation while a read is pending.
- Review one category at a time. Keep the matched range and bulk controls
  together. A solid action strip distinguishes selected matches, hidden
  selections and other categories. Preview shows every selected path in the
  category through the paged list and keeps the digest separate from the
  named confirmation. No AI size estimate is implied by an item count.
- Name the actual result beside its status icon. Reserve the completion check
  for confirmed moves. Show reported moves and new bundles separately from
  the recovery listing. A restore plan is not a restored file.

### Software lists and evidence

- Keep the three task tabs, search, sorting and current range ahead of the
  rows. Use one mint paper, a readable text row with a fixed avatar slot and
  a flat detail well. At wide widths put detail beside the list; stack it
  below at narrow widths. Wrap long evidence and scroll without covering
  the review bar. Keep the same layout when an icon arrives or fails.
- Distinguish the cursor, the inspected identity and checked updates. Switching
  tasks restores the list, not permission to act. Keep the Uninstall text
  rows already shown while the remaining sources load, even across tabs.
  Show source restrictions and missing observations in words. Never treat
  a failed read as zero apps. Only the shared host review confirms a change.
- Give source warnings, failure details and empty or filtered-out states
  explicit accessible names matching their visible, localized text. These
  messages are not actions and do not take keyboard focus.

### Settings and supporting evidence

- Keep one paper. Separate appearance, text, interaction and residency in flat
  wells, with labels and current values beside the choices on wide windows.
  Stack labels above controls on narrow windows and wrap the choices as units.
  Keep save state and retry beside Save, outside the scrolling preferences.
  Describe motion as a preference, not a visible effect on static pages.
- Separate read-only folders, diagnostics, protection, rules and history from
  editable preferences. Search and return positions belong to each evidence
  list. Wrap paths and reasons; expose the complete text on focus. A selected
  row is not a confirmation. Return focus to the launcher when closing a layer.
  Focus Back on entry to a support page, and the search field when opening
  the font list. Keep the focused option visible in both the list and the page.
- Separate session receipts, cumulative evidence by domain and recent audit
  operations. Pair missing, incomplete and failed reads with text, not just a
  colour. No activity indicator requests frames while the page is idle.

### Explicit confirmation and close feedback

- Preview and confirmation are separate tab stops with different identities.
  A preview never focuses its successor. Keep the labelled confirmation in
  the review actions, not in the row or the page heading. Use the action name
  for the visible label and UI Automation name. Keep `Danger` for destructive
  confirmations and `Primary` for the other confirmed actions.
- A blocked close keeps the window and task controls available. Show the reason
  as a bilingual status below the title bar on an opaque surface, using the
  existing body text and inset spacing. Do not cover the review or steal focus.

### Analyze Recycle Bin review

- Keep one opaque action bar below the scrollable analysis. Use the existing
  status text and tabular figures for selection and task state. Separate
  accepted IDs from refused IDs and reasons, allow long evidence to scroll,
  and keep Cancel and the single destructive confirmation reachable.
- Enter on a file requests a read-only review, never a move. Directory Enter
  navigates. Keep the focus ring independent of checkmarks. While the worker
  runs, show its phase without animation; after dispatch, distinguish a request
  to stop from the receipt. A changed selection needs a new preview.

### Host review and Optimize

- Keep the mint paper and one opaque action strip. Read the object, source,
  risk and effect before the exact path and full live digest. The evidence
  has its own focus ring and scroll range. Page Up/Down must not change rows
  while reading it. Keep Back and the one named confirmation outside it.
- Optimize separates checkable work from Settings handoffs and guidance.
  Keep no default selection. Show prerequisites before confirmation and
  per-item receipts in input order. Pair a stop request with its boundary:
  it cannot undo the active item. Only completed maintenance counts.
  Use `Danger` when the live preview includes a ready broken-startup removal,
  even in a batch. A skipped removal or a separate Settings handoff does not
  make the confirmation destructive.
- Use wrapping body text for evidence, including unbroken identifiers, and
  the original value for accessibility. Keep button captions short, never
  use paths as button captions. Restore list focus without animation.

### Type

One rem is 16px times the saved text scale.

| Role | Size | Weight | Use |
| --- | --- | --- | --- |
| `{typography.display-num}` | 2rem | 700 | The lead figure of a view or a metric tile. Tabular figures |
| `{typography.title}` | 1rem | 600 | Section and dialog titles, the status line of a page laid on the field |
| `{typography.body}` | 0.875rem | 400 | Rows, controls, running text |
| `{typography.meta}` | 0.75rem | 400 | Secondary lines, column heads, tags |

No other sizes. The family is the font saved in Settings, otherwise the bundled
Figtree variable font (`assets/fonts/Figtree-wght.ttf`, OFL 1.1). Chinese text
falls back through DirectWrite (Microsoft YaHei UI on this system). Title
weight is 600, not 650: GPUI's `FontWeight` constants step by 100 and the
product keeps one named weight per role.

### Layout

- Spacing is 0.5, 0.75, 1, 1.5, 2 and 3rem only.
- Radii: paper 20px, well 16px, inner item (row, input, tile, treemap canvas)
  12px, buttons, tags and segments pill. A checkbox glyph, a treemap cell and
  a legend swatch keep a 4px corner.
- Outside setup, the first row is status, then the figure, then the action.
  Use title-size ink for a standalone status and always on the field. On
  paper above a figure, use muted body text. Use tabular figures for counts.
  Clean setup pairs the folder count with its not-yet-scanned state. Software
  shows a single total until filtered; empty lists have no pager.
- The smallest window is 720 by 560 logical px. Mode tabs keep their text
  labels at 720 and wider, at every text scale.

### Status and tray

- Lead with sampling state and time. Pair each metric with its unit, scope
  and explanation. Label the trend window and its peak; leave missing and
  stale points as gaps. A paused page holds its readings and chart together.
- Separate system process count, retained rows and matches. Keep PID visible
  beside the name, and explain CPU as a share of one logical core. Sustained
  CPU is an observation over time, not a score or a termination recommendation.
- Use the same family, scaled type, tabular figures, warning ink and keyboard
  focus in the opaque popup. Put the latest readings first, let values wrap
  and keep the actions reachable independently of the scrolling details.
  Neither surface animates between observations.

### Clean scanning preview

- While Clean is scanning, show two papers directly on the field (`SPACE_3`
  apart, never nested, no blur): a top status paper and a bottom read-only
  discovery paper. Use wells inside each paper with inner gaps strictly smaller
  than container padding on the 4px (`0.25rem`) rem grid.
- The fixed status announces the active phase or cancellation. The top paper
  groups capacity estimates with the cancel / canceling-waiting control
  and a three-column `tabular-nums` metric strip
  (discovered target count, verified capacity, partial lower-bound and unknown
  count). The bottom paper stays low-chroma and neutral.
- Metric context: label every figure with its scope and confidence. With zero
  targets or no complete measurement, render a placeholder (`—`) instead of a
  fabricated `0 B`, and never show a guessed percentage or ETA.
- Effective scope drives both the zero-target stage checklist (full root paths,
  global or Downloads description) and the phase line. Unconfirmed All lists
  projects only and surfaces the global-omitted notice.
- Dedicated wrapping read-only preview row: once observations arrive, render
  cumulative **Scan Preview** items grouped by full project root (ranked by
  exclusive `FootprintIndex` measurement, with shared and unattributed totals
  listed once per preview and no-exclusive projects never shown as verified
  `0 B`) or by category. Wrap long unspaced paths naturally, apply a soft item
  cap with an overflow count note, and label the area read-only until the scan
  finishes. Never reuse truncating two-line rows, review checkboxes, selection
  totals, preview digests, action footers or “recommended / reclaimable” copy.
- Keep decorative animations permanently disabled (`decorative_deadline`).
  Active Clean scan progress motion uses shared primitives
  (`ui::scan_phase_dot` and `ui::scan_progress_bar`) synchronized with Windows
  `SPI_GETCLIENTAREAANIMATION` on `WM_SETTINGCHANGE` (conservative static
  fallback when the query fails or on non-Windows hosts). Motion frames are
  requested only when Clean is actively scanning, the Clean page (outside AI
  tools) is visible, the main window is foreground-visible and not minimized,
  high contrast is off, and effective motion is enabled (`DesktopMotion::System`
  with system animation enabled). Any single false condition immediately mounts
  the static variant with a distinct element ID and zero animation frame
  requests while live preview keeps updating. Wide windows (`>= 60rem`) place a
  read-only stage and ecosystem summary well beside the preview list; narrow
  windows stack them in one column. While scanning has items, a fixed
  `Back to top` control stays above the scroll viewport and new snapshots keep
  manual scroll offsets until invoked; leaving scanning resets scroll and
  restores shell focus when unfocused. All four Clean scopes share the live
  read-only preview pipeline, including Downloads incremental previews.
  Preserve all four material regimes (light, dark, solid paper, high contrast).

### Clean report and receipts

- Group project artifacts under the complete project root. Keep category
  controls, but distinguish full category totals from matching eligible rows.
  Keep the filtered map separate from the selection estimate. Name verified
  capacity, lower bounds and unknown observations; never equate them with
  disk space released.
  Rank projects by exclusive measurements. Show shared and unattributed
  capacity separately, once for the report. A project with no exclusive
  measurement does not have a verified zero.
- Pair the list with a scrollable evidence well when both columns fit; stack
  them at narrow widths or large text sizes. Long paths, rules, risk,
  rebuild cost, refusals and the live digest must remain readable in full.
- Reserve one opaque footer below the scrolling page. Keep the total checked
  count, hidden count and a reversible all-checked view together. Switch from
  Preview to explicit confirmation only after live checks; retire confirmation
  on edits. Never animate a page turn, focus reveal or check.
- Separate discovery, validation, moving, cancellation requested and actual
  terminal states. Pair each receipt with its path and unabridged reason.
  Distinguish this session from recorded History.

### Paged lists

- Keep the range, number of matches and any selection outside the filter
  together on the paper. Use tabular figures and wrap the group before
  truncating the range. Previous and Next are secondary controls. Show the
  disabled state at either boundary, including an empty list.
- A page contains up to 48 consecutive matches. The final page can be short.
  Never append a second copy of an off-page row as a focus target. A cursor
  moves independently of checkmarks; reveal the focused row inside both the
  list and the page without animation.

### Analyze snapshot navigation

- Show the open folder separately from the focused item's full path. Keep
  the list and map alongside each other when wide; stack the list, details
  and map in reading order on narrow windows. Wrap evidence and path text.
- Map at most 60 positive observations from the current folder or largest-file
  ranking. Label the drawn byte total, lower bounds, omitted items, zeros
  and unknowns. When no areas qualify, explain why beside the usable list.
  Keep the snapshot boundary, ranking threshold and page range distinct.
- Use the existing category hues with text keys for folders, files, links
  and Clean-managed items. Match each key and observed size across the map,
  list and details. Focus moves the detail cursor, not the checkmarks.
  Directory navigation keeps the selection; Clean starts a separate review.

## Known Gaps

- The base palette covers light and dark appearances. DevSweep supplies the high-contrast and chart colours described under Product extensions.
- `{colors.ink}` and `{colors.muted}` do not tint with the colourway. On a warm field they read slightly cool.
- Contrast ratios above are measured on the eight field backgrounds of each group, on paper and the neutral well over them, on the two semantic wells, and on the opaque fallback: `#FFFFFF` in the light group, the paper color in the dark group. The dark group is also measured on overlays. They are not measured on photographs, not on content that shows through an overlay, and not on a well inside an overlay.
- The neutral well is 0.04. At 0.05, `{colors.muted}` on the worst paper is 4.50:1 in some derived colourways, which leaves no margin.
- Blob positions and sizes are a starting point for a desktop window. They are not tokens.
- If Figtree is unavailable, fall back to the system sans-serif and keep `"PingFang SC", "Noto Sans SC"` after the Latin family.
- Title weight 650 needs the Figtree variable font. Static Figtree files step by 100. If only a static file is available, use 600 for that role and do not add a second token.
- Line-height is specified for Chinese body text only (1.7). Other roles do not add a second line-height.
- GPUI adaptation: no element backdrop blur, so paper is unblurred and overlays are `{colors.sheet-solid}`; no press scale; title weight 600. See "GPUI Native Adaptation".
- GPUI adaptation: only the Clean page lays papers on the field. Software, Optimize, Analyze, Status and Settings keep one window-filling paper with wells inside.
