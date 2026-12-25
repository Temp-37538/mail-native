//! Where a mail shows as its sender laid it out: one page of WebView2, used
//! again for each mail. Whoever wrote the mail is unknown, so the page is
//! locked: `lock` says what it may do, and it is served from here alone.
use crate::with;
use mail_data::Page;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use zgx::{
    compose::prelude::*,
    image::ImageData,
    reactive::{Runtime, Signal},
    style::ObjectFit,
    web_view::{
        NavigationKind, NavigationRequest, SchemeHandler, SchemeRequest, SchemeResponse, SnapshotArea, WebProfile,
        WebView, WebViewEvent, WebViewOptions, WebViewSubscription, web_view,
    },
};
use zgx_desktop::TaskSpawner;

/// Its own scheme: a page has no address on the internet nor on the disk.
const SCHEME: &str = "courrier";
/// How long before the text is shown instead: no WebView2, or none that works.
const PATIENCE: Duration = Duration::from_secs(8);

/// Before the mail. Its own styles come after, and win.
fn head(original: bool, remote: bool) -> String {
    let (scheme, back, text, link, rule, thumb) = match original {
        true => ("light", "#fff", "#111", "#0b57d0", "#ddd", "#bbb"),
        false => ("dark", "#000", "#e8e8e8", "#8ab4f8", "#444", "#2a2a2a"),
    };
    // Around what a picture has of see-through: a black logo is made out. A
    // photo has none, nor the frame of a picture that is held back.
    let glow = match (original, remote) {
        (true, _) => String::new(),
        (false, remote) => {
            let held = if remote { "" } else { ":not([src^=http])" };
            format!(
                "img:not([src*=\".jp\" i]){held} {{ filter: drop-shadow(0 0 1px #fff) drop-shadow(0 0 1px #fffa) }}"
            )
        }
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Mail</title>\
         <meta name=\"color-scheme\" content=\"{scheme}\"><style>\
         html {{ background: {back}; color: {text} }}\
         body {{ margin: 0; padding: 20px; font: 15px/1.6 \"Segoe UI\", sans-serif; overflow-wrap: break-word }}\
         a {{ color: {link} }}\
         img {{ max-width: 100% }} {glow}\
         ::-webkit-scrollbar {{ width: 10px !important; height: 10px !important; background: {back} !important }}\
         ::-webkit-scrollbar-button {{ display: none !important }}\
         ::-webkit-scrollbar-track, ::-webkit-scrollbar-corner {{ background: {back} !important }}\
         ::-webkit-scrollbar-thumb {{ background: {thumb} !important; border: 2px solid {back} !important;\
         border-radius: 5px !important }}\
         ::-webkit-scrollbar-thumb:hover {{ background-color: #7d7d7d !important }}\
         blockquote {{ margin: 0 0 0 8px; padding-left: 12px; border-left: 2px solid {rule} }}\
         </style></head><body>"
    )
}

/// How long Windows takes to show again a page that was out of sight.
const BACK_IN: Duration = Duration::from_millis(100);

/// What the page may do: no program, no form, no window, no other document,
/// and no request but for its images, from the internet only when `remote`.
fn lock(remote: bool) -> String {
    let (images, more) = if remote { (" https:", "; upgrade-insecure-requests") } else { ("", "") };
    format!(
        "sandbox; default-src 'none'; img-src {SCHEME}: data:{images}; style-src 'unsafe-inline'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'{more}"
    )
}

/// The mail on the page.
#[derive(Default)]
struct Served {
    /// Another one for each showing: an earlier page gets nothing more.
    number: u64,
    page: Option<Arc<Page>>,
    remote: bool,
    /// As its sender wrote it, on white mostly, or else on black.
    original: bool,
}

impl Served {
    fn html(&self, page: &Page) -> String {
        let dark = if self.original { None } else { mail_store::dark(&page.html) };
        let head = head(dark.is_none(), self.remote);
        format!("{head}{}</body></html>", dark.as_ref().unwrap_or(&page.html))
    }

    fn address(&self) -> String {
        format!("{SCHEME}://m{}/", self.number)
    }

    fn answer(&self, request: &SchemeRequest) -> Option<SchemeResponse> {
        let page = self.page.as_ref().filter(|_| request.method == "GET")?;
        let path = request.url.strip_prefix(&self.address())?;
        let (kind, body) = match path.strip_prefix("image/") {
            Some(at) => {
                let picture = page.images.get(at.parse::<usize>().ok()?)?;
                (picture.kind.clone(), picture.bytes.clone())
            }
            None if path.is_empty() => ("text/html; charset=utf-8".into(), self.html(page).into_bytes()),
            None => return None,
        };
        let headers = [
            ("Content-Type", kind),
            ("Content-Security-Policy", lock(self.remote)),
            ("Referrer-Policy", "no-referrer".into()),
            // Else a link alone has the name of its site looked up.
            ("X-DNS-Prefetch-Control", "off".into()),
            ("X-Content-Type-Options", "nosniff".into()),
            ("Cache-Control", "no-store".into()),
        ];
        let headers = headers.map(|(name, value)| (name.to_owned(), value)).into();
        Some(SchemeResponse { status: 200, headers, body })
    }

    /// Where a link of the page leads.
    fn target(&self, url: &str) -> Option<Target> {
        if let Some(at) = url.strip_prefix(&self.address()).and_then(|path| path.strip_prefix("lien/")) {
            return Some(Target::Lying(self.page.as_ref()?.lying.get(at.parse::<usize>().ok()?)?.clone()));
        }
        let known = |scheme: &str| url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme));
        if known("mailto:") {
            return Some(Target::Mail(address_of(url)));
        }
        (known("https://") || known("http://")).then(|| Target::Site(url.to_owned()))
    }
}

/// `lea@studio.example` of `mailto:lea%40studio.example?subject=x`. The rest
/// stays out: a link does not write a mail.
fn address_of(url: &str) -> String {
    let address = url["mailto:".len()..].split('?').next().unwrap_or_default();
    address.replace("%40", "@").chars().filter(|c| c.is_alphanumeric() || "@.-_+,'".contains(*c)).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Site(String),
    /// Its text names another site.
    Lying(String),
    Mail(String),
}

type Follow = Rc<dyn Fn(Target)>;

/// Whether the page itself shows, or its image. Windows draws the page over
/// the blur of what is behind the settings: its image is blurred like the rest.
#[derive(Clone, Default)]
enum Still {
    #[default]
    Live,
    Image(Arc<ImageData>),
    /// No image could be made: better nothing than a mail that stands out.
    Hidden,
}

impl PartialEq for Still {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Image(one), Self::Image(other)) => Arc::ptr_eq(one, other),
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

pub struct Sheet {
    web: WebView,
    served: Rc<RefCell<Served>>,
    follow: Rc<RefCell<Option<Follow>>>,
    tasks: TaskSpawner,
    /// The showing that is on the page.
    drawn: Signal<u64>,
    /// The one asked for.
    wanted: Signal<u64>,
    /// Whether the images of the internet were asked for, for this mail.
    pub remote: Signal<bool>,
    /// Whether this mail shows in its own colours.
    pub original: Signal<bool>,
    /// Nothing can be shown here: the text is.
    pub broken: Signal<bool>,
    still: Signal<Still>,
    /// Whether the page itself is out of sight, for its image to be blurred:
    /// zgx draws what is over a page of WebView2 apart, and sharp.
    aside: Signal<bool>,
    began: Rc<Cell<Option<std::time::Instant>>>,
    _heard: WebViewSubscription,
}

impl Sheet {
    pub fn new(runtime: &Runtime, tasks: &TaskSpawner) -> Self {
        let served = Rc::new(RefCell::new(Served::default()));
        let serve = with!([served] move |request: SchemeRequest, responder: zgx::web_view::SchemeResponder| {
            // Dropped, it fails the request.
            if let Some(answer) = served.borrow().answer(&request) {
                responder.respond(answer);
            }
        });
        let web = WebView::new(
            runtime,
            WebViewOptions {
                // Nothing of a mail stays on the disk, nor goes to the next.
                profile: WebProfile::Ephemeral,
                inspectable: false,
                messages: false,
                new_windows: false,
                schemes: vec![SchemeHandler::new(SCHEME, serve)],
                ..Default::default()
            },
        );
        let follow: Rc<RefCell<Option<Follow>>> = Rc::default();
        web.set_navigation_policy(with!([served, follow] move |request: &NavigationRequest| {
            if request.main_frame && request.url == served.borrow().address() {
                return true;
            }
            // Only a click leads anywhere, and never on this page.
            let link = (request.main_frame && request.kind == NavigationKind::Link)
                .then(|| served.borrow().target(&request.url))
                .flatten();
            let follow = follow.borrow().clone();
            if let (Some(link), Some(follow)) = (link, follow) {
                follow(link);
            }
            false
        }));
        let (drawn, broken) = (runtime.signal(0), runtime.signal(false));
        let began: Rc<Cell<Option<std::time::Instant>>> = Rc::default();
        let heard = web.on_event(with!([served, drawn, broken, began] move |event| {
            let WebViewEvent::NavigationFinished { url } = event else { return };
            let served = served.borrow();
            if *url == served.address() {
                drawn.set(served.number);
                broken.set(false);
                if let Some(began) = began.take() {
                    measure(&format!("page {} : {} ms\n", served.number, began.elapsed().as_millis()));
                }
            }
        }));
        Self {
            web,
            served,
            follow,
            tasks: tasks.clone(),
            drawn,
            wanted: runtime.signal(0),
            remote: runtime.signal(false),
            original: runtime.signal(false),
            broken,
            still: runtime.signal(Still::Live),
            aside: runtime.signal(false),
            began,
            _heard: heard,
        }
    }

    /// Who hears a click on a link.
    pub fn hear(&self, follow: impl Fn(Target) + 'static) {
        *self.follow.borrow_mut() = Some(Rc::new(follow));
    }

    /// Puts a mail on the page, in place of the one before.
    pub fn show(&self, page: &Arc<Page>, remote: bool) {
        self.draw(page.clone(), remote, false);
    }

    /// The same mail, with its images from the internet.
    pub fn show_images(&self) {
        let (page, original) = (self.served.borrow().page.clone(), self.served.borrow().original);
        if let Some(page) = page {
            self.draw(page, true, original);
        }
    }

    /// The same mail in its own colours, or back on black.
    pub fn show_original(&self, original: bool) {
        let (page, remote) = (self.served.borrow().page.clone(), self.served.borrow().remote);
        if let Some(page) = page {
            self.draw(page, remote, original);
        }
    }

    fn draw(&self, page: Arc<Page>, remote: bool, original: bool) {
        let number = self.served.borrow().number + 1;
        *self.served.borrow_mut() = Served { number, page: Some(page), remote, original };
        self.original.set(original);
        self.began.set(Some(std::time::Instant::now()));
        self.wanted.set(number);
        self.remote.set(remote);
        self.web.load_url(self.served.borrow().address());
        let (drawn, wanted, broken) = (self.drawn.clone(), self.wanted.clone(), self.broken.clone());
        self.tasks.spawn(async move {
            zgx::timer::sleep(PATIENCE).await;
            if wanted.with_untracked(|wanted| *wanted == number) && drawn.with_untracked(|drawn| *drawn != number) {
                broken.set(true);
            }
        });
    }

    /// Whether the mail asked for is on the page.
    pub fn is_drawn(&self) -> bool {
        self.wanted.get() == self.drawn.get()
    }

    /// Whether the mouse is over the page.
    #[allow(dead_code)]
    pub fn is_pointed(&self) -> bool {
        self.web.pointer().is_some()
    }

    /// What the page says of itself, for the same.
    #[allow(dead_code)]
    pub fn says(&self) -> String {
        self.web.state().with_untracked(|state| {
            format!("{} loading {} progress {} error {:?}", state.url, state.loading, state.progress, state.error)
        })
    }

    /// Has the image of the page show in its place, while `needed` holds.
    pub fn freeze(&self, needed: impl Fn() -> bool + 'static) {
        let (still, aside, tasks) = (self.still.clone(), self.aside.clone(), self.tasks.clone());
        self.web.snapshot(SnapshotArea::Visible, move |image| {
            // It takes a moment: the settings may be closed already.
            let essai = std::env::var("MAIL_ESSAI").unwrap_or_default();
            measure(&format!("reponse {essai} : {:?} {}\n", image.as_ref().map(|i| (i.width(), i.height())), needed()));
            if needed() {
                let image = match &*essai {
                    "b" | "c" => image.map(|image| Arc::new(blurred(&image))),
                    _ => image,
                };
                if essai == "c" {
                    still.set(image.map_or(Still::Hidden, Still::Image));
                    return;
                }
                if essai == "d" {
                    still.set(image.map_or(Still::Hidden, Still::Image));
                    tasks.spawn(async move {
                        zgx::timer::sleep(Duration::from_millis(400)).await;
                        aside.set(true);
                    });
                    return;
                }
                if let Err(error) = &image {
                    measure(&format!("pas d'image de la page : {error}\n"));
                }
                still.set(image.map_or(Still::Hidden, Still::Image));
                aside.set(true);
            }
        });
    }

    /// The page comes back under its image, which then goes.
    pub fn thaw(&self) {
        if !self.aside.set(false) {
            self.still.set(Still::Live);
            return;
        }
        let (still, aside) = (self.still.clone(), self.aside.clone());
        self.tasks.spawn(async move {
            zgx::timer::sleep(BACK_IN).await;
            if !aside.with_untracked(|aside| *aside) {
                still.set(Still::Live);
            }
        });
    }

    pub fn view(&self) -> View {
        let (drawn, wanted) = (self.drawn.clone(), self.wanted.clone());
        // Until the mail is there, not the one before. Covered, not faded: zgx
        // gives a page that is not drawn no place, and WebView2 waits for one.
        let cover = switch_or_none(
            move || drawn.get() != wanted.get(),
            |waiting, _| waiting.then(|| div().w_full().h_full().bg(rgb(0))),
        );
        // Empty, it is still over the page: the pointer goes through it.
        let cover = cover.w_full().h_full().pointer_events(false);
        let still = self.still.clone();
        let still = switch_or_none(
            move || still.get(),
            |still, _| match still {
                Still::Live => None,
                Still::Image(page) => Some(image("Le mail", page).w_full().h_full().object_fit(ObjectFit::Fill)),
                Still::Hidden => Some(div().w_full().h_full().bg(rgb(0))),
            },
        );
        let still = still.w_full().h_full().pointer_events(false);
        let (aside, web) = (self.aside.clone(), self.web.clone());
        // Taken away, not faded: as long as it has a place, what is over it is
        // drawn apart.
        let page =
            switch_or_none(move || aside.get(), move |aside, _| (!aside).then(|| web_view(&web).w_full().h_full()));
        overlay().child(page.w_full().h_full()).child(cover).child(still)
    }

    /// Where the link under the pointer leads.
    pub fn pointed(&self) -> Option<String> {
        let url = self.web.hovered_link()?;
        Some(match self.served.borrow().target(&url)? {
            Target::Site(url) | Target::Lying(url) => url,
            Target::Mail(address) => address,
        })
    }
}

/// PROVISOIRE
fn blurred(image: &ImageData) -> ImageData {
    const STEP: usize = 8;
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (nw, nh) = (w.div_ceil(STEP), h.div_ceil(STEP));
    let pixels = image.pixels_now();
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let (mut sum, mut count) = ([0_u32; 3], 0);
            for py in y * STEP..((y + 1) * STEP).min(h) {
                for px in x * STEP..((x + 1) * STEP).min(w) {
                    let at = (py * w + px) * 4;
                    (0..3).for_each(|c| sum[c] += u32::from(pixels[at + c]));
                    count += 1;
                }
            }
            out.extend(sum.map(|c| (c / count) as u8));
            out.push(255);
        }
    }
    ImageData::new(nw as u32, nh as u32, out).unwrap()
}

/// For the trials on Windows: how long pages take.
fn measure(line: &str) {
    use std::io::Write;
    let Some(file) = std::env::var_os("MAIL_MESURE") else { return };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_data::Picture;

    fn served(remote: bool) -> Served {
        let picture = Picture { kind: "image/png".into(), bytes: vec![1, 2] };
        let page = Page {
            html: "<p>x</p>".into(),
            images: vec![picture],
            remote: true,
            lying: vec!["https://p.example/".into()],
        };
        Served { number: 3, page: Some(Arc::new(page)), remote, original: false }
    }

    fn get(url: &str) -> SchemeRequest {
        SchemeRequest { url: url.into(), method: "GET".into(), ..Default::default() }
    }

    fn rule(answer: &SchemeResponse) -> &str {
        let (_, rule) = answer.headers.iter().find(|(name, _)| name == "Content-Security-Policy").unwrap();
        rule
    }

    #[test]
    fn a_page_is_served_locked() {
        let answer = served(false).answer(&get("courrier://m3/")).unwrap();
        assert!(rule(&answer).starts_with("sandbox; default-src 'none'; img-src courrier: data:;"));
        assert!(!rule(&answer).contains("http") && !rule(&answer).contains("allow-"));
        assert!(
            rule(&served(true).answer(&get("courrier://m3/")).unwrap()).contains("img-src courrier: data: https:;")
        );
    }

    #[test]
    fn a_mail_is_on_black_or_in_its_own_colours() {
        let body = |original| {
            let html = "<p style=\"color:#000\">x</p>".into();
            let page = Page { html, images: Vec::new(), remote: false, lying: Vec::new() };
            let served = Served { page: Some(Arc::new(page)), original, ..served(false) };
            let answer = served.answer(&get("courrier://m3/")).unwrap();
            assert!(rule(&answer).starts_with("sandbox; default-src 'none';"));
            String::from_utf8(answer.body).unwrap()
        };
        assert!(body(false).contains("background: #000;") && body(false).contains("color:#e8e8e8"));
        assert!(body(true).contains("background: #fff;") && body(true).contains("color:#000"));
    }

    #[test]
    fn nothing_else_is_served() {
        let served = served(false);
        assert_eq!(served.answer(&get("courrier://m3/image/0")).unwrap().body, [1, 2]);
        for url in ["courrier://m2/", "courrier://m3/image/1", "courrier://m3/autre", "courrier://m3/image/../0"] {
            assert_eq!(served.answer(&get(url)), None, "{url}");
        }
        assert_eq!(served.answer(&SchemeRequest { method: "POST".into(), ..get("courrier://m3/") }), None);
    }

    #[test]
    fn links_lead_where_they_should() {
        let served = served(false);
        assert_eq!(served.target("https://a.example/"), Some(Target::Site("https://a.example/".into())));
        assert_eq!(served.target("courrier://m3/lien/0"), Some(Target::Lying("https://p.example/".into())));
        assert_eq!(served.target("mailto:lea%40a.example?body=x"), Some(Target::Mail("lea@a.example".into())));
        for url in ["file:///C:/a.exe", "javascript:x", "ms-settings:", "courrier://m3/lien/7", "courrier://m2/lien/0"]
        {
            assert_eq!(served.target(url), None, "{url}");
        }
    }
}
