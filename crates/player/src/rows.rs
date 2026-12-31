//! Lines of lyrics laid out by DirectWrite, cut into the parts that light up one after another.

use islet_core::show;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, PCWSTR, Result, w};

pub struct Text {
    factory: IDWriteFactory,
    format: IDWriteTextFormat,
}

pub struct Line {
    pub layout: IDWriteTextLayout,
    pub height: f32,
    /// In the order they're sung.
    pub pieces: Vec<Piece>,
}

/// A word, or the part of one in a row.
pub struct Piece {
    /// Its box, from the layout's left top corner.
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    /// The share of the line it covers, by letters, so it compares with `lyrics::sung` over the
    /// line's length. The spaces after a piece count as its own.
    pub from: f64,
    pub to: f64,
    /// It lights from its right end.
    pub right_to_left: bool,
}

/// The first of these fonts that Windows has.
pub fn family(write: &IDWriteFactory, names: [PCWSTR; 2]) -> Result<PCWSTR> {
    // SAFETY: the names are constants, and the rest are live locals.
    unsafe {
        let mut fonts = None;
        write.GetSystemFontCollection(&mut fonts, false)?;
        let (mut index, mut found) = (0, BOOL(0));
        if let Some(fonts) = fonts {
            fonts.FindFamilyName(names[0], &mut index, &mut found)?;
        }
        Ok(names[usize::from(!found.as_bool())])
    }
}

impl Text {
    pub fn new(factory: &IDWriteFactory, size: f32) -> Result<Self> {
        let family = family(factory, [w!("Segoe UI Variable Display"), w!("Segoe UI")])?;
        // SAFETY: the names are constants, and `factory` is live.
        let format = unsafe {
            factory.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?
        };
        Ok(Self { factory: factory.clone(), format })
    }

    pub fn line(&self, text: &str, width: f32) -> Result<Line> {
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the text is copied into the layout, and every buffer is as long as it's said to be.
        unsafe {
            let layout = self.factory.CreateTextLayout(&units, &self.format, width.max(1.0), 1e6)?;
            if right_to_left(text) {
                layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            let mut whole = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut whole)?;

            let mut rows = vec![DWRITE_LINE_METRICS::default(); whole.lineCount as usize];
            let mut count = 0;
            layout.GetLineMetrics(Some(&mut rows), &mut count)?;
            let rows: Vec<usize> = rows.iter().take(count as usize).map(|r| r.length as usize).collect();

            let cut = show::pieces(&units, &rows);
            let share = |at: usize| at as f64 / units.len() as f64;
            let mut pieces = Vec::with_capacity(cut.len());
            for (i, &(start, end)) in cut.iter().enumerate() {
                // A piece can be several boxes where two directions meet, but never more than its units.
                let mut boxes = vec![DWRITE_HIT_TEST_METRICS::default(); end - start];
                let mut count = 0;
                layout.HitTestTextRange(start as u32, (end - start) as u32, 0.0, 0.0, Some(&mut boxes), &mut count)?;
                boxes.truncate(count as usize);
                let Some(first) = boxes.first() else { continue };
                let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for b in &boxes {
                    (left, top) = (left.min(b.left), top.min(b.top));
                    (right, bottom) = (right.max(b.left + b.width), bottom.max(b.top + b.height));
                }
                pieces.push(Piece {
                    left,
                    top,
                    width: right - left,
                    height: bottom - top,
                    from: if i == 0 { 0.0 } else { share(start) },
                    to: cut.get(i + 1).map_or(1.0, |next| share(next.0)),
                    right_to_left: first.bidiLevel % 2 == 1,
                });
            }
            Ok(Line { layout, height: whole.height, pieces })
        }
    }
}

/// Whether the first letter is of a script written from the right, like Hebrew or Arabic.
fn right_to_left(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(|c| {
        matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
            | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f32 = 2000.0;

    fn text() -> Text {
        // SAFETY: nothing is passed in. DirectWrite needs no COM.
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.unwrap();
        Text::new(&factory, 40.0).unwrap()
    }

    /// The pieces cover the whole line in order, and stay in its box.
    fn check(line: &Line, width: f32) {
        assert!(line.height > 0.0);
        let mut reached = 0.0;
        for p in &line.pieces {
            assert!(p.from == reached && p.to > p.from, "{} {}", p.from, p.to);
            reached = p.to;
            assert!(p.width > 0.0 && p.height > 0.0, "{} {}", p.width, p.height);
            assert!(p.left >= -0.5 && p.left + p.width <= width + 0.5, "{} {}", p.left, p.width);
            assert!(p.top >= -0.5 && p.top + p.height <= line.height + 0.5, "{} {}", p.top, p.height);
        }
        assert!(line.pieces.is_empty() || reached == 1.0);
    }

    #[test]
    fn words_follow_each_other_and_wrap_when_narrow() {
        let text = text();
        let wide = text.line("to the moon and back", WIDE).unwrap();
        check(&wide, WIDE);
        assert_eq!(wide.pieces.len(), 5);
        assert!(wide.pieces.windows(2).all(|p| p[1].left > p[0].left && p[1].top == p[0].top));
        assert!(wide.pieces.iter().all(|p| !p.right_to_left));
        assert_eq!(wide.pieces[1].from, 3.0 / 20.0);

        let narrow = text.line("to the moon and back", 150.0).unwrap();
        check(&narrow, 150.0);
        assert!(narrow.height > wide.height * 1.5);
        assert!(narrow.pieces.last().unwrap().top > narrow.pieces[0].top);
    }

    #[test]
    fn hebrew_and_arabic_run_from_the_right() {
        let text = text();
        for words in ["שלום עולם שלי", "مرحبا بالعالم الجميل"] {
            let line = text.line(words, WIDE).unwrap();
            check(&line, WIDE);
            assert_eq!(line.pieces.len(), 3);
            assert!(line.pieces.iter().all(|p| p.right_to_left));
            assert!(line.pieces.windows(2).all(|p| p[1].left < p[0].left));
            // Laid out against the right edge.
            assert!(line.pieces[0].left + line.pieces[0].width > WIDE - 1.0);
        }
    }

    #[test]
    fn odd_lines_do_no_harm() {
        let text = text();
        for words in ["", "   ", "♪", "  hey 🎵👩‍👩‍👧 cafe\u{301}  ", "夢ならばどれほどよかったでしょう", "say שלום to me"] {
            for width in [120.0, WIDE] {
                check(&text.line(words, width).unwrap(), width);
            }
        }
        let long = "a".repeat(300) + &" word".repeat(200);
        check(&text.line(&long, 400.0).unwrap(), 400.0);
        assert!(text.line("", WIDE).unwrap().pieces.is_empty());
        // Narrower than a letter: it can't fit, but nothing breaks.
        text.line("hello 🎵", 0.0).unwrap();
    }
}
