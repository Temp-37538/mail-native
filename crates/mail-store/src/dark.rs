//! The page of a mail on the dark grey of the app. Each colour is changed alone, for
//! what it paints: a background becomes dark, a text light, a rule faint.
//! Whatever text is on whatever background, it can then be read, and a green
//! button stays green. Only colours change: what `page.rs` took out is not
//! brought back.
use cssparser::{
    ParseError, Parser, ParserInput, Token,
    color::{parse_hash_color, parse_named_color},
};
use lol_html::{RewriteStrSettings, element, html_content::ContentType, rewrite_str, text};
use std::cell::RefCell;

/// The background of the app, that of its pages too (`sheet.rs`).
const PAGE: [u8; 3] = [24; 3];

/// The page, or none when it cannot be read for sure.
pub fn dark(html: &str) -> Option<String> {
    let sheet = RefCell::new(String::new());
    let settings = RewriteStrSettings::new()
        .append_element_content_handler(element!("*", |part| {
            let names: Vec<String> = part.attributes().iter().map(|one| one.name()).collect();
            for name in names {
                let Some(value) = part.get_attribute(&name) else { continue };
                let made = match name.as_str() {
                    "style" => Some(repaint(&value)),
                    "bgcolor" => written(&value, Paint::Back),
                    "color" | "text" | "link" | "vlink" | "alink" => written(&value, Paint::Text),
                    "bordercolor" => written(&value, Paint::Rule),
                    _ => None,
                };
                if let Some(made) = made.filter(|made| *made != value) {
                    part.set_attribute(&name, &made)?;
                }
            }
            Ok(())
        }))
        .append_element_content_handler(text!("style", |chunk| {
            let mut sheet = sheet.borrow_mut();
            sheet.push_str(chunk.as_str());
            if chunk.last_in_text_node() {
                chunk.replace(&repaint(&sheet), ContentType::Html);
                sheet.clear();
            } else {
                chunk.remove();
            }
            Ok(())
        }))
        .with_strict(true);
    rewrite_str(html, settings).ok()
}

/// What a colour is for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    Back,
    Text,
    Rule,
}

/// What a declaration sets.
#[derive(Clone, Copy, PartialEq)]
enum Sets {
    Paint(Paint),
    /// Left out: the page is dark, whatever the mail wants.
    Gone,
    Other,
}

fn sets(name: &str) -> Sets {
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "background" | "background-color" | "background-image" => Sets::Paint(Paint::Back),
        "color" | "-webkit-text-fill-color" | "text-decoration" | "text-decoration-color" => Sets::Paint(Paint::Text),
        "color-scheme" => Sets::Gone,
        // Any of these would undo the scrollbars of the app.
        _ if name.starts_with("scrollbar-") => Sets::Gone,
        _ if ["border", "outline", "column-rule"].iter().any(|start| name.starts_with(start)) => {
            Sets::Paint(Paint::Rule)
        }
        _ => Sets::Other,
    }
}

/// Blocks one in the other past this keep their colours: each one is a call
/// inside another, and thousands would end the program.
const DEEPEST: usize = 32;

/// The styles of a page, or of one of its parts, in other colours.
fn repaint(css: &str) -> String {
    let mut input = ParserInput::new(css);
    let mut out = String::with_capacity(css.len());
    walk(&mut Parser::new(&mut input), None, 0, &mut out);
    out
}

/// Copies what it reads but for the colours. `within` is what the declaration
/// around sets; without one, declarations are looked for.
fn walk(css: &mut Parser, within: Option<Sets>, depth: usize, out: &mut String) {
    let mut now = within.unwrap_or(Sets::Other);
    // Where a declaration may begin, and its name once read.
    let mut fresh = true;
    let mut named: Option<Sets> = None;
    // `&#039;`, in an attribute, is no colour.
    let mut coded = false;
    loop {
        let start = css.position();
        let Ok(token) = css.next_including_whitespace_and_comments().cloned() else { break };
        let paint = match now {
            Sets::Paint(paint) if !coded => Some(paint),
            _ => None,
        };
        coded = token == Token::Delim('&');
        let close = match &token {
            Token::Function(_) | Token::ParenthesisBlock => ")",
            Token::SquareBracketBlock => "]",
            Token::CurlyBracketBlock => "}",
            _ => "",
        };
        if !close.is_empty() {
            let opening = css.slice_from(start).to_owned();
            if let (Token::Function(name), Some(paint)) = (&token, paint)
                && let Some(space) = space(name)
            {
                let color = css.parse_nested_block(|css| Ok::<_, ParseError<()>>(parts(css, space)));
                match color {
                    Ok(Some(color)) => out.push_str(&color.repainted(paint).written()),
                    _ => out.push_str(css.slice_from(start)),
                }
                continue;
            }
            let block = token == Token::CurlyBracketBlock;
            if depth >= DEEPEST {
                let _ = css.parse_nested_block(|css| {
                    while css.next().is_ok() {}
                    Ok::<_, ParseError<()>>(())
                });
                out.push_str(css.slice_from(start));
                continue;
            }
            let mut inside = String::new();
            let _ = css.parse_nested_block(|css| {
                walk(css, (!block).then_some(now), depth + 1, &mut inside);
                Ok::<_, ParseError<()>>(())
            });
            if now != Sets::Gone || block {
                out.push_str(&opening);
                out.push_str(&inside);
                out.push_str(close);
            }
            if block && within.is_none() {
                (now, fresh, named) = (Sets::Other, true, None);
            }
            continue;
        }
        let made = match (&token, paint) {
            (Token::Hash(value) | Token::IDHash(value), Some(paint)) => parse_hash_color(value.as_bytes())
                .ok()
                .map(|(r, g, b, alpha)| Color { rgb: [r, g, b], alpha }.repainted(paint).written()),
            (Token::Ident(name), Some(paint)) => parse_named_color(name)
                .ok()
                .map(|(r, g, b)| Color { rgb: [r, g, b], alpha: 1. }.repainted(paint).written()),
            _ => None,
        };
        if within.is_none() {
            match &token {
                Token::Semicolon => (now, fresh, named) = (Sets::Other, true, None),
                Token::WhiteSpace(_) | Token::Comment(_) => {}
                Token::Ident(name) if fresh => (fresh, named) = (false, Some(sets(name))),
                Token::Colon => {
                    if let Some(sets) = named.take() {
                        now = sets;
                    }
                }
                _ => (fresh, named) = (false, None),
            }
        }
        match made {
            Some(made) => out.push_str(&made),
            None if now == Sets::Gone && token != Token::Colon => {}
            None => out.push_str(css.slice_from(start)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Space {
    Rgb,
    Hsl,
}

fn space(function: &str) -> Option<Space> {
    match function.to_ascii_lowercase().as_str() {
        "rgb" | "rgba" => Some(Space::Rgb),
        "hsl" | "hsla" => Some(Space::Hsl),
        _ => None,
    }
}

/// What is between the parentheses of `rgb(…)` or `hsl(…)`.
fn parts(css: &mut Parser, space: Space) -> Option<Color> {
    let mut values = Vec::new();
    while let Ok(token) = css.next() {
        values.push(match token {
            Token::Number { value, .. } => (*value, false),
            Token::Percentage { unit_value, .. } => (*unit_value, true),
            Token::Dimension { value, unit, .. } if unit.eq_ignore_ascii_case("deg") => (*value, false),
            Token::Comma | Token::Delim('/') => continue,
            _ => return None,
        });
    }
    let (one, two, three, alpha) = match values[..] {
        [one, two, three] => (one, two, three, 1.),
        [one, two, three, (alpha, _)] => (one, two, three, alpha.clamp(0., 1.)),
        _ => return None,
    };
    let rgb = match space {
        Space::Rgb => {
            [one, two, three].map(|(value, percent)| if percent { value * 255. } else { value }.round() as u8)
        }
        Space::Hsl => {
            let whole = |(value, percent): (f32, bool)| if percent { value } else { value / 100. }.clamp(0., 1.);
            let (hue, sat, light) = (one.0.rem_euclid(360.) / 30., whole(two), whole(three));
            let reach = sat * light.min(1. - light);
            [0., 8., 4.].map(|n| {
                let k = (n + hue) % 12.;
                ((light - reach * (k - 3.).min(9. - k).clamp(-1., 1.)) * 255.).round() as u8
            })
        }
    };
    Some(Color { rgb, alpha })
}

/// The colour of an attribute, which may go without its `#`.
fn written(value: &str, paint: Paint) -> Option<String> {
    let value = value.trim();
    let hash = value.strip_prefix('#').unwrap_or(value);
    let (r, g, b) =
        parse_named_color(value).or_else(|()| parse_hash_color(hash.as_bytes()).map(|(r, g, b, _)| (r, g, b))).ok()?;
    Some(Color { rgb: [r, g, b], alpha: 1. }.repainted(paint).written())
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Color {
    rgb: [u8; 3],
    alpha: f32,
}

impl Color {
    fn repainted(self, paint: Paint) -> Self {
        let [before, a, b] = lab(self.rgb);
        let light = match paint {
            // White is the page, and what is nearly white is told from it.
            Paint::Back if before >= 0.99 => return Self { rgb: PAGE, ..self },
            Paint::Back if before > 0.56 => 0.25 + (1. - before) * (0.31 / 0.44),
            Paint::Text if before < 0.75 => 0.93 - before * 0.24,
            Paint::Rule => 0.32 + (1. - before) * 0.56,
            _ => return self,
        };
        // The hue is kept, and as much of its strength as there is: less for a
        // background, where a pale beige would make a strong brown.
        let mut kept = if paint == Paint::Back { 0.6 } else { 1. };
        while kept > 0. {
            if let Some(rgb) = srgb([light, a * kept, b * kept]) {
                return Self { rgb, ..self };
            }
            kept -= 0.05;
        }
        let grey = srgb([light, 0., 0.]).unwrap_or(self.rgb);
        Self { rgb: grey, ..self }
    }

    fn written(self) -> String {
        let [r, g, b] = self.rgb;
        match (self.alpha * 255.).round() as u8 {
            255 => format!("#{r:02x}{g:02x}{b:02x}"),
            alpha => format!("#{r:02x}{g:02x}{b:02x}{alpha:02x}"),
        }
    }
}

/// OKLab, where a lightness is the same to the eye whatever the hue:
/// <https://bottosson.github.io/posts/oklab/>
fn lab(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|part| {
        let part = f32::from(part) / 255.;
        if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// None for a colour that no screen shows.
fn srgb([light, a, b]: [f32; 3]) -> Option<[u8; 3]> {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let linear = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    linear.iter().all(|part| (-0.002..=1.002).contains(part)).then(|| {
        linear.map(|part| {
            let part = part.clamp(0., 1.);
            let part = if part <= 0.003_130_8 { part * 12.92 } else { 1.055 * part.powf(1. / 2.4) - 0.055 };
            (part * 255.).round() as u8
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As WCAG measures it: 4.5 is read with ease.
    fn contrast(one: [u8; 3], other: [u8; 3]) -> f32 {
        let light = |rgb: [u8; 3]| {
            let [r, g, b] = rgb.map(|part| {
                let part = f32::from(part) / 255.;
                if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (one, other) = (light(one), light(other));
        one.max(other) / one.min(other)
    }

    fn made(rgb: [u8; 3], paint: Paint) -> [u8; 3] {
        Color { rgb, alpha: 1. }.repainted(paint).rgb
    }

    #[test]
    fn a_white_page_turns_dark_and_its_text_light() {
        assert_eq!(
            repaint("background-color:#FFF;color:rgb(0,0,0);margin:0"),
            "background-color:#181818;color:#e8e8e8;margin:0"
        );
        assert_eq!(
            repaint("background: white url(\"a#fff\") no-repeat"),
            "background: #181818 url(\"a#fff\") no-repeat"
        );
    }

    #[test]
    fn what_is_dark_already_and_a_green_button_stay() {
        assert_eq!(repaint("background:#1f883d;color:#ffffff"), "background:#1f883d;color:#ffffff");
        assert_eq!(repaint("background:#0d1117;color:#e6edf3"), "background:#0d1117;color:#e6edf3");
    }

    #[test]
    fn any_text_is_read_on_any_background() {
        let steps = [0, 64, 128, 192, 255];
        let all = || (0..125).map(|n: usize| [n / 25, n / 5 % 5, n % 5].map(|at| steps[at]));
        for back in all() {
            for text in all() {
                let (seen, on) = (made(text, Paint::Text), made(back, Paint::Back));
                // Two strong colours of one lightness: rare, and as bad on white.
                assert!(contrast(seen, on) >= 1.8, "{text:?} on {back:?}: {seen:?} on {on:?}");
            }
            assert!(contrast([232; 3], made(back, Paint::Back)) >= 3.4, "{back:?}");
            assert!(contrast(made(back, Paint::Text), PAGE) >= 7., "{back:?}");
        }
    }

    #[test]
    fn only_colours_change() {
        for same in [
            "white-space:nowrap;font-family:&quot;Red Hat&quot;,sans-serif;width:100%",
            "@media (max-width:600px){#fade .red:hover>a[href=\"x\"]{width:100% !important}}",
            "background:url(&#039;image/0&#039;)",
            "background:var(--x,url(image/0))",
            "--color:#fff",
        ] {
            assert_eq!(repaint(same), same);
        }
        assert_eq!(
            repaint("@media print{a:hover{color:black !important;}} /* white */ td{BORDER:1px solid #000}"),
            "@media print{a:hover{color:#e8e8e8 !important;}} /* white */ td{BORDER:1px solid #d7d7d7}"
        );
        assert_eq!(
            repaint("font-family:&quot;Segoe UI&quot;;color:black"),
            "font-family:&quot;Segoe UI&quot;;color:#e8e8e8"
        );
        assert_eq!(repaint("background:linear-gradient(90deg, #fff, rgba(255,255,255,.5))"), {
            "background:linear-gradient(90deg, #181818, #18181880)"
        });
    }

    #[test]
    fn the_mail_does_not_choose_between_light_and_dark() {
        assert_eq!(repaint(":root{color-scheme:light only;color:red}").matches("light").count(), 0);
        assert!(!repaint("html{scrollbar-color:red white}").contains("red"));
    }

    #[test]
    fn colours_are_read_however_they_are_written() {
        let hsl = |css: &str| {
            let mut input = ParserInput::new(css);
            parts(&mut Parser::new(&mut input), Space::Hsl).unwrap().rgb
        };
        assert_eq!(hsl("0, 100%, 50%"), [255, 0, 0]);
        assert_eq!(hsl("210deg 50% 40% / 0.5"), [51, 102, 153]);
        assert_eq!(written("FFFFFF", Paint::Back).as_deref(), Some("#181818"));
        assert_eq!(written("White", Paint::Back).as_deref(), Some("#181818"));
        assert_eq!(written("ma couleur", Paint::Back), None);
    }

    #[test]
    fn a_page_is_repainted_everywhere() {
        let html = "<style>td { color: #000 }</style><table bgcolor=\"#ffffff\"><td style=\"color:#000\"><font color=black>a</font>";
        let page = dark(html).unwrap();
        assert_eq!(page.matches("#e8e8e8").count(), 3, "{page}");
        assert!(page.contains("bgcolor=\"#181818\""), "{page}");
    }
}
