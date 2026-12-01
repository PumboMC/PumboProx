//! The rows of a panel: fields, section headings, list items, `none`,
//! tables with columns that start at one pixel in every row, meters and the
//! marks that show a state (a dot, a strip, a step number).

use crate::rich::{self, Line, Segment};
use crate::style::{MUTED, VALUE};
use crate::text::{Color, Style};

use super::Ui;

/// Where a column of a table starts: `at` pixels after the tag, and at least
/// `gap` pixels after the end of the cell before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub at: u32,
    pub gap: u32,
}

/// [`Column`] at `at` pixels, at least `gap` after the cell before.
pub const fn column(at: u32, gap: u32) -> Column {
    Column { at, gap }
}

/// A dot that shows a state (`●`, 5 px): a server is up, the database is fine.
pub fn dot(color: Color) -> Segment {
    Segment::colored("●", color)
}

/// The strip of PumboBans (`▌`, 5 px) in the colour of a punishment.
pub fn strip(color: Color) -> Segment {
    Segment::colored("▌", color)
}

/// A step number (`①`, `②`, `③`; 10 px): what to do first, second, third.
/// Steps above 3 are written as digits.
pub fn step(n: u32, color: Color) -> Segment {
    let text = match n {
        1 => "①".to_string(),
        2 => "②".to_string(),
        3 => "③".to_string(),
        n => format!("{n}."),
    };
    Segment::colored(text, color)
}

/// How many of `cells` squares a meter fills for `done` of `total`: all only
/// when everything is done, none only when nothing is, so 96% shows 9 of 10
/// and 1% shows 1.
#[expect(clippy::integer_division, reason = "whole squares, rounded to the nearest")]
pub fn filled(done: u64, total: u64, cells: u32) -> u32 {
    if total == 0 || done == 0 {
        return 0;
    }
    if done >= total {
        return cells;
    }
    let cells64 = u64::from(cells);
    let n = (2 * done * cells64 + total) / (2 * total);
    u32::try_from(n).unwrap_or(cells).clamp(1, cells.saturating_sub(1).max(1))
}

/// A meter of `cells` squares (`■`, 6 px each): the filled ones in the
/// colours of `fill` (one colour, or one per square, the last repeating), the
/// rest dark grey.
pub fn meter(fill: &[Color], done: u64, total: u64, cells: u32) -> Line {
    let n = filled(done, total, cells);
    let mut line = Line::new();
    for i in 0..n {
        let i = usize::try_from(i).unwrap_or(usize::MAX);
        let color = fill.get(i).or(fill.last()).copied().unwrap_or(MUTED);
        match line.segments.last_mut() {
            Some(last) if last.style.color == Some(color) => last.text.push('■'),
            _ => line.push(Segment::colored("■", color)),
        }
    }
    if n < cells {
        line.push(Segment::colored("■".repeat(usize::try_from(cells - n).unwrap_or(0)), MUTED));
    }
    line
}

/// The widths pixels can be filled with exactly: normal spaces are 4 px,
/// bold ones 5 px, so 1, 2, 3, 6, 7 and 11 px cannot be.
fn exact(px: u32) -> bool {
    !matches!(px, 1 | 2 | 3 | 6 | 7 | 11)
}

impl Ui {
    /// A field: `  Label: value`, the label in the labels colour.
    pub fn field(&self, label: &str, value: Line) -> Line {
        Line::from(Segment::new("  ", Style::default()))
            .append(Line::parse_with(&format!("{label}: "), Style::colored(self.palette.labels)))
            .append(value)
    }

    /// A field with a plain value in white.
    pub fn field_value(&self, label: &str, value: &str) -> Line {
        self.field(label, Line::from(Segment::colored(value, VALUE)))
    }

    /// A section heading: `  Permissions (3)` in the light colour.
    pub fn section(&self, heading: &str, count: Option<usize>) -> Line {
        let text = match count {
            Some(n) => format!("{heading} ({n})"),
            None => heading.to_string(),
        };
        Line::from(Segment::new("  ", Style::default()))
            .append(Line::parse_with(&text, Style::colored(self.palette.light)))
    }

    /// A list item: `indent` spaces (2, or 4 under a section heading), the
    /// mark and a space in its colour, the item. The usual mark is a dark grey
    /// `•` ([`Ui::bullet`]); a row with a state has its own ([`dot`],
    /// [`strip`], [`step`]).
    pub fn item(&self, indent: usize, mark: Segment, item: Line) -> Line {
        let mut mark = mark;
        mark.text.push(' ');
        Line::from(Segment::new(" ".repeat(indent), Style::default())).with(mark).append(item)
    }

    /// The usual mark of a list item: `•` in dark grey.
    pub fn bullet(&self) -> Segment {
        Segment::colored("•", MUTED)
    }

    /// A row of plain text: `  text`.
    pub fn text_row(&self, text: Line) -> Line {
        Line::from(Segment::new("  ", Style::default())).append(text)
    }

    /// `none` (the word from the message file) in dark grey, `indent` spaces in.
    pub fn none(&self, indent: usize, word: &str) -> Line {
        Line::from(Segment::new(" ".repeat(indent), Style::default())).with(Segment::colored(word, MUTED))
    }

    /// The rows of a table. The first cell of a row is its start (the indent
    /// and a mark); every other cell starts in the same pixel in every row:
    /// its column's `at`, or further right when a cell before it does not
    /// leave `gap` pixels, or by a pixel or two where spaces cannot fill a gap
    /// exactly. The cells at index `flex` (a reason, a name; the start is cell
    /// 0) are cut with `...` so
    /// that the next column keeps its place, and a row is cut to the chat
    /// width after the tag.
    pub fn table(&self, columns: &[Column], flex: Option<usize>, rows: Vec<Vec<Line>>) -> Vec<Line> {
        let mut rows: Vec<Vec<Line>> = rows;
        let mut out: Vec<Line> =
            rows.iter_mut().map(|cells| if cells.is_empty() { Line::new() } else { cells.remove(0) }).collect();
        for (c, column) in columns.iter().enumerate() {
            // a flexible column ends `gap` before the next one starts
            if flex == Some(c + 1)
                && let Some(next) = columns.get(c + 1)
            {
                let room = next.at.saturating_sub(column.at).saturating_sub(next.gap);
                for cells in rows.iter_mut() {
                    if let Some(cell) = cells.first_mut() {
                        *cell = std::mem::take(cell).truncate(room);
                    }
                }
            }
            let used: Vec<u32> = out.iter().map(Line::width).collect();
            let has: Vec<bool> = rows.iter().map(|cells| !cells.is_empty()).collect();
            let least = used.iter().zip(&has).filter(|(_, h)| **h).map(|(u, _)| u + column.gap).max().unwrap_or(0);
            let fits = |x: u32| used.iter().zip(&has).filter(|(_, h)| **h).all(|(u, _)| x >= *u && exact(x - u));
            // as close to `at` as the spaces allow: a little left of it, else right
            let x = (least..=column.at.max(least))
                .rev()
                .find(|x| fits(*x))
                .or_else(|| (column.at.max(least)..).find(|x| fits(*x)))
                .unwrap_or(column.at);
            for ((line, cells), used) in out.iter_mut().zip(rows.iter_mut()).zip(&used) {
                if cells.is_empty() {
                    continue;
                }
                let cell = cells.remove(0);
                *line = std::mem::take(line).append(rich::pad(x.saturating_sub(*used))).append(cell);
            }
        }
        out.into_iter().map(|line| line.truncate(self.room())).collect()
    }
}
