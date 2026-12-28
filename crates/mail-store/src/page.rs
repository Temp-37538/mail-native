//! The page of a mail, rid of what is not for reading: programs, forms, other
//! documents, and what would tell its sender that it was read. A browser reads
//! it next under rules of its own, set by the window (`mail-app/src/page.rs`):
//! those are the lock, this comes on top.
use lol_html::{
    RewriteStrSettings, comments, element,
    errors::RewritingError,
    html_content::{ContentType, Element},
    rewrite_str, text,
};
use mail_data::text::{is_hidden, one_line};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};
use url::Url;

pub struct Made {
    pub html: String,
    /// Whether it wants images from the internet.
    pub remote: bool,
}

/// Gone with all they hold. `noscript`, `xmp` and their kind are read in more
/// than one way: nothing may hide in them.
const GONE: &str = "script, noscript, noembed, noframes, xmp, plaintext, template, title, iframe, frame, object, \
                    embed, applet, param, portal, fencedframe, link, meta, base, svg, math, audio, video, source, track, \
                    input, select, textarea, dialog";

/// More attributes than any page needs. Each one is looked for among the
/// others: thousands would hold the window for minutes.
const MOST_ATTRIBUTES: usize = 200;

/// The page, or none when it cannot be read for sure. `image` tells the place
/// of an image inside the mail, by its id. `lying` takes the links that lead
/// elsewhere than they say.
pub fn harmless(html: &str, lying: &mut Vec<String>, image: &mut dyn FnMut(&str) -> Option<usize>) -> Option<Made> {
    let remote = Cell::new(false);
    let image = RefCell::new(image);
    let sheet = RefCell::new(String::new());
    let made = rewrite_str(
        html,
        RewriteStrSettings::new()
            .append_element_content_handler(element!(GONE, |gone| {
                gone.remove();
                Ok(())
            }))
            .append_element_content_handler(element!("form, button", |part| {
                part.remove_and_keep_content();
                Ok(())
            }))
            .append_element_content_handler(element!("*", |part| {
                if !part.removed() {
                    attributes(part, &remote, &mut **image.borrow_mut())?;
                }
                Ok(())
            }))
            .append_element_content_handler(text!("style", |chunk| {
                let mut sheet = sheet.borrow_mut();
                sheet.push_str(chunk.as_str());
                if chunk.last_in_text_node() {
                    let made = without_fonts(undecided(styles(&sheet, &remote, &mut **image.borrow_mut())));
                    chunk.replace(&made, ContentType::Html);
                    sheet.clear();
                } else {
                    chunk.remove();
                }
                Ok(())
            }))
            .append_element_content_handler(comments!("*", |comment| {
                comment.remove();
                Ok(())
            }))
            .with_strict(true),
    );
    Some(Made { html: unmask(made.ok()?, lying)?, remote: remote.get() })
}

/// Puts aside the links whose text names a site that is not where they lead.
fn unmask(html: String, lying: &mut Vec<String>) -> Option<String> {
    let links: RefCell<Vec<(String, String)>> = RefCell::default();
    let read = RewriteStrSettings::new()
        .append_element_content_handler(element!("a[href]", |link| {
            links.borrow_mut().push((link.get_attribute("href").unwrap_or_default(), String::new()));
            Ok(())
        }))
        .append_element_content_handler(text!("a[href]", |chunk| {
            if let Some((_, words)) = links.borrow_mut().last_mut() {
                words.push_str(chunk.as_str());
            }
            Ok(())
        }));
    rewrite_str(&html, read).ok()?;
    let links = links.into_inner();
    if !links.iter().any(|(to, words)| lies(to, words)) {
        return Some(html);
    }
    let mut at = 0;
    let write = RewriteStrSettings::new().append_element_content_handler(element!("a[href]", |link| {
        if let Some((to, _)) = links.get(at).filter(|(to, words)| lies(to, words)) {
            link.set_attribute("href", &format!("lien/{}", lying.len()))?;
            lying.push(plain(to));
        }
        at += 1;
        Ok(())
    }));
    rewrite_str(&html, write).ok()
}

/// Whether the text of a link is the address of another site than its own.
fn lies(to: &str, words: &str) -> bool {
    // To write a mail, or to go down the page.
    let Some(real) = site(&plain(to)) else { return false };
    let seen = one_line(&plain(words));
    let words: Vec<&str> = seen.split(' ').map(|word| word.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    let alone = words.iter().filter(|word| !word.is_empty()).count() == 1;
    let mut said = words.into_iter().filter(|word| alone || is_plainly_a_site(word)).filter_map(named_site);
    said.any(|said| owner(&said) != owner(&real))
}

/// Among other words, « fini.Merci » is no site.
fn is_plainly_a_site(word: &str) -> bool {
    const ENDS: [&str; 24] = [
        "com", "fr", "net", "org", "eu", "gouv", "io", "app", "dev", "be", "ch", "de", "uk", "es", "it", "lu", "ca",
        "ma", "dz", "tn", "info", "biz", "shop", "online",
    ];
    let host = word.split(['/', '?', '#', ':']).next().unwrap_or_default();
    ["http://", "https://", "www."].iter().any(|start| starts(word, start))
        || host.rsplit_once('.').is_some_and(|(_, end)| ENDS.contains(&&*end.to_lowercase()))
}

/// The site a text names, when it is an address and nothing else.
fn named_site(words: &str) -> Option<String> {
    // Dots of other scripts, and what joins letters, are not seen as such.
    let words: String = words.chars().filter(|c| !is_hidden(*c)).collect();
    let words = words.replace(['．', '。'], ".");
    let words = words.as_str();
    if words.contains(char::is_whitespace) || words.contains('@') {
        return None;
    }
    let schemed = starts(words, "http://") || starts(words, "https://");
    let host = if schemed { site(words)? } else { site(&format!("https://{words}"))? };
    let last = host.rsplit('.').next()?;
    let file = ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "jpg", "jpeg", "png", "zip", "txt", "csv", "html"];
    let named = last.chars().all(char::is_alphabetic) || last.starts_with("xn--");
    let is_site = host.contains('.') && last.len() > 1 && named;
    (is_site && (schemed || !file.contains(&last))).then_some(host)
}

/// `www.example.com` of `https://moi@www.example.com:443/a`, as a browser
/// reads it: letters that look like others show as `xn--…`.
pub fn site(address: &str) -> Option<String> {
    web(address)?.host_str().map(str::to_owned)
}

/// An address that a browser may be given: nothing in it is read in two ways.
pub fn web_address(address: &str) -> Option<String> {
    web(address).map(String::from)
}

/// An address of the web as a browser reads it, without the name that could be
/// put before its site to look like another.
fn web(address: &str) -> Option<Url> {
    let mut url = Url::parse(address.trim()).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
    let _ = (url.set_username(""), url.set_password(None));
    Some(url)
}

/// `example.com` of `www.example.com`, `example.co.uk` of `www.example.co.uk`
fn owner(host: &str) -> String {
    let parts: Vec<&str> = host.trim_matches('.').split('.').collect();
    let country = matches!(&parts[..], [.., second, last] if last.len() == 2 && second.len() <= 3);
    let kept = if country { 3 } else { 2 };
    parts[parts.len().saturating_sub(kept)..].join(".")
}

/// The names that HTML gives to what an address may hold.
const NAMED: [(&str, char); 33] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", ' '),
    ("period", '.'),
    ("sol", '/'),
    ("bsol", '\\'),
    ("colon", ':'),
    ("commat", '@'),
    ("num", '#'),
    ("quest", '?'),
    ("equals", '='),
    ("percnt", '%'),
    ("lowbar", '_'),
    ("hyphen", '-'),
    ("dash", '-'),
    ("comma", ','),
    ("semi", ';'),
    ("excl", '!'),
    ("lpar", '('),
    ("rpar", ')'),
    ("lsqb", '['),
    ("rsqb", ']'),
    ("Tab", ' '),
    ("NewLine", ' '),
    ("shy", '\u{ad}'),
    ("ZeroWidthSpace", '\u{200b}'),
    ("zwnj", '\u{200c}'),
    ("zwj", '\u{200d}'),
    ("lrm", '\u{200e}'),
    ("rlm", '\u{200f}'),
];

/// What is written in HTML as `&amp;` or `&#38;`.
fn plain(written: &str) -> String {
    let mut out = String::with_capacity(written.len());
    let mut rest = written;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(40).find(|(_, c)| *c == ';').map(|(end, _)| end);
        let read = end.and_then(|end| {
            let name = &rest[1..end];
            let code = match name.strip_prefix('#') {
                Some(code) if starts(code, "x") => u32::from_str_radix(&code[1..], 16).ok(),
                Some(code) => code.parse().ok(),
                None => NAMED.iter().find(|(known, _)| *known == name).map(|(_, c)| u32::from(*c)),
            };
            Some((code.and_then(char::from_u32)?, end + 1))
        });
        let (character, length) = read.unwrap_or(('&', 1));
        out.push(character);
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

/// A text among the parts of a page.
pub fn of_text(text: &str) -> String {
    let text = text.trim_end().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!("<div style=\"white-space: pre-wrap\">{text}</div>")
}

fn attributes(
    part: &mut Element,
    remote: &Cell<bool>,
    image: &mut dyn FnMut(&str) -> Option<usize>,
) -> Result<(), RewritingError> {
    if part.attributes().len() > MOST_ATTRIBUTES {
        part.remove_and_keep_content();
        return Ok(());
    }
    let names: Vec<String> = part.attributes().iter().map(|one| one.name()).collect();
    for name in names {
        let Some(value) = part.get_attribute(&name) else { continue };
        let kept = match name.as_str() {
            "href" => link(&value),
            "src" | "background" => match address(&value, image) {
                Some(Image::Inside(there)) => Some(there),
                Some(Image::Remote(_)) if name == "src" && is_spy(part) => None,
                Some(Image::Remote(there)) => {
                    remote.set(true);
                    Some(there)
                }
                None => None,
            },
            "style" => Some(styles(&value, remote, image)),
            // Where a link opens is for the window to say.
            "srcset" | "imagesrcset" | "ping" | "target" | "action" | "formaction" | "poster" | "data" | "cite"
            | "longdesc" | "attributionsrc" | "manifest" | "autofocus" | "is" | "slot" | "contenteditable"
            | "popover" => None,
            _ if name.starts_with("on") || name.contains(':') => None,
            _ => continue,
        };
        match kept {
            Some(kept) if kept == value => {}
            Some(kept) => drop(part.set_attribute(&name, &kept)),
            None => part.remove_attribute(&name),
        }
    }
    Ok(())
}

enum Image {
    Inside(String),
    Remote(String),
}

/// Values come as written: what hides its start behind `&#106;` or `%6a` is
/// not one of these, and goes.
fn starts(value: &str, with: &str) -> bool {
    value.get(..with.len()).is_some_and(|start| start.eq_ignore_ascii_case(with))
}

fn link(value: &str) -> Option<String> {
    let value = value.trim();
    // Written again as it was read: a browser cannot find another site in it.
    let web = |address: &str| web(&plain(address)).map(|url| url.as_str().replace('&', "&amp;"));
    match value {
        _ if value.starts_with("//") => web(&format!("https:{value}")),
        _ if ["http://", "https://"].iter().any(|start| starts(value, start)) => web(value),
        _ if ["mailto:", "#"].iter().any(|start| starts(value, start)) => Some(value.to_owned()),
        // `www.example.com`, which would lead nowhere.
        _ if starts(value, "www.") => web(&format!("https://{value}")),
        _ => None,
    }
}

fn address(value: &str, image: &mut dyn FnMut(&str) -> Option<usize>) -> Option<Image> {
    let value = value.trim();
    if starts(value, "cid:") {
        return Some(Image::Inside(format!("image/{}", image(&id(&value[4..]))?)));
    }
    if starts(value, "data:image/") && !starts(value, "data:image/svg") {
        return Some(Image::Inside(value.to_owned()));
    }
    if value.starts_with("//") {
        return Some(Image::Remote(format!("https:{value}")));
    }
    (starts(value, "http://") || starts(value, "https://")).then(|| Image::Remote(value.to_owned()))
}

/// Whether an image is there to be asked for, not to be seen.
fn is_spy(part: &Element) -> bool {
    let tiny = |side: &str| {
        let value = part.get_attribute(side)?;
        value.trim().trim_end_matches("px").trim().parse::<f32>().ok()
    };
    let style = part.get_attribute("style").unwrap_or_default().to_lowercase().replace([' ', '\n', '\t'], "");
    let style = format!(";{style};");
    ["width", "height"].iter().all(|side| tiny(side).is_some_and(|size| size <= 1.))
        || style.contains(";display:none")
        || [";width:1px", ";width:0"].iter().any(|one| style.contains(one))
            && [";height:1px", ";height:0"].iter().any(|one| style.contains(one))
}

/// The images inside the mail, where a style names them.
fn styles(css: &str, remote: &Cell<bool>, image: &mut dyn FnMut(&str) -> Option<usize>) -> String {
    let lower = css.to_ascii_lowercase();
    let mut wants = lower.split("url(").skip(1).map(|rest| rest.trim_start_matches([' ', '\'', '"']));
    if wants.any(|rest| ["http:", "https:", "//", "&quot;http", "&#39;http"].iter().any(|one| rest.starts_with(one))) {
        remote.set(true);
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    let mut from = 0;
    while let Some(at) = lower[from..].find("cid:") {
        let start = from + at;
        let end = css[start..].find([')', '\'', '"', ' ', '&', ';']).map_or(css.len(), |end| start + end);
        out.push_str(&css[from..start]);
        match image(&id(&css[start + 4..end])) {
            Some(place) => out.push_str(&format!("image/{place}")),
            None => out.push_str("about:blank"),
        }
        rest = &css[end..];
        from = end;
    }
    out.push_str(rest);
    out
}

/// A mail brings no font: those of the internet are never asked for, and one
/// written in the mail would be read by the browser for nothing.
fn without_fonts(css: String) -> String {
    const FACE: &str = "@font-face";
    let lower = css.to_ascii_lowercase();
    let mut out = String::with_capacity(css.len());
    let mut from = 0;
    for (at, _) in lower.match_indices(FACE) {
        out.push_str(&css[from..at]);
        // Known to no browser: it is passed over with all it holds.
        out.push_str("@x-none");
        from = at + FACE.len();
    }
    out.push_str(&css[from..]);
    out
}

/// A page is light or dark as the app says (`dark.rs`), not as Windows is.
fn undecided(css: String) -> String {
    const ASKS: &str = "prefers-color-scheme";
    let lower = css.to_ascii_lowercase();
    if !lower.contains(ASKS) {
        return css;
    }
    let mut out = String::with_capacity(css.len());
    let mut from = 0;
    for (at, _) in lower.match_indices(ASKS) {
        out.push_str(&css[from..at]);
        // Known to no browser: what depends on it is passed over.
        out.push_str("x-none");
        from = at + ASKS.len();
    }
    out.push_str(&css[from..]);
    out
}

/// The ids of the images a page shows, read in one go.
pub fn ids(html: &str) -> HashSet<String> {
    let lower = html.to_ascii_lowercase();
    let mut found = HashSet::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("cid:") {
        let start = from + at + 4;
        let end = html[start..].find(['"', '\'', ')', ' ', '>', '\n', '\r']).map_or(html.len(), |end| start + end);
        found.insert(id(&html[start..end]));
        from = end;
    }
    found
}

/// An id as the part writes it: the page may have it percent-encoded.
fn id(written: &str) -> String {
    let written = written.trim().replace("&amp;", "&");
    let bytes = written.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let coded = (bytes[at] == b'%')
            .then(|| written.get(at + 1..at + 3).and_then(|pair| u8::from_str_radix(pair, 16).ok()))
            .flatten();
        match coded {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(html: &str) -> Made {
        harmless(html, &mut Vec::new(), &mut |id| (id == "logo@x").then_some(0)).expect("a page")
    }

    #[test]
    fn nothing_that_runs_or_calls_is_left() {
        let page = made(
            "<html><head><base href=//x><meta http-equiv=refresh content='0;url=https://x'><link rel=preconnect href=https://x>\
             <script>alert(1)</script></head><body onload=alert(1)><noscript><link rel=preconnect href=https://x></noscript>\
             <svg><image href=https://x></svg><iframe src=https://x></iframe><form action=https://x><p>Bonjour</p></form>\
             <a href='&#106;avascript:alert(1)' ping=https://x target=_blank>a</a><a href=' JavaScript:alert(1)'>b</a>\
             <video poster=https://x></video></body></html>",
        );
        for word in ["script", "https://x", "//x", "onload", "ping", "target", "meta", "form", "svg"] {
            assert!(!page.html.contains(word), "{word} : {}", page.html);
        }
        assert!(page.html.contains("<p>Bonjour</p>") && !page.remote);
    }

    #[test]
    fn links_stay() {
        let page =
            made("<a href='https://a.example/?b=1&amp;c=2'>a</a><a href='//b.example'>b</a><a href='mailto:x@y'>c</a>");
        assert!(page.html.contains("https://a.example/?b=1&amp;c=2"), "{}", page.html);
        assert!(page.html.contains("https://b.example") && page.html.contains("mailto:x@y"));
    }

    #[test]
    fn images_inside_the_mail_need_no_internet() {
        let page = made(
            "<img src='cid:logo%40x'><div style=\"background:url(cid:logo@x)\"></div><style>a{b:url('cid:logo@x')}</style>",
        );
        assert_eq!(page.html.matches("image/0").count(), 3, "{}", page.html);
        assert!(!page.remote);
        assert!(made("<img src='data:image/png;base64,AA=='>").html.contains("data:image/png"));
    }

    #[test]
    fn images_from_the_internet_are_told() {
        assert!(made("<img src='https://x.example/a.png' width=600>").remote);
        assert!(made("<img src='//x.example/a.png'>").html.contains("https://x.example/a.png"));
        assert!(made("<td background='http://x.example/a.png'>").remote);
        assert!(made("<style>td { background: url( 'https://x.example/a.png' ) }</style>").remote);
        assert!(made("<p style='background:url(&quot;https://x.example/a.png&quot;)'>").remote);
        assert!(!made("<a href='https://x.example'>x</a>").remote);
    }

    #[test]
    fn a_mail_brings_no_font() {
        let page =
            made("<style>@Font-Face { font-family: a; src: url(data:font/ttf;base64,AA) } b { color: red }</style>");
        assert!(!page.html.to_lowercase().contains("font-face") && page.html.contains("b { color: red }"));
    }

    #[test]
    fn a_page_is_the_same_whether_windows_is_light_or_dark() {
        let page = made("<style>@media (Prefers-Color-Scheme: dark) { p { color: #fff } } b { color: red }</style>");
        assert!(page.html.contains("@media (x-none: dark)") && page.html.contains("b { color: red }"), "{}", page.html);
    }

    #[test]
    fn spies_are_never_asked_for() {
        for spy in
            ["width=1 height=1", "width='1px' height='1px'", "style='display: none'", "style='width:1px;height:1px'"]
        {
            let page = made(&format!("<img src='https://x.example/a.gif' {spy}>"));
            assert!(!page.remote && !page.html.contains("x.example"), "{}", page.html);
        }
    }

    #[test]
    fn a_link_that_lies_is_put_aside() {
        let mut lying = Vec::new();
        let html = "<a href='https://ok.example/a'>https://www.ok.example</a>\
                    <a href='https://piege.example/a?b&amp;c'><b>www.ma</b>banque.fr</a>\
                    <a href='https://piege.example/'>Se connecter</a><a href='https://x.example/'>plan.pdf</a>\
                    <a href='https://pi&#101;ge.example/d'>https://mabanque.fr/compte</a>";
        let page = harmless(html, &mut lying, &mut |_| None).unwrap();
        assert_eq!(lying, ["https://piege.example/a?b&c", "https://piege.example/d"], "{}", page.html);
        assert!(page.html.contains("lien/0") && page.html.contains("lien/1") && !page.html.contains("lien/2"));
    }

    #[test]
    fn a_link_cannot_lie_in_the_way_it_is_written() {
        let lying = |to: &str, words: &str| {
            let mut lying = Vec::new();
            harmless(&format!("<a href=\"{to}\">{words}</a>"), &mut lying, &mut |_| None).unwrap();
            lying.pop()
        };
        let there = Some("https://piege.example/".to_owned());
        for words in [
            "mabanque&period;fr",
            "mabanque&#0000000000000000046;fr",
            "www.mabanque.fr &gt;",
            "www.mabanque.fr\u{200b}",
            "mabanque\u{ad}.fr",
            "Aller sur www.mabanque.fr",
            "https://mabanque.fr/compte et plus",
        ] {
            assert_eq!(lying("https://piege.example", words), there, "{words}");
        }
        for words in
            ["Se connecter", "C'est fini.Merci", "piege.example", "Voir sur piege.example ici", "a@mabanque.fr"]
        {
            assert_eq!(lying("https://piege.example", words), None, "{words}");
        }
        assert_eq!(lying("https://café.fr/", "café.fr"), None);
        assert!(lying("https://mаbanque.fr/", "mabanque.fr").is_some_and(|to| to.starts_with("https://xn--")));
        for to in [
            "https://piege.example&sol;@mabanque.fr/",
            "https://mabanque.fr@piege.example/",
            "https://a:b@piege.example",
        ] {
            let page = made(&format!("<a href='{to}'>x</a>")).html;
            assert!(!page.contains("@mabanque.fr\"") || page.contains("piege.example/@"), "{page}");
            assert!(!page.contains("&sol;"), "{page}");
        }
        // What no browser opens leads nowhere.
        assert!(!made("<a href='https://piege.example&#0;.mabanque.fr/'>x</a>").html.contains("href"));
        assert!(made("<a href='https://a.example/&quot; --x'>x</a>").html.contains("https://a.example/%22%20--x"));
    }

    #[test]
    fn a_site_belongs_to_its_owner() {
        assert_eq!(owner("www.shop.co.uk"), "shop.co.uk");
        assert_eq!(owner("a.b.example.com"), "example.com");
        assert_eq!(site("https://mabanque.fr@piege.example/"), Some("piege.example".into()));
        assert_eq!(plain("a&amp;b&#x26;c&d"), "a&b&c&d");
    }

    #[test]
    fn a_text_stays_a_text() {
        assert!(of_text("a <b> & c\n").contains("a &lt;b&gt; &amp; c<"));
    }

    #[test]
    fn ids_are_found_as_written() {
        let found = ids("<img src=\"cid:a%40b\"><img src='CID:a@bc'>");
        assert_eq!(found, HashSet::from(["a@b".to_owned(), "a@bc".to_owned()]));
    }
}
