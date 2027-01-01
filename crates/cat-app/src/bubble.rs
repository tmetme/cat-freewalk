//! Rounded speech bubble rendered into a premultiplied RGBA buffer.
//!
//! Pure rasterisation: no window, no GPU, so it can be unit-tested. The caller
//! hands the buffer to a transparent always-on-top window whose frame is moved
//! to follow the cat's head. Appearance of the cat itself is not touched.
use fontdue::{Font, FontSettings};

/// Bubble geometry in logical points (before display scale).
const PAD_X: f32 = 12.;
const PAD_Y: f32 = 8.;
const RADIUS: f32 = 13.;
const TAIL_W: f32 = 11.;
const TAIL_H: f32 = 7.;
const BORDER: f32 = 1.2;
const BG: [u8; 4] = [255, 253, 249, 242];
const BORDER_COLOR: [u8; 4] = [58, 50, 44, 70];
const TEXT: [u8; 4] = [44, 38, 34, 255];
/// Cat-language replies are short; cap the bubble so it can never sprawl over
/// the desktop. The brain enforces this too, this is only a safety net.
const MAX_CHARS: usize = 64;

pub struct BubbleFont {
    font: Font,
}

impl BubbleFont {
    /// Searches the system font folders for a face with CJK coverage. Returns
    /// `None` when nothing usable is installed, in which case the caller shows
    /// the bubble without text.
    pub fn load() -> Option<Self> {
        const CANDIDATES: [&str; 5] = [
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/STHeiti Medium.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/Library/Fonts/Arial Unicode.ttf",
        ];
        for path in CANDIDATES {
            if let Ok(bytes) = std::fs::read(path)
                && let Ok(font) = Font::from_bytes(bytes.as_slice(), FontSettings::default())
            {
                return Some(Self { font });
            }
        }
        None
    }
}

/// One laid-out line: its glyphs placed left to right, in device pixels.
struct Line {
    width: f32,
    glyphs: Vec<Glyph>,
}

struct Glyph {
    /// Pen offset from the line's left edge to the bitmap's left edge.
    x: f32,
    /// Offset from the baseline to the bitmap's top edge (negative is above).
    y: f32,
    w: usize,
    h: usize,
    alpha: Vec<u8>,
}

/// Characters wide enough to break around (CJK, full-width forms).
fn is_wide(ch: char) -> bool {
    ch as u32 >= 0x2E80
}

/// Closing punctuation that must not begin a line.
fn no_line_start(ch: char) -> bool {
    "，。、；：？！…～·」』）》】〕”’%,.;:?!)]}".contains(ch)
}

/// Opening punctuation that must not end a line.
fn no_line_end(ch: char) -> bool {
    "「『（《【〔“‘([{".contains(ch)
}

fn measure(font: &Font, text: &str, size: f32) -> f32 {
    text.chars().map(|c| font.metrics(c, size).advance_width).sum()
}

/// Wrap `text` to `max_width` px at `size` px.
///
/// Breaks between wide (CJK) characters and at spaces; Latin words are kept
/// whole. Closing punctuation is carried down with the preceding character
/// rather than starting a line on its own, and opening punctuation is never
/// left dangling at the end of a line.
fn layout(font: &Font, text: &str, size: f32, max_width: f32) -> Vec<Line> {
    // Rasterise glyphs and place them along each line.
    break_lines(font, text, size, max_width)
        .into_iter()
        .map(|tokens| {
            let mut line = Line {
                width: 0.,
                glyphs: Vec::new(),
            };
            for tok in tokens {
                for ch in tok.chars() {
                    let (m, bitmap) = font.rasterize(ch, size);
                    line.glyphs.push(Glyph {
                        x: line.width + m.xmin as f32,
                        // fontdue's ymin is the bitmap's bottom edge measured
                        // upward from the baseline. Flip to top-down and move
                        // up by the height to land on the top edge.
                        y: -((m.ymin + m.height as i32) as f32),
                        w: m.width,
                        h: m.height,
                        alpha: bitmap,
                    });
                    line.width += m.advance_width;
                }
            }
            line
        })
        .collect()
}

/// Split `text` into lines of unbreakable tokens. Spaces between tokens are
/// kept as their own `" "` token; forced breaks become empty-ish line splits.
fn break_lines(font: &Font, text: &str, size: f32, max_width: f32) -> Vec<Vec<String>> {
    // 1. Split into unbreakable tokens.
    let mut tokens: Vec<String> = Vec::new();
    let mut word = String::new();
    for ch in text.chars() {
        if ch == '\n' {
            if !word.is_empty() {
                tokens.push(std::mem::take(&mut word));
            }
            tokens.push("\n".into());
        } else if is_wide(ch) {
            if !word.is_empty() {
                tokens.push(std::mem::take(&mut word));
            }
            tokens.push(ch.to_string());
        } else if ch == ' ' {
            if !word.is_empty() {
                tokens.push(std::mem::take(&mut word));
            }
            tokens.push(" ".into());
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        tokens.push(word);
    }

    // 2. Greedy fill, one line at a time.
    let mut lines: Vec<Vec<String>> = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut cur_w = 0.0f32;
    for tok in tokens {
        if tok == "\n" {
            while cur.last().is_some_and(|t| t == " ") {
                cur.pop();
            }
            lines.push(std::mem::take(&mut cur));
            cur_w = 0.;
            continue;
        }
        if tok == " " && cur.is_empty() {
            continue;
        }
        let w = measure(font, &tok, size);
        if cur_w + w > max_width && !cur.is_empty() {
            // Carry the previous token down too when breaking here would
            // orphan punctuation.
            let carry = if tok.chars().next().is_some_and(no_line_start) {
                match cur.last() {
                    Some(prev) if prev != " " && cur.len() > 1 => cur.pop(),
                    _ => None,
                }
            } else if cur.len() > 1
                && cur
                    .last()
                    .is_some_and(|p| p != " " && p.chars().last().is_some_and(no_line_end))
            {
                cur.pop()
            } else {
                None
            };
            while cur.last().is_some_and(|t| t == " ") {
                cur.pop();
            }
            lines.push(std::mem::take(&mut cur));
            cur_w = 0.;
            if let Some(prev) = carry {
                cur_w = measure(font, &prev, size);
                cur.push(prev);
            }
        }
        cur_w += w;
        cur.push(tok);
    }
    while cur.last().is_some_and(|t| t == " ") {
        cur.pop();
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// A rendered bubble ready to be uploaded to a window surface.
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA, `width * height * 4` bytes.
    pub pixels: Vec<u8>,
}

/// Draw `text` at `size` logical points with `scale` device pixels per point.
/// `max_width` is the widest the bubble body may grow, in logical points.
pub fn render(font: &BubbleFont, text: &str, scale: f32, max_width: f32) -> Rendered {
    // Trim to the safety cap, marking the cut with an ellipsis.
    let mut chars: Vec<char> = text.chars().collect();
    if chars.len() > MAX_CHARS {
        chars.truncate(MAX_CHARS);
        chars[MAX_CHARS - 1] = '…';
    }
    let text: String = chars.into_iter().collect();

    let size = 15.0 * scale;
    let pad_x = PAD_X * scale;
    let pad_y = PAD_Y * scale;
    let tail_h = TAIL_H * scale;
    // The wrap width is the content box, so text never touches the padding.
    let content_max = (max_width * scale - 2. * pad_x).max(1.);
    let lines = layout(&font.font, &text, size, content_max);

    // Vertical rhythm: centre the font's ascent..descent block inside each line
    // slot and anchor glyphs to that baseline.
    let (ascent, descent) = font
        .font
        .horizontal_line_metrics(size)
        .map(|m| (m.ascent, m.descent))
        .unwrap_or((size * 0.88, -size * 0.12));
    let block = (ascent - descent).max(1.);
    let line_height = (size * 1.34).max(block + size * 0.08);

    let content_w = lines
        .iter()
        .map(|l| l.width)
        .fold(0f32, f32::max)
        .min(content_max)
        .max(1.);
    let content_h = lines.len() as f32 * line_height;
    let w = (content_w + 2. * pad_x).ceil().max(1.);
    let h = (content_h + 2. * pad_y + tail_h).ceil().max(1.);

    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];

    // Body: rounded rect with a soft border and a downward tail in the middle.
    let body_h = h - tail_h;
    let r = RADIUS * scale;
    let border = BORDER * scale;
    let cx = w / 2.;
    let tail_half = TAIL_W * scale / 2.;

    for y in 0..h as usize {
        for x in 0..w as usize {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let inside_body = rounded_rect_coverage(fx, fy, 0., 0., w, body_h, r, border);
            let tail = tail_coverage(fx, fy, cx, body_h, tail_half, TAIL_H * scale);
            let cov = inside_body.max(tail);
            if cov <= 0. {
                continue;
            }
            let color = if inside_body > 0. && inside_body < 1. {
                BORDER_COLOR
            } else {
                BG
            };
            let a = cov * color[3] as f32 / 255.;
            let i = (y * w as usize + x) * 4;
            pixels[i] = (color[0] as f32 * a) as u8;
            pixels[i + 1] = (color[1] as f32 * a) as u8;
            pixels[i + 2] = (color[2] as f32 * a) as u8;
            pixels[i + 3] = (color[3] as f32 * cov) as u8;
        }
    }

    // Glyphs, one line at a time, centred horizontally.
    let text_rgb = [TEXT[0] as f32, TEXT[1] as f32, TEXT[2] as f32];
    for (li, line) in lines.iter().enumerate() {
        let line_x = pad_x + (content_w - line.width) / 2.;
        let slot_y = pad_y + li as f32 * line_height;
        let baseline = slot_y + (line_height - block) / 2. + ascent;
        for g in &line.glyphs {
            let ox = (line_x + g.x).round() as i32;
            let oy = (baseline + g.y).round() as i32;
            for gy in 0..g.h {
                for gx in 0..g.w {
                    let Some(&alpha) = g.alpha.get(gy * g.w + gx) else {
                        continue;
                    };
                    if alpha == 0 {
                        continue;
                    }
                    let px = ox + gx as i32;
                    let py = oy + gy as i32;
                    if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                        continue;
                    }
                    let i = (py as usize * w as usize + px as usize) * 4;
                    let a = alpha as f32 / 255.;
                    let dst_a = pixels[i + 3] as f32 / 255.;
                    let out_a = a + dst_a * (1. - a);
                    if out_a <= 1e-4 {
                        continue;
                    }
                    for c in 0..3 {
                        let dst = pixels[i + c] as f32 / 255.;
                        // premultiplied: out = src*a + dst*(1-a)
                        let out = text_rgb[c] / 255. * a + dst * (1. - a);
                        pixels[i + c] = (out * 255.).clamp(0., 255.) as u8;
                    }
                    pixels[i + 3] = (out_a * 255.).clamp(0., 255.) as u8;
                }
            }
        }
    }
    Rendered {
        width: w as u32,
        height: h as u32,
        pixels,
    }
}

/// Coverage (0..1) of a rounded rectangle. 1 inside and in the border band,
/// fading to 0 across the outermost pixel for anti-aliasing.
fn rounded_rect_coverage(
    px: f32,
    py: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    _border: f32,
) -> f32 {
    let dx = if px < x0 + radius {
        x0 + radius - px
    } else if px > x1 - radius {
        px - (x1 - radius)
    } else {
        0.
    };
    let dy = if py < y0 + radius {
        y0 + radius - py
    } else if py > y1 - radius {
        py - (y1 - radius)
    } else {
        0.
    };
    let dist = (dx * dx + dy * dy).sqrt();
    let sdf = dist - radius;
    if sdf >= 1. {
        0.
    } else if sdf > 0. {
        1. - sdf
    } else {
        1.
    }
}

fn tail_coverage(px: f32, py: f32, cx: f32, y0: f32, half: f32, h: f32) -> f32 {
    if py < y0 || py > y0 + h {
        return 0.;
    }
    let t = (py - y0) / h; // 0 at body edge, 1 at tip
    let extent = half * (1. - t);
    let d = (px - cx).abs();
    if d <= extent {
        1.
    } else if d <= extent + 1. {
        extent + 1. - d
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_buffer_has_expected_shape() {
        let Some(font) = BubbleFont::load() else {
            return;
        };
        let r = render(&font, "喵", 2.0, 260.);
        assert!(r.width > 0 && r.height > 0);
        assert_eq!(r.pixels.len(), (r.width * r.height * 4) as usize);
        // Top-left corner stays transparent; centre is opaque.
        assert_eq!(r.pixels[3], 0);
        let mid = ((r.height / 2) * r.width + r.width / 2) as usize * 4;
        assert!(r.pixels[mid + 3] > 100);
    }

    #[test]
    fn long_text_wraps_instead_of_overflowing() {
        let Some(font) = BubbleFont::load() else {
            return;
        };
        let text = "主人，你今天陪我好久了喵～要不要趴下来歇一会儿呢";
        let r = render(&font, text, 2.0, 200.);
        assert!(r.width as f32 <= 200. * 2. + 2.);
        // The width stays capped, but the text is 28 glyphs: it must occupy
        // several lines, so the height exceeds one 15pt line by a wide margin.
        // One extra wrapped line adds a whole line height on top of the
        // single-line bubble (2 x 8 padding + 7 tail are unchanged).
        let single_line_h = 15. * 2. * 1.34 + 2. * 8. * 2. + 7. * 2.;
        assert!(
            (r.height as f32) >= single_line_h + 15. * 2. * 1.34,
            "height was {} (single line {})",
            r.height,
            single_line_h
        );
        // Without wrapping the same text would need a far wider box.
        let unwrapped = render(&font, text, 2.0, 2000.);
        assert!(unwrapped.width > r.width, "{} <= {}", unwrapped.width, r.width);
    }

    #[test]
    fn glyphs_paint_dark_pixels() {
        let Some(font) = BubbleFont::load() else {
            return;
        };
        let r = render(&font, "主人", 2.0, 260.);
        let dark = r
            .pixels
            .chunks_exact(4)
            .filter(|p| p[3] > 200 && p[0] < 120)
            .count();
        assert!(dark > 40, "expected text pixels, got {dark}");
    }

    #[test]
    fn thin_glyph_sits_on_the_text_baseline() {
        let Some(font) = BubbleFont::load() else {
            return;
        };
        // "一" is a single thin stroke with almost no height. Placing glyphs
        // by ymin alone (instead of ymin + height) used to throw it up into
        // the top padding, or off the bubble entirely.
        let r = render(&font, "一", 2.0, 260.);
        let mut rows = Vec::new();
        for y in 0..r.height {
            for x in 0..r.width {
                let i = ((y * r.width + x) * 4) as usize;
                if r.pixels[i + 3] > 200 && r.pixels[i] < 120 {
                    rows.push(y as f32);
                }
            }
        }
        assert!(!rows.is_empty(), "thin glyph vanished");
        let mean = rows.iter().sum::<f32>() / rows.len() as f32;
        let body_h = r.height as f32 - TAIL_H * 2.0;
        assert!(
            (mean - body_h / 2.).abs() < 8.,
            "stroke at row {mean:.1}, body centre {:.1}",
            body_h / 2.
        );
    }

    #[test]
    fn text_keeps_clear_of_the_rounded_border() {
        let Some(font) = BubbleFont::load() else {
            return;
        };
        for text in [
            "主人，我在呢喵～",
            "主人，你今天陪我好久了喵～要不要趴下来歇一会儿呢",
            "Hello there, 主人！",
        ] {
            let r = render(&font, text, 2.0, 260.);
            let pad = (PAD_X * 2.0) as u32;
            for y in 0..r.height {
                for x in 0..r.width {
                    let i = ((y * r.width + x) * 4) as usize;
                    let dark = r.pixels[i + 3] > 200 && r.pixels[i] < 120;
                    if dark {
                        assert!(
                            x + 2 >= pad && x + 2 < r.width - pad,
                            "{text}: dark pixel at x={x}, width {}",
                            r.width
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn punctuation_follows_kinsoku_rules() {
        let Some(font) = BubbleFont::load() else {
            return;
        };
        let size = 30.;
        let closing = "主人主人主人主人，你好";
        let opening = "主人主人主人主人（你好）";
        for width in (90..=330).step_by(10) {
            let w = width as f32;
            let lines = break_lines(&font.font, closing, size, w);
            let joined: String = lines.iter().flatten().cloned().collect();
            assert_eq!(joined, closing, "text lost at width {w}");
            for l in &lines {
                assert!(
                    !l[0].chars().all(no_line_start),
                    "closing punctuation starts a line at width {w}: {l:?}"
                );
            }
            let lines = break_lines(&font.font, opening, size, w);
            for l in &lines {
                assert!(
                    !l[l.len() - 1].chars().all(no_line_end),
                    "opening punctuation ends a line at width {w}: {l:?}"
                );
            }
        }
    }
}

#[cfg(test)]
mod preview {
    use super::*;

    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }

    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &x in data {
            a = (a + x as u32) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc = kind.to_vec();
        crc.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc).to_be_bytes());
    }

    /// zlib stream using stored (uncompressed) deflate blocks. No dependency
    /// needed and every decoder accepts it; only used by the preview helper.
    fn zlib_stored(raw: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let mut chunks = raw.chunks(65535).peekable();
        if raw.is_empty() {
            out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
        }
        while let Some(c) = chunks.next() {
            let last = chunks.peek().is_none();
            out.push(if last { 0x01 } else { 0x00 });
            let len = c.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(c);
        }
        out.extend_from_slice(&adler32(raw).to_be_bytes());
        out
    }

    /// Composite the premultiplied RGBA bubble over a mid-tone desktop colour
    /// and write an opaque RGB PNG so the result is easy to eyeball.
    fn write_preview(path: &str, r: &Rendered, bg: [u8; 3]) {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&r.width.to_be_bytes());
        ihdr.extend_from_slice(&r.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        chunk(&mut png, b"IHDR", &ihdr);
        let mut raw = Vec::with_capacity((r.width as usize * 3 + 1) * r.height as usize);
        for y in 0..r.height as usize {
            raw.push(0);
            for x in 0..r.width as usize {
                let i = (y * r.width as usize + x) * 4;
                let a = r.pixels[i + 3] as u32;
                for (k, &b) in bg.iter().enumerate() {
                    // Pixels are premultiplied: add the background through (1 - a).
                    let v = r.pixels[i + k] as u32 + (b as u32 * (255 - a) + 127) / 255;
                    raw.push(v.min(255) as u8);
                }
            }
        }
        chunk(&mut png, b"IDAT", &zlib_stored(&raw));
        chunk(&mut png, b"IEND", &[]);
        let _ = std::fs::write(path, &png);
        eprintln!("wrote {path} {}x{}", r.width, r.height);
    }

    /// Dev helper, run explicitly with `cargo test -p cat-app preview -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn export_bubble_previews_for_visual_check() {
        let Some(font) = BubbleFont::load() else {
            return;
        };
        let short = render(&font, "主人，我在呢喵～", 2.0, 260.);
        write_preview("/tmp/bubble_preview.png", &short, [74, 85, 104]);
        let long = render(&font, "主人，你今天陪我好久了喵～要不要趴下来歇一会儿呢", 2.0, 260.);
        write_preview("/tmp/bubble_preview_long.png", &long, [74, 85, 104]);
    }
}
