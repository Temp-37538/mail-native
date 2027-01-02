//! A mail made ready to be one part of a page that shows a conversation. The
//! page is read as a browser does, and written again from what was read: a mail
//! that leaves a tag open, or closes one that is not its own, cannot reach the
//! mails around it. It comes after `page.rs`, and takes nothing back in.
use ego_tree::iter::Edge;
use mail_data::text::split_quote;
use scraper::{ElementRef, Html, Node, node::Element};

/// Gone with all they hold, as in `page.rs`: read again, a page could show some
/// that were not seen the first time.
const GONE: [&str; 33] = [
    "script",
    "noscript",
    "noembed",
    "noframes",
    "xmp",
    "plaintext",
    "template",
    "title",
    "iframe",
    "frame",
    "frameset",
    "object",
    "embed",
    "applet",
    "param",
    "portal",
    "fencedframe",
    "link",
    "meta",
    "base",
    "svg",
    "math",
    "audio",
    "video",
    "source",
    "track",
    "input",
    "select",
    "textarea",
    "dialog",
    "slot",
    "form",
    "button",
];
/// They hold nothing and are not closed.
const EMPTY: [&str; 6] = ["area", "br", "col", "hr", "img", "wbr"];
/// Only their own parts may be in them: no fold there.
const STRICT: [&str; 10] = ["table", "thead", "tbody", "tfoot", "tr", "colgroup", "ul", "ol", "dl", "p"];

/// Before and after the mail that an answer repeats.
const FOLD: &str = "<details style=\"margin:12px 0 0\"><summary style=\"cursor:pointer;list-style:none;font:13px/20px Inter,\
                    'Segoe UI',sans-serif;color:#989898\">Texte cité</summary><div style=\"margin-top:10px\">";
const UNFOLD: &str = "</div></details>";

fn escaped(text: &str, out: &mut String) {
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            letter => out.push(letter),
        }
    }
}

/// `image/0` of the mail at `at`, in a style: `image/2/0`.
fn placed(css: &str, at: usize) -> String {
    const NAME: &str = "image/";
    let mut out = String::with_capacity(css.len());
    let mut from = 0;
    for (found, _) in css.match_indices(NAME) {
        let before = css[..found].trim_end_matches([' ', '\'', '"', '\n', '\t']);
        if before.len() >= 4
            && before.is_char_boundary(before.len() - 4)
            && before[before.len() - 4..].eq_ignore_ascii_case("url(")
        {
            out.push_str(&css[from..found]);
            out.push_str(&format!("{NAME}{at}/"));
            from = found + NAME.len();
        }
    }
    out.push_str(&css[from..]);
    out
}

/// A style that can ask for nothing on the internet. An address there begins
/// with `http`, or with letters a browser reads as that: written `\68ttp`, or
/// cut by a tab.
fn quieted(css: &str) -> String {
    const NAME: &str = "http";
    let css = css.replace(|c: char| c == '\\' || c.is_ascii_control(), " ");
    let lower = css.to_ascii_lowercase();
    let mut out = String::with_capacity(css.len());
    let mut from = 0;
    for (found, _) in lower.match_indices(NAME) {
        out.push_str(&css[from..found]);
        out.push_str("x-none");
        from = found + NAME.len();
    }
    out.push_str(&css[from..]);
    out
}

/// The style of a mail, for its place among the others.
fn styled(css: &str, at: usize, remote: bool) -> String {
    if remote { placed(css, at) } else { placed(&quieted(css), at) }
}

/// Whether an image came with its mail.
fn is_inside(address: &str) -> bool {
    ["image/", "data:"].iter().any(|start| address.get(..start.len()).is_some_and(|a| a.eq_ignore_ascii_case(start)))
}

fn is_plain(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
}

fn attributes(element: &Element, at: usize, remote: bool, out: &mut String) {
    for (name, value) in element.attrs() {
        if !is_plain(name) || name.starts_with("on") {
            continue;
        }
        let value = match name {
            "src" | "background" | "srcset" if !remote && !is_inside(value) => continue,
            "src" | "background" if value.starts_with("image/") => value.replacen("image/", &format!("image/{at}/"), 1),
            "href" if value.starts_with("lien/") => value.replacen("lien/", &format!("lien/{at}/"), 1),
            // To a place of its own page, which is no longer one.
            // Nor to those of the page of all, which only the app writes.
            "href" if !value.contains(':') => continue,
            "style" => styled(value, at, remote),
            _ => value.to_owned(),
        };
        out.push_str(&format!(" {name}=\""));
        escaped(&value, out);
        out.push('"');
    }
}

fn has_class(element: &Element, start: &str) -> bool {
    element.classes().any(|class| class.starts_with(start))
}

/// Whether all this holds is the mail answered: what someone wrote between its
/// lines is never put out of sight.
fn is_only_quoted(part: ElementRef) -> bool {
    part.children().all(|child| match child.value() {
        Node::Text(text) => text.trim().is_empty(),
        Node::Element(element) => {
            element.name() == "blockquote"
                || ["gmail_attr", "gmail_signature", "protonmail_signature"].iter().any(|one| has_class(element, one))
                || ElementRef::wrap(child).is_none_or(|child| child.text().all(|text| text.trim().is_empty()))
        }
        _ => true,
    })
}

/// What repeats the mail answered.
enum Quote {
    /// The part itself.
    Whole,
    /// It and all that follows it, as Outlook does.
    Onward,
}

fn quote(part: ElementRef) -> Option<Quote> {
    let element = part.value();
    let id = element.id().unwrap_or_default();
    // Outlook puts what is before it out of a browser in their names: `x_`.
    if id.trim_start_matches("x_") == "divRplyFwdMsg" {
        return Some(Quote::Onward);
    }
    let is_whole = match element.name() {
        "blockquote" => has_class(element, "gmail_quote") || element.attr("type") == Some("cite"),
        "div" => {
            ["gmail_quote", "yahoo_quoted", "protonmail_quote"].iter().any(|one| has_class(element, one))
                && is_only_quoted(part)
        }
        _ => false,
    };
    is_whole.then_some(Quote::Whole)
}

/// Whether a page has no more parts one in the other than a browser shows.
/// Each one is compared with those around it: a mail made of nothing else would
/// hold the window for minutes.
fn is_shallow(html: &str) -> bool {
    const DEEPEST: usize = 1_000;
    /// Closed without a word, by the next one.
    const LOOSE: [&str; 8] = ["p", "li", "td", "th", "tr", "dt", "dd", "option"];
    let (mut depth, mut deepest) = (0_usize, 0);
    for part in html.split('<').skip(1) {
        let (closes, part) = part.strip_prefix('/').map_or((false, part), |part| (true, part));
        let name = part.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default().to_ascii_lowercase();
        if name.is_empty() || EMPTY.contains(&&*name) || LOOSE.contains(&&*name) {
            continue;
        }
        depth = if closes { depth.saturating_sub(1) } else { depth + 1 };
        deepest = deepest.max(depth);
    }
    deepest <= DEEPEST
}

/// The page of the mail at `at` of its conversation, for a part of the page of
/// all. With `folds`, the mail it repeats is folded: it is just above. None for
/// a page that no real mail has: its text is shown then.
///
/// Without `remote`, nothing in it asks for an image from the internet: the
/// lock of the page is one for all its mails, and opens for another of them.
pub fn enclosed(html: &str, at: usize, folds: bool, remote: bool) -> Option<String> {
    is_shallow(html).then(|| written(html, at, folds, remote))
}

fn written(html: &str, at: usize, folds: bool, remote: bool) -> String {
    let page = Html::parse_document(html);
    let mut out = String::with_capacity(html.len() + 256);
    // What is being left out, the part to close a fold after, and the one to
    // close it in.
    let (mut gone, mut whole, mut onward) = (None, None, None);
    let mut is_said = false;
    for edge in page.tree.root().traverse() {
        let (node, opens) = match edge {
            Edge::Open(node) => (node, true),
            Edge::Close(node) => (node, false),
        };
        if gone.is_some() {
            if !opens && gone == Some(node.id()) {
                gone = None;
            }
            continue;
        }
        let element = match node.value() {
            Node::Text(text) if opens => {
                let is_style =
                    node.parent().is_some_and(|one| one.value().as_element().is_some_and(|e| e.name() == "style"));
                match is_style {
                    // It ends at the first `</`: there can be none in it.
                    true => out.push_str(&styled(text, at, remote).replace("</", "")),
                    false => {
                        is_said |= !text.trim().is_empty();
                        escaped(text, &mut out);
                    }
                }
                continue;
            }
            Node::Element(element) => element,
            _ => continue,
        };
        let name = element.name();
        if GONE.contains(&name) {
            gone = opens.then(|| node.id());
            continue;
        }
        let name = match name {
            "html" | "head" => continue,
            // There is one already: its colours stay with it.
            "body" => "div",
            name if is_plain(name) => name,
            _ => "span",
        };
        if !opens {
            if onward == Some(node.id()) {
                out.push_str(UNFOLD);
                onward = None;
            }
            if !EMPTY.contains(&name) {
                out.push_str(&format!("</{name}>"));
            }
            if whole == Some(node.id()) {
                out.push_str(UNFOLD);
                whole = None;
            }
            continue;
        }
        is_said |= name == "img";
        let parent = node
            .parent()
            .filter(|parent| parent.value().as_element().is_some_and(|parent| !STRICT.contains(&parent.name())));
        let is_free = folds && is_said && whole.is_none() && onward.is_none();
        if let (true, Some(parent), Some(part)) = (is_free, parent, ElementRef::wrap(node)) {
            match quote(part) {
                Some(Quote::Whole) => whole = Some(node.id()),
                Some(Quote::Onward) => onward = Some(parent.id()),
                None => {}
            }
            if whole.is_some() || onward.is_some() {
                out.push_str(FOLD);
            }
        }
        out.push_str(&format!("<{name}"));
        if element.name() == "body" {
            body(element, at, remote, &mut out);
        } else {
            attributes(element, at, remote, &mut out);
        }
        out.push('>');
    }
    out
}

/// The colours a page has as a whole, for the part it becomes.
fn body(element: &Element, at: usize, remote: bool, out: &mut String) {
    let mut style = String::new();
    for (name, sets) in [("bgcolor", "background-color"), ("text", "color")] {
        let color = element.attr(name).filter(|value| value.chars().all(|c| c.is_ascii_alphanumeric() || c == '#'));
        if let Some(color) = color.filter(|color| !color.is_empty()) {
            style.push_str(&format!("{sets}:{color};"));
        }
    }
    style.push_str(&styled(element.attr("style").unwrap_or_default(), at, remote));
    if !style.is_empty() {
        out.push_str(" style=\"");
        escaped(&style, out);
        out.push('"');
    }
}

/// The same for a mail that is only text.
pub fn enclosed_text(text: &str, folds: bool) -> String {
    let (said, quoted) = if folds { split_quote(text) } else { (text, "") };
    let part = |text: &str| {
        let mut part = String::from("<div style=\"white-space:pre-wrap\">");
        escaped(text.trim_end(), &mut part);
        part + "</div>"
    };
    match quoted.is_empty() {
        true => part(said),
        false => format!("{}{FOLD}{}{UNFOLD}", part(said), part(quoted)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enclosed(html: &str, at: usize, folds: bool) -> String {
        super::enclosed(html, at, folds, true).unwrap()
    }

    #[test]
    fn a_mail_cannot_reach_those_around_it() {
        let ends =
            ["</template></div></article>", "<style>p{color:red}", "<a href=\"x", "<!-- ", "<table><tr><td>", "<b"];
        for end in ends {
            let made = enclosed(&format!("<p>Bonjour</p>{end}"), 0, true);
            assert!(!made.contains("</template") && !made.contains("article"), "{made}");
            let count = |what: &str| made.matches(what).count();
            for name in ["div", "p", "style", "table", "td", "b"] {
                assert_eq!(
                    count(&format!("<{name}>")) + count(&format!("<{name} ")),
                    count(&format!("</{name}>")),
                    "{made}"
                );
            }
            assert_eq!((count("<!--"), made.contains("Bonjour")), (0, true));
        }
        let made =
            enclosed("<style>a{}</sty</style><p onclick=x>a<template><p>b</template><iframe src=x>c</iframe>", 0, true);
        assert!(!made.contains("onclick") && !made.contains("template") && !made.contains("iframe"), "{made}");
        assert_eq!(
            made.matches("</").count(),
            made.matches("</style>").count() + made.matches("</p>").count() + made.matches("</div>").count()
        );
    }

    #[test]
    fn its_images_and_links_are_its_own() {
        let html = "<body bgcolor=\"#fff\" style=\"background:url('image/1')\"><img src=\"image/0\"><img src=\"https://a.example/image/0\">\
                    <a href=\"lien/2\">x</a><a href=\"#bas\">y</a><style>p{background:url( image/3 )} /* image/4 */</style>";
        let made = enclosed(html, 5, false);
        for part in [
            "src=\"image/5/0\"",
            "https://a.example/image/0",
            "href=\"lien/5/2\"",
            "url( image/5/3 )",
            "/* image/4 */",
            "url('image/5/1')",
            "background-color:#fff",
        ] {
            assert!(made.contains(part), "{part} : {made}");
        }
        assert!(!made.contains("#bas"));
    }

    #[test]
    fn a_mail_held_back_asks_for_nothing() {
        let html = "<body background=\"https://a.example/1\" style=\"background:URL(HTTPS://a.example/2)\">\
                    <style>p{background:url(https://a.example/3)} b{background:u\\72l('\\68ttps://a.example/4')}\
                    i{background:url('ht\ttps://a.example/5')} u{background:image-set('https://a.example/6' 1x)}</style>\
                    <img src=\"https://a.example/7\" srcset=\"https://a.example/8 2x\" alt=\"Photo\"><img src=\"image/0\">\
                    <img src=\"data:image/png;base64,AA==\"><td style=\"background:url(&#104;ttps://a.example/9)\">\
                    <p style=\"background:url(image/1);color:red\">x</p><a href=\"https://a.example/\">y</a>";
        let made = super::enclosed(html, 2, false, false).unwrap();
        let lower = made.to_lowercase();
        // The link alone: it is for a click.
        assert_eq!((lower.matches("http").count(), made.contains("href=\"https://a.example/\"")), (1, true), "{made}");
        assert!(!made.contains('\\') && !made.contains('\t'), "{made}");
        for part in
            ["src=\"image/2/0\"", "src=\"data:image/png;base64,AA==\"", "url(image/2/1);color:red", "alt=\"Photo\""]
        {
            assert!(made.contains(part), "{part} : {made}");
        }
        assert!(enclosed(html, 2, false).contains("src=\"https://a.example/7\""));
    }

    #[test]
    fn what_an_answer_repeats_is_folded() {
        let folded = |html: &str| {
            let made = enclosed(html, 1, true);
            assert_eq!(made.matches(FOLD).count(), made.matches(UNFOLD).count());
            let start = made.find(FOLD)?;
            let end = made.find(UNFOLD)?;
            assert!(made[..start].contains("Oui"), "{made}");
            Some(made[start..end].contains("Avant") && !made[end..].contains("Avant"))
        };
        let gmail = "<div dir=ltr>Oui</div><br><div class=\"gmail_quote gmail_quote_container\"><div class=gmail_attr>Le 3, Léa a écrit :<br></div>\
                     <blockquote class=gmail_quote>Avant</blockquote></div>";
        let outlook = "<div>Oui</div><hr><div id=\"divRplyFwdMsg\"><b>De :</b> Léa</div><div>Avant</div>";
        let thunderbird = "<p>Oui</p><div class=\"moz-cite-prefix\">Le 3 :</div><blockquote type=\"cite\"><p>Avant</p></blockquote><p>Suite</p>";
        for html in [gmail, outlook, thunderbird] {
            assert_eq!(folded(html), Some(true), "{html}");
            assert!(!enclosed(html, 1, false).contains(FOLD));
        }
        // Answered between the lines, or under them.
        let between = "<p>Oui</p><div class=gmail_quote><blockquote class=x>Avant</blockquote><div>Non</div></div>";
        assert_eq!(folded(between), None);
        assert_eq!(folded("<blockquote type=cite>Avant</blockquote><p>Oui</p>"), None);
    }

    #[test]
    fn a_text_is_written_as_it_is() {
        let made = enclosed_text("Oui <b> & \"co\"\n\nLe 3, Léa a écrit :\n> Avant\n", true);
        assert!(
            made.starts_with("<div style=\"white-space:pre-wrap\">Oui &lt;b&gt; &amp; &quot;co&quot;</div><details")
        );
        assert!(made.contains("&gt; Avant</div></div></details>"));
    }

    #[test]
    fn a_mail_without_end_is_not_read() {
        assert!(super::enclosed(&"<div>".repeat(200_000), 0, true, true).is_none());
        let long = "<table><tr><td>a<br><p>b".to_owned() + &"<tr><td><b>a</b><br><p>b".repeat(5_000);
        assert!(super::enclosed(&long, 0, true, true).is_some());
    }
}
