//! Color tags: Claude Code's markdown has no color, so AI Terminal renders inline tags the
//! agent writes:
//!
//! - `{red}Failed{/}`, `{green}OK{/green}`, `{#ff8800}warm{/}`: text color,
//! - `{bg:green}added{/}`, `{bg:#203a20}…{/}`: background behind the text,
//! - `{row:green}+ line{/}`: background across the whole terminal row (diff-style lines).
//!
//! Tags nest (`{bg:red}{white}x{/}{/}`) and only count when they open and close in the same text: one
//! row, or rows the agent wrapped (a table cell, a paragraph), so code such as `f"{red}"` is left
//! alone. The tag characters disappear; the columns they took
//! are added back as blanks just before the next table border (│) or at the end of the row, so
//! tables the agent laid out with the tags included stay aligned.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TagColor {
    /// Index into the theme's 16 ANSI colors.
    Ansi(usize),
    Rgb([u8; 3]),
}

const NAMED_RGB: [[u8; 3]; 3] = [[0xf0, 0xa0, 0x3c], [0xbe, 0x91, 0xff], [0xff, 0x79, 0xc6]];

/// Background shades for named colors, like Claude Code diffs: a dark
/// tint for whole rows (`{row:red}` = removed line `#3d0100`, `{row:green}` = added line
/// `#022800`) and a brighter one for spans (`{bg:red}` = changed characters `#5c0200`,
/// `{bg:green}` `#044700`). `#rrggbb` backgrounds are used as given (None here).
pub fn bg_shade(c: TagColor, row: bool) -> Option<[u8; 3]> {
    let (r, s): ([u8; 3], [u8; 3]) = match c {
        TagColor::Ansi(0) => ([0x0c, 0x0c, 0x0e], [0x00, 0x00, 0x00]),
        TagColor::Ansi(9) | TagColor::Ansi(1) => ([0x3d, 0x01, 0x00], [0x5c, 0x02, 0x00]),
        TagColor::Ansi(10) | TagColor::Ansi(2) => ([0x02, 0x28, 0x00], [0x04, 0x47, 0x00]),
        TagColor::Ansi(11) | TagColor::Ansi(3) => ([0x38, 0x2e, 0x00], [0x55, 0x46, 0x00]),
        TagColor::Ansi(12) | TagColor::Ansi(4) => ([0x05, 0x22, 0x44], [0x0a, 0x36, 0x66]),
        TagColor::Ansi(13) | TagColor::Ansi(5) => ([0x36, 0x08, 0x36], [0x52, 0x10, 0x52]),
        TagColor::Ansi(14) | TagColor::Ansi(6) => ([0x00, 0x30, 0x34], [0x00, 0x4a, 0x50]),
        TagColor::Ansi(15) | TagColor::Ansi(7) => ([0x38, 0x3a, 0x3f], [0x50, 0x53, 0x5a]),
        TagColor::Ansi(8) => ([0x2a, 0x2d, 0x33], [0x3a, 0x3e, 0x46]),
        TagColor::Rgb(v) if v == NAMED_RGB[0] => ([0x3d, 0x20, 0x00], [0x5c, 0x30, 0x00]),
        TagColor::Rgb(v) if v == NAMED_RGB[1] => ([0x26, 0x16, 0x46], [0x3a, 0x24, 0x66]),
        TagColor::Rgb(v) if v == NAMED_RGB[2] => ([0x3d, 0x08, 0x26], [0x5c, 0x10, 0x38]),
        _ => return None,
    };
    Some(if row { r } else { s })
}

/// Style of one character.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Style {
    pub fg: Option<TagColor>,
    pub bg: Option<TagColor>,
}

/// What goes in an output column.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Out {
    /// Input column `idx`, with the style of the tags around it.
    Src(usize, Style),
    /// Padding where tag characters were.
    Blank,
}

/// A row after tag processing: the columns, plus a whole-row background from `{row:…}`.
pub struct Layout {
    pub cols: Vec<Out>,
    pub row_bg: Option<TagColor>,
}

pub fn named(name: &str) -> Option<TagColor> {
    Some(match name {
        "black" => TagColor::Ansi(0),
        "red" => TagColor::Ansi(9),
        "green" => TagColor::Ansi(10),
        "yellow" => TagColor::Ansi(11),
        "blue" => TagColor::Ansi(12),
        "magenta" => TagColor::Ansi(13),
        "cyan" => TagColor::Ansi(14),
        "white" => TagColor::Ansi(15),
        "gray" | "grey" => TagColor::Ansi(8),
        "orange" => TagColor::Rgb(NAMED_RGB[0]),
        "purple" => TagColor::Rgb(NAMED_RGB[1]),
        "pink" => TagColor::Rgb(NAMED_RGB[2]),
        _ => {
            let hex = name.strip_prefix('#')?;
            if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let v = u32::from_str_radix(hex, 16).ok()?;
            TagColor::Rgb([(v >> 16) as u8, (v >> 8) as u8, v as u8])
        }
    })
}

/// The instruction sessions get through `--append-system-prompt`.
pub const PROMPT: &str = "Your replies are shown in AI Terminal, which renders color tags in your text (Claude Code's markdown itself has no color). Text color: {red}...{/}, {green}...{/}, {yellow}...{/}, {blue}...{/}, {magenta}...{/}, {cyan}...{/}, {orange}...{/}, {purple}...{/}, {pink}...{/}, {gray}...{/}, {white}...{/} or {#rrggbb}...{/}. Background behind text: {bg:green}...{/} (any of those names, or {bg:#rrggbb}). Background across the whole line, e.g. for diff-style lines: {row:green}+ added line{/} and {row:red}- removed line{/}; inside such a line, mark the characters that actually changed with {bg:green}...{/} / {bg:red}...{/} (a brighter shade), like Claude Code's own diff view. Tags nest ({bg:red}{white}text{/}{/}), {/} closes the innermost one, and every tag must close on the same line. Use color when it helps the reader (status values, pass/fail, warnings, table cells, diffs you show in your reply), not everywhere. Tags do not work inside code blocks or inline code (they are shown literally there), so to show colored code or a colored diff, write the lines as plain text (not in a code block). Never put color tags in commands, file contents or anything you write to disk.";

#[derive(Clone, Copy)]
enum Tok {
    Fg(TagColor),
    Bg(TagColor),
    Row(TagColor),
    Close,
}

/// Finds `{name}`, `{bg:name}`, `{row:name}`, `{/}`, `{/name}` at `i`; returns token + length.
fn token_at(cells: &[char], i: usize) -> Option<(Tok, usize)> {
    if cells[i] != '{' {
        return None;
    }
    let mut j = i + 1;
    let mut name = String::new();
    while j < cells.len() && j - i <= 14 && cells[j] != '}' {
        name.push(cells[j]);
        j += 1;
    }
    if j >= cells.len() || cells[j] != '}' {
        return None;
    }
    let len = j - i + 1;
    if let Some(n) = name.strip_prefix('/') {
        let n = n.strip_prefix("bg:").or_else(|| n.strip_prefix("row:")).unwrap_or(n);
        return (n.is_empty() || n == "bg" || n == "row" || named(n).is_some()).then_some((Tok::Close, len));
    }
    if let Some(n) = name.strip_prefix("bg:") {
        return named(n).map(|c| (Tok::Bg(c), len));
    }
    if let Some(n) = name.strip_prefix("row:") {
        return named(n).map(|c| (Tok::Row(c), len));
    }
    named(&name).map(|c| (Tok::Fg(c), len))
}

fn is_border(c: char) -> bool {
    matches!(c, '│' | '┃' | '║' | '|' | '┆' | '┊')
}

/// Border columns of a table row (one that starts with a border), None for other rows.
fn table_borders(cells: &[char]) -> Option<Vec<usize>> {
    let first = cells.iter().position(|c| !c.is_whitespace())?;
    is_border(cells[first]).then(|| (first..cells.len()).filter(|&i| is_border(cells[i])).collect())
}

/// Whether `next` continues the paragraph on `prev`: its first word didn't fit on that row.
fn paragraph_wraps(prev: &[char], next: &[char], width: usize) -> bool {
    /// Columns the agent may leave free at the right edge.
    const MARGIN: usize = 4;
    let Some(end) = prev.iter().rposition(|c| !c.is_whitespace()) else { return false };
    let word: String = next.iter().skip_while(|c| c.is_whitespace()).take_while(|c| !c.is_whitespace()).collect();
    if word.is_empty() || matches!(word.as_str(), "-" | "*" | "+" | "•" | "●" | "⏺" | ">" | "❯" | "›") {
        return false;
    }
    end + 2 + word.chars().count() + MARGIN > width
}

/// An opening tag waiting for its closer.
struct Open {
    row: usize,
    start: usize,
    len: usize,
    tok: Tok,
}

/// Maps rows of cells to output columns (same length per row); `width` is the terminal's. None
/// for rows no paired tags touch. Tags pair within a row, a wrapped paragraph or a table cell.
pub fn layout_rows<R: AsRef<[char]>>(rows: &[R], width: usize) -> Vec<Option<Layout>> {
    let mut out: Vec<Option<Layout>> = rows.iter().map(|_| None).collect();
    if !rows.iter().any(|r| r.as_ref().contains(&'{')) {
        return out;
    }
    // Each row's segments: its table cells, or the whole row.
    let borders: Vec<Option<Vec<usize>>> = rows.iter().map(|r| table_borders(r.as_ref())).collect();
    let segments: Vec<Vec<(usize, usize)>> = rows
        .iter()
        .zip(&borders)
        .map(|(r, b)| {
            let len = r.as_ref().len();
            match b {
                Some(b) => b.iter().enumerate().map(|(k, &i)| (i + 1, b.get(k + 1).copied().unwrap_or(len))).collect(),
                None => vec![(0, len)],
            }
        })
        .collect();
    // Pair openers with closers (a stack per segment, so tags nest).
    let mut pairs: Vec<(Open, usize, usize, usize, usize)> = Vec::new(); // opener, segment, closer row / start / len
    let mut stacks: Vec<Vec<Open>> = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let cells = row.as_ref();
        let continues = r > 0
            && match (&borders[r - 1], &borders[r]) {
                (Some(a), Some(b)) => a.len() == b.len(),
                (None, None) => stacks.iter().any(|s| !s.is_empty()) && paragraph_wraps(rows[r - 1].as_ref(), cells, width),
                _ => false,
            };
        if !continues {
            stacks.clear();
        }
        stacks.resize_with(segments[r].len(), Vec::new);
        for (k, &(from, to)) in segments[r].iter().enumerate() {
            let mut i = from;
            while i < to {
                let Some((tok, len)) = token_at(&cells[..to], i) else {
                    i += 1;
                    continue;
                };
                if !matches!(tok, Tok::Close) {
                    stacks[k].push(Open { row: r, start: i, len, tok });
                } else if let Some(o) = stacks[k].pop() {
                    pairs.push((o, k, r, i, len));
                }
                i += len;
            }
        }
    }
    // Outer pairs first, so inner tags override.
    pairs.sort_by_key(|(o, ..)| (o.row, o.start));
    struct Marks {
        hidden: Vec<bool>,
        style: Vec<Style>,
        row_bg: Option<TagColor>,
    }
    let mut marks: Vec<Option<Marks>> = rows.iter().map(|_| None).collect();
    for (o, seg, close_row, cs, cl) in &pairs {
        for r in o.row..=*close_row {
            let cells = rows[r].as_ref();
            let m = marks[r].get_or_insert_with(|| Marks { hidden: vec![false; cells.len()], style: vec![Style::default(); cells.len()], row_bg: None });
            let (mut from, mut to) = segments[r][*seg];
            // Indents and cell padding around wrapped text stay unstyled.
            if r == o.row {
                from = o.start + o.len;
                m.hidden[o.start..from].fill(true);
            } else {
                while from < to && cells[from].is_whitespace() {
                    from += 1;
                }
            }
            if r == *close_row {
                to = *cs;
                m.hidden[*cs..cs + cl].fill(true);
            } else {
                while to > from && cells[to - 1].is_whitespace() {
                    to -= 1;
                }
            }
            let styled = m.style.iter_mut().take(to).skip(from);
            match o.tok {
                Tok::Fg(col) => styled.for_each(|s| s.fg = Some(col)),
                Tok::Bg(col) => styled.for_each(|s| s.bg = Some(col)),
                Tok::Row(col) => m.row_bg = Some(col),
                Tok::Close => {}
            }
        }
    }
    for (r, m) in marks.into_iter().enumerate() {
        let Some(m) = m else { continue };
        let cells = rows[r].as_ref();
        let mut cols = Vec::with_capacity(cells.len());
        let mut pending = 0;
        for (i, &c) in cells.iter().enumerate() {
            if m.hidden[i] {
                pending += 1;
                continue;
            }
            if is_border(c) {
                cols.extend(std::iter::repeat_n(Out::Blank, pending));
                pending = 0;
            }
            cols.push(Out::Src(i, m.style[i]));
        }
        cols.extend(std::iter::repeat_n(Out::Blank, pending));
        out[r] = Some(Layout { cols, row_bg: m.row_bg });
    }
    out
}

/// Text as it reads on screen: color tags removed line by line. Padding kept in front of table
/// borders (so columns still line up) and dropped at line ends.
pub fn strip(text: &str) -> String {
    let lines: Vec<(Vec<char>, &str)> = text
        .split('\n')
        .map(|line| match line.strip_suffix('\r') {
            Some(l) => (l.chars().collect(), "\r"),
            None => (line.chars().collect(), ""),
        })
        .collect();
    let rows: Vec<&[char]> = lines.iter().map(|(cells, _)| cells.as_slice()).collect();
    // The terminal width isn't known here; the longest line stands in for it.
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut out = String::with_capacity(text.len());
    for (n, ((cells, cr), lay)) in lines.iter().zip(layout_rows(&rows, width)).enumerate() {
        if n > 0 {
            out.push('\n');
        }
        match lay {
            Some(lay) => {
                let s: String = lay.cols.iter().map(|o| match o { Out::Src(i, _) => cells[*i], Out::Blank => ' ' }).collect();
                out.push_str(s.trim_end());
            }
            None => out.extend(cells),
        }
        out.push_str(cr);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(cells: &[char]) -> Option<Layout> {
        layout_rows(&[cells], cells.len()).pop().flatten()
    }

    #[test]
    fn tags_span_wrapped_table_cells() {
        let src = ["│ Native and │ {green}Mostly │ Built-in   │", "│ tiers      │ there{/}      │ {red}x{/} │", "├────────────┼───────────────┼────────────┤"];
        let rows: Vec<Vec<char>> = src.iter().map(|l| l.chars().collect()).collect();
        let lays = layout_rows(&rows, 60);
        let green: Vec<String> = lays
            .iter()
            .zip(&rows)
            .map(|(l, r)| l.iter().flat_map(|l| &l.cols).filter_map(|o| match o { Out::Src(i, s) if s.fg == Some(TagColor::Ansi(10)) => Some(r[*i]), _ => None }).collect())
            .collect();
        assert_eq!(green, ["Mostly", "there", ""]);
        assert!(lays[2].is_none());
        assert_eq!(strip(&src.join("\n")), "│ Native and │ Mostly        │ Built-in   │\n│ tiers      │ there         │ x         │\n├────────────┼───────────────┼────────────┤");
        // Another table row (past the rule) doesn't close it.
        let apart = "│ {green}a │\n├──────────┤\n│ b{/}     │";
        assert_eq!(strip(apart), apart);
    }

    #[test]
    fn tags_span_wrapped_paragraphs() {
        let rows = |l: [&str; 2]| l.map(|l| l.chars().collect::<Vec<_>>());
        let lays = layout_rows(&rows(["some {red}long text", "  goes on{/} here"]), 22);
        assert!(lays.iter().all(|l| l.is_some()));
        assert_eq!(lays[1].as_ref().unwrap().cols[1], Out::Src(1, Style::default()));
        // Not a wrap: the next word would have fit, or a new list item starts.
        assert!(layout_rows(&rows(["a {red}b", "c{/}"]), 60).iter().all(|l| l.is_none()));
        assert!(layout_rows(&rows(["some {red}long text", "- goes on{/}"]), 22).iter().all(|l| l.is_none()));
    }

    #[test]
    fn strip_removes_tags_keeps_alignment() {
        assert_eq!(strip("- {green}Last used{/}: the {blue}used{/} time\nplain {x}\r\nb"), "- Last used: the used time\nplain {x}\r\nb");
        assert_eq!(strip("│ {green}OK{/}     │ next"), "│ OK               │ next");
    }

    fn render(s: &str) -> (String, Vec<Style>, Option<TagColor>) {
        let cells: Vec<char> = s.chars().collect();
        let (cols, row) = match layout(&cells) {
            Some(l) => (l.cols, l.row_bg),
            None => ((0..cells.len()).map(|i| Out::Src(i, Style::default())).collect(), None),
        };
        let text = cols.iter().map(|o| match o { Out::Src(i, _) => cells[*i], Out::Blank => ' ' }).collect();
        let st = cols.iter().map(|o| match o { Out::Src(_, s) => *s, Out::Blank => Style::default() }).collect();
        (text, st, row)
    }

    #[test]
    fn colors_and_keeps_table_borders() {
        let src = "│ {green}OK{/}     │ next";
        let (t, s, _) = render(src);
        assert_eq!(t, "│ OK               │ next");
        assert_eq!(t.chars().count(), src.chars().count());
        assert_eq!(s[2].fg, Some(TagColor::Ansi(10)));
        assert_eq!(s[3].fg, Some(TagColor::Ansi(10)));
        assert_eq!(s[4].fg, None);
    }

    #[test]
    fn named_close_hex_and_nesting() {
        let (t, s, _) = render("{red}a{#00ff00}b{/}c{/red}");
        assert_eq!(t.trim_end(), "abc");
        assert_eq!(s[0].fg, Some(TagColor::Ansi(9)));
        assert_eq!(s[1].fg, Some(TagColor::Rgb([0, 255, 0])));
        assert_eq!(s[2].fg, Some(TagColor::Ansi(9)));
    }

    #[test]
    fn backgrounds_and_rows() {
        let (t, s, row) = render("x {bg:red}{white}err{/}{/} y");
        assert_eq!(t.trim_end(), "x err y");
        assert_eq!(s[2], Style { fg: Some(TagColor::Ansi(15)), bg: Some(TagColor::Ansi(9)) });
        assert_eq!(s[6], Style::default());
        assert_eq!(row, None);
        let (t, _, row) = render("{row:green}2808 + let a = 1;{/}");
        assert_eq!(t.trim_end(), "2808 + let a = 1;");
        assert_eq!(row, Some(TagColor::Ansi(10)));
        let (_, s, _) = render("{bg:#203a20}a{/bg}");
        assert_eq!(s[0].bg, Some(TagColor::Rgb([0x20, 0x3a, 0x20])));
    }

    #[test]
    fn leaves_code_alone() {
        assert!(layout(&"print(f\"{red} {x}\")".chars().collect::<Vec<_>>()).is_none());
        assert!(layout(&"fn main() { let red = 1; }".chars().collect::<Vec<_>>()).is_none());
        assert!(layout(&"{unknown}x{/}".chars().collect::<Vec<_>>()).is_none());
        assert!(layout(&"{bg:nope}x{/}".chars().collect::<Vec<_>>()).is_none());
    }
}
