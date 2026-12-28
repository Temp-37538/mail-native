//! The layout of a mail being written: its bold parts, and its lists, which are
//! lines of the text that begin with `• ` or `1. `. What is sent has it as
//! HTML, beside the text as typed.
use std::{fmt::Write, ops::Range};

pub const BULLET: &str = "• ";

/// The parts of a text that are bold, in bytes: in order, apart, none empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bold(Vec<Range<usize>>);

impl Bold {
    /// Those that make sense in this text: they may come from a file.
    pub fn of(parts: impl IntoIterator<Item = Range<usize>>, text: &str) -> Self {
        let mut bold = Self::default();
        for part in parts {
            if part.start < part.end && text.is_char_boundary(part.start) && text.is_char_boundary(part.end) {
                bold.set(part, true);
            }
        }
        bold
    }

    pub fn parts(&self) -> &[Range<usize>] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set(&mut self, part: Range<usize>, on: bool) {
        if part.is_empty() {
            return;
        }
        let mut parts: Vec<Range<usize>> = Vec::with_capacity(self.0.len() + 1);
        let around = self.0.iter().flat_map(|one| {
            [one.start..one.end.min(part.start), one.start.max(part.end)..one.end]
                .into_iter()
                .filter(|one| !one.is_empty())
        });
        parts.extend(around);
        if on {
            parts.push(part);
        }
        parts.sort_by_key(|one| one.start);
        *self = Self::joined(parts);
    }

    /// Those that touch are one.
    fn joined(parts: Vec<Range<usize>>) -> Self {
        let mut joined: Vec<Range<usize>> = Vec::with_capacity(parts.len());
        for one in parts {
            match joined.last_mut() {
                Some(last) if last.end >= one.start => last.end = last.end.max(one.end),
                _ => joined.push(one),
            }
        }
        Self(joined)
    }

    /// Whether the letter that begins there is bold.
    pub fn has(&self, at: usize) -> bool {
        self.0.iter().any(|part| part.contains(&at))
    }

    /// Whether what is typed at the end of this text goes on in bold.
    pub fn goes_on(&self, before: &str) -> bool {
        before.char_indices().next_back().is_some_and(|(at, _)| self.has(at))
    }

    /// Whether all the letters of this part are.
    pub fn covers(&self, text: &str, part: Range<usize>) -> bool {
        let mut letters = text[part.clone()]
            .char_indices()
            .filter(|(_, c)| !c.is_whitespace())
            .map(|(at, _)| part.start + at)
            .peekable();
        letters.peek().is_some() && letters.all(|at| self.has(at))
    }

    /// Follows the text, where `len` bytes take the place of a part.
    pub fn replaced(&mut self, part: Range<usize>, len: usize, on: bool) {
        let mut parts = Vec::with_capacity(self.0.len() + 1);
        for one in &self.0 {
            // What was before it stays, and what was after follows.
            let before = one.start..one.end.min(part.start);
            let after = one.start.max(part.end)..one.end;
            parts.extend((!before.is_empty()).then_some(before));
            parts.extend((!after.is_empty()).then(|| after.start - part.len() + len..after.end - part.len() + len));
        }
        *self = if len == 0 { Self::joined(parts) } else { Self(parts) };
        self.set(part.start..part.start + len, on);
    }

    /// The parts within one of a text, from its start.
    pub fn within(&self, part: Range<usize>) -> Self {
        let cut = |one: &Range<usize>| one.start.max(part.start)..one.end.min(part.end);
        let inside = self.0.iter().map(cut).filter(|one| one.start < one.end);
        Self(inside.map(|one| one.start - part.start..one.end - part.start).collect())
    }

    /// Adds those of a text put there, where nothing was bold.
    pub fn add(&mut self, at: usize, other: &Self) {
        for part in &other.0 {
            self.set(at + part.start..at + part.end, true);
        }
    }
}

/// What begins a line of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(u32),
}

impl Marker {
    /// The one that begins a line, and its length.
    pub fn of(line: &str) -> Option<(Self, usize)> {
        if line.starts_with(BULLET) {
            return Some((Self::Bullet, BULLET.len()));
        }
        // Not a year that ends a sentence.
        let digits = line.bytes().take(4).take_while(u8::is_ascii_digit).count();
        let number = (1..=3).contains(&digits) && line[digits..].starts_with(". ");
        Some((Self::Number(line.get(..digits).filter(|_| number)?.parse().ok()?), digits + 2))
    }

    pub fn text(self) -> String {
        match self {
            Self::Bullet => BULLET.to_owned(),
            Self::Number(number) => format!("{number}. "),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Bullet => Self::Bullet,
            Self::Number(number) => Self::Number(number + 1),
        }
    }

    pub fn is_like(self, other: Self) -> bool {
        matches!((self, other), (Self::Bullet, Self::Bullet) | (Self::Number(_), Self::Number(_)))
    }
}

/// How deep a line is quoted, and what follows.
fn quoted(line: &str) -> (usize, usize) {
    let (mut depth, mut at) = (0, 0);
    while line[at..].starts_with('>') {
        depth += 1;
        at += 1;
        at += usize::from(line[at..].starts_with(' '));
    }
    (depth, at)
}

const PAGE: &str = "font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:1.5";
const QUOTE: &str = "margin:0 0 0 8px;padding-left:12px;border-left:2px solid #ccc";
const LIST: &str = "margin:0;padding-left:28px";

/// The mail as a page, or nothing when its text says it all.
pub fn html(text: &str, bold: &Bold) -> Option<String> {
    let has_list = || text.lines().any(|line| Marker::of(line).is_some());
    if bold.is_empty() && !has_list() {
        return None;
    }
    let mut page =
        format!("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"></head><body><div style=\"{PAGE}\">\n");
    let mut depth = 0;
    let mut list: Option<Marker> = None;
    let mut at = 0;
    let answered = answered(text);
    let mut is_answered = false;
    for whole in text.split('\n') {
        let start = at;
        at += whole.len() + 1;
        let line = whole.strip_suffix('\r').unwrap_or(whole);
        let (now, skipped) = quoted(line);
        let marker = Marker::of(&line[skipped..]);
        let goes_on = now == depth && marker.zip(list).is_some_and(|((new, _), old)| new.is_like(old));
        if !goes_on && let Some(old) = list.take() {
            page += close(old);
        }
        if !is_answered && answered.is_some_and(|from| start >= from) {
            page += "<div class=\"gmail_quote\">\n";
            is_answered = true;
        }
        while depth < now {
            let _ = writeln!(page, "<blockquote style=\"{QUOTE}\">");
            depth += 1;
        }
        while depth > now {
            page += "</blockquote>\n";
            depth -= 1;
        }
        let from = skipped + marker.map_or(0, |(_, len)| len);
        let part = start + from..start + line.len();
        let words = written(&text[part.clone()], &bold.within(part));
        let Some((marker, _)) = marker else {
            let class = if is_answered && depth == 0 { " class=\"gmail_attr\"" } else { "" };
            let _ = writeln!(page, "<div{class}>{}</div>", if words.is_empty() { "<br>" } else { &words });
            continue;
        };
        if !goes_on {
            let tag = if marker == Marker::Bullet { "ul" } else { "ol" };
            let _ = writeln!(page, "<{tag} style=\"{LIST}\">");
        }
        match marker {
            Marker::Bullet => page += "<li>",
            Marker::Number(number) => drop(write!(page, "<li value=\"{number}\">")),
        }
        page += &words;
        page += "</li>\n";
        list = Some(marker);
    }
    if let Some(old) = list {
        page += close(old);
    }
    page += &"</blockquote>\n".repeat(depth);
    if is_answered {
        page += "</div>\n";
    }
    page += "</div></body></html>\n";
    Some(page)
}

/// Where the mail answered begins, when nothing is written under it. In a page
/// it is named as Gmail does: mail programs, this one too, fold it by that.
fn answered(text: &str) -> Option<usize> {
    let mut from = None;
    let mut end = text.len();
    for line in text.split('\n').rev() {
        let start = end - line.len();
        end = start.saturating_sub(1);
        match line.trim_end() {
            "" => {}
            line if line.starts_with('>') => from = Some(start),
            // « Le 3 janvier 2026, Léa a écrit : »
            line if from.is_some() && line.starts_with("Le ") && line.ends_with(':') => return Some(start),
            _ => break,
        }
    }
    from
}

fn close(list: Marker) -> &'static str {
    if list == Marker::Bullet { "</ul>\n" } else { "</ol>\n" }
}

/// The words of a line, with what is bold and the addresses of the web, which
/// not every reader finds by itself in a page.
fn written(line: &str, bold: &Bold) -> String {
    let mut out = String::new();
    let mut at = 0;
    for link in links(line) {
        piece(&mut out, line, at..link.start, bold);
        let _ = write!(out, "<a href=\"{}\">", escaped(&line[link.clone()], false));
        piece(&mut out, line, link.clone(), bold);
        out += "</a>";
        at = link.end;
    }
    piece(&mut out, line, at..line.len(), bold);
    out
}

fn piece(out: &mut String, line: &str, part: Range<usize>, bold: &Bold) {
    let mut at = part.start;
    for strong in bold.within(part.clone()).parts() {
        let strong = part.start + strong.start..part.start + strong.end;
        *out += &escaped(&line[at..strong.start], at == 0);
        let _ = write!(out, "<b>{}</b>", escaped(&line[strong.clone()], strong.start == 0));
        at = strong.end;
    }
    *out += &escaped(&line[at..part.end], at == 0);
}

fn links(line: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = ["https://", "http://"].iter().filter_map(|begin| line[from..].find(begin)).min() {
        let start = from + start;
        let stops = |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"');
        let end = line[start..].find(stops).map_or(line.len(), |len| start + len);
        let link = line[start..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'', '»', '”']);
        if !link.ends_with("//") {
            found.push(start..start + link.len());
        }
        from = end;
    }
    found
}

/// A page shows several blanks as one, and none at the start of a line.
fn escaped(text: &str, is_start: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut after_blank = is_start;
    for letter in text.chars() {
        match letter {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\t' => out += "&nbsp;&nbsp;&nbsp;&nbsp;",
            ' ' if after_blank => out += "&nbsp;",
            other => out.push(other),
        }
        after_blank = letter == ' ' && !after_blank;
    }
    out
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn bold(parts: &[Range<usize>]) -> Bold {
        Bold(parts.to_vec())
    }

    #[test]
    fn parts_join_and_part() {
        let mut one = Bold::default();
        one.set(2..4, true);
        one.set(6..8, true);
        one.set(4..6, true);
        assert_eq!(one, bold(&[2..8]));
        one.set(3..5, false);
        assert_eq!(one, bold(&[2..3, 5..8]));
        one.set(0..9, false);
        assert!(one.is_empty());
        // From a file that another version, or a hand, changed.
        assert_eq!(Bold::of([0..1, 0..2, 2..90], "éa"), bold(&[0..2]));
    }

    #[test]
    fn parts_follow_what_is_typed() {
        let after = |part: Range<usize>, len, on| {
            let mut one = bold(&[2..4, 6..8]);
            one.replaced(part, len, on);
            one
        };
        assert_eq!(after(0..0, 3, false), bold(&[5..7, 9..11]));
        assert_eq!(after(4..4, 1, true), bold(&[2..5, 7..9]));
        assert_eq!(after(4..4, 1, false), bold(&[2..4, 7..9]));
        assert_eq!(after(2..2, 1, false), bold(&[3..5, 7..9]));
        assert_eq!(after(3..3, 1, false), bold(&[2..3, 4..5, 7..9]));
        assert_eq!(after(3..7, 0, false), bold(&[2..4]));
        assert_eq!(after(3..7, 2, false), bold(&[2..3, 5..6]));
        assert_eq!(after(0..9, 1, false), Bold::default());
        assert_eq!(after(8..9, 0, false), bold(&[2..4, 6..8]));
    }

    #[test]
    fn a_part_is_bold_when_all_its_letters_are() {
        let one = bold(&[0..2, 3..5]);
        assert!(one.covers("ab cd e", 0..5) && !one.covers("ab cd e", 0..7) && !one.covers("ab cd e", 2..3));
        assert!(one.goes_on("ab") && !one.goes_on("ab ") && !one.goes_on(""));
    }

    #[test]
    fn a_line_of_a_list_is_known() {
        assert_eq!(Marker::of("• lait"), Some((Marker::Bullet, 4)));
        assert_eq!(Marker::of("12. lait"), Some((Marker::Number(12), 4)));
        for line in ["", "•lait", "1.5", "1.", "2026. Fin", "a. b", "é"] {
            assert_eq!(Marker::of(line), None, "{line}");
        }
    }

    #[test]
    fn only_a_mail_with_a_layout_becomes_a_page() {
        assert_eq!(html("Bonjour,\n\n> • cité\n- tiret", &Bold::default()), None);
        assert!(html("• un", &Bold::default()).is_some());
        assert!(html("un", &bold(&[0..2])).is_some());
    }

    fn inside(text: &str, bold: &Bold) -> String {
        let page = html(text, bold).unwrap();
        let (_, rest) = page.split_once("1.5\">\n").unwrap();
        rest.strip_suffix("</div></body></html>\n")
            .unwrap()
            .replace(&format!(" style=\"{QUOTE}\""), "")
            .replace(&format!(" style=\"{LIST}\""), "")
    }

    #[test]
    fn a_page_says_what_the_text_does() {
        assert_eq!(
            inside("Un <b> & deux\n\nfin", &bold(&[3..6])),
            "<div>Un <b>&lt;b&gt;</b> &amp; deux</div>\n<div><br></div>\n<div>fin</div>\n"
        );
        // Bold over a marker, and over two lines.
        assert_eq!(
            inside("• un\n• deux\n3. trois\nfin", &bold(&[0..12])),
            "<ul>\n<li><b>un</b></li>\n<li><b>d</b>eux</li>\n</ul>\n<ol>\n<li value=\"3\">trois</li>\n</ol>\n<div>fin</div>\n"
        );
        assert_eq!(
            inside("a\n> b\n>> c\n> • d\ne", &bold(&[0..1])),
            "<div><b>a</b></div>\n<blockquote>\n<div>b</div>\n<blockquote>\n<div>c</div>\n</blockquote>\n<ul>\n\
             <li>d</li>\n</ul>\n</blockquote>\n<div>e</div>\n"
        );
        assert_eq!(inside("  a   b", &bold(&[2..3])), "<div>&nbsp; <b>a</b> &nbsp; b</div>\n");
    }

    #[test]
    fn the_mail_answered_is_named_for_those_that_fold_it() {
        let page = |text: &str| html(text, &Bold::of(Some(0..1), text)).unwrap();
        let answer = page("Oui\n\nZoe\n\nLe 3 mai, Léa a écrit :\n> Alors ?\n> \n> > Bon\n");
        let (typed, quote) = answer.split_once("<div class=\"gmail_quote\">\n").unwrap();
        assert!(typed.contains("Zoe") && !typed.contains("Léa"), "{typed}");
        assert!(quote.starts_with("<div class=\"gmail_attr\">Le 3 mai, Léa a écrit :</div>\n<blockquote"), "{quote}");
        assert_eq!(answer.matches("<div").count(), answer.matches("</div>").count());
        // Written under it, or handed on: it stays in sight.
        for text in ["Oui\n> Alors ?\nNon", "Oui\n\n---- Mail transféré ----\nDe : Léa\n\nBonjour", "Oui"] {
            assert!(!page(text).contains("gmail_"), "{text}");
        }
    }

    #[test]
    fn addresses_of_the_web_become_links() {
        assert_eq!(
            inside("x (http://a.example/?a=1&b=\"2). https:// ok", &bold(&[0..1])),
            "<div><b>x</b> (<a href=\"http://a.example/?a=1&amp;b=\">http://a.example/?a=1&amp;b=</a>&quot;2). https:// ok</div>\n"
        );
        assert_eq!(
            inside("https://a.example.", &bold(&[8..9])),
            "<div><a href=\"https://a.example\">https://<b>a</b>.example</a>.</div>\n"
        );
    }
}
