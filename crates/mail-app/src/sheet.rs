//! Where a mail shows as its sender laid it out: one page of WebView2, used
//! again for each mail. Whoever wrote the mail is unknown, so the page is
//! locked: `lock` says what it may do, and it is served from here alone.
use crate::{tasks::Tasks, with};
use mail_data::{Page, text};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    future::poll_fn,
    pin::pin,
    rc::Rc,
    sync::{Arc, LazyLock},
    task::{Poll, Waker},
    time::{Duration, Instant},
};
use zgx::{
    compose::prelude::*,
    image::ImageData,
    reactive::{Runtime, Signal},
    scene::Color,
    style::ObjectFit,
    web_view::{
        NavigationKind, NavigationRequest, SchemeHandler, SchemeRequest, SchemeResponse, SnapshotArea, WebProfile,
        WebView, WebViewEvent, WebViewOptions, WebViewSubscription, web_view,
    },
};

/// Behind the mails, and behind the whole window.
pub const BACKGROUND: Color = Color(24, 24, 24, 255);
/// Its own scheme: a page has no address on the internet nor on the disk.
const SCHEME: &str = "courrier";
/// The letters of the app, by their weight: a page has the same ones.
pub const FONTS: [(u16, &[u8]); 3] = [
    (400, include_bytes!("../assets/fonts/Inter-Regular.ttf")),
    (500, include_bytes!("../assets/fonts/Inter-Medium.ttf")),
    (600, include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
];
/// The font the app gives to the mails it lays out, for those who receive them.
/// Read here, they have that of the app, like the others.
const SENT_IN: &str = "font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:1.5";
/// How long before the text is shown instead: no WebView2, or none that works.
const PATIENCE: Duration = Duration::from_secs(8);

/// What the parts of a mail look like, when it does not say.
fn parts(original: bool, remote: bool) -> String {
    let (link, rule) = if original { ("#0b57d0", "#ddd") } else { ("#8ab4f8", "#444") };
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
        "a {{ color: {link} }} img {{ max-width: 100% }} {glow}\
         blockquote {{ margin: 0 0 0 8px; padding-left: 12px; border-left: 2px solid {rule} }}"
    )
}

/// The letters of the app, for a page: written in it, as WebView2 lets a page
/// that is locked, so from nowhere, ask for no font, not even here.
fn faces() -> &'static str {
    static FACES: LazyLock<String> = LazyLock::new(|| {
        let face = |(weight, font): (u16, &[u8])| {
            // The heaviest is for all that is bold.
            let weights = if weight == 600 { "600 900".to_owned() } else { weight.to_string() };
            let font = base64(font);
            format!(
                "@font-face {{ font-family: Inter; font-weight: {weights}; src: url(data:font/ttf;base64,{font}) }}"
            )
        };
        FONTS.map(face).concat()
    });
    &FACES
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let all = three.iter().fold(0_usize, |all, byte| all << 8 | *byte as usize) << (8 * (3 - three.len()));
        for at in 0..4 {
            out.push(if at <= three.len() { LETTERS[all >> (18 - 6 * at) & 63] as char } else { '=' });
        }
    }
    out
}

/// The page of a mail without the font the app wrote it in.
pub fn in_our_font(html: &str) -> Cow<'_, str> {
    if html.contains(SENT_IN) { html.replace(SENT_IN, "").into() } else { html.into() }
}

/// Before the mail. Its own styles come after, and win.
fn head(original: bool, remote: bool) -> String {
    let (scheme, back, text, thumb) = match original {
        true => ("light", "#fff", "#111", "#bbb"),
        false => ("dark", "#181818", "#e8e8e8", "#3a3a3a"),
    };
    let (parts, faces) = (parts(original, remote), faces());
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Mail</title>\
         <meta name=\"color-scheme\" content=\"{scheme}\"><style>{faces}\
         html {{ background: {back}; color: {text} }}\
         body {{ margin: 0; padding: 20px; font: 15px/1.67 Inter, \"Segoe UI\", sans-serif; overflow-wrap: break-word }}\
         {parts}\
         ::-webkit-scrollbar {{ width: 10px !important; height: 10px !important; background: {back} !important }}\
         ::-webkit-scrollbar-button {{ display: none !important }}\
         ::-webkit-scrollbar-track, ::-webkit-scrollbar-corner {{ background: {back} !important }}\
         ::-webkit-scrollbar-thumb {{ background: {thumb} !important; border: 2px solid {back} !important;\
         border-radius: 5px !important }}\
         ::-webkit-scrollbar-thumb:hover {{ background-color: #7d7d7d !important }}\
         </style></head><body>"
    )
}

/// How long Windows takes to show again a page that was out of sight.
const BACK_IN: Duration = Duration::from_millis(100);
/// How long until what is put under the page is on the screen: three frames.
/// Without a graphics card, one alone takes half a second: the trials on
/// Windows say how long to wait.
static SHOWN_IN: LazyLock<Duration> = LazyLock::new(|| {
    let slow = std::env::var("MAIL_IMAGE_LENTE").ok().and_then(|time| time.parse().ok());
    Duration::from_millis(slow.unwrap_or(50))
});
/// How long the settings wait for the image of the page.
const LONGEST_WAIT: Duration = Duration::from_millis(400);
/// How long an image asked for ahead is still that of the page.
const FRESH: Duration = Duration::from_secs(1);

/// What the page may do: no program, no form, no window, no other document,
/// and no request but for its images, from the internet only when `remote`.
/// Its fonts are written in it: those of the app, `page.rs` takes out the others.
fn lock(remote: bool) -> String {
    let (images, more) = if remote { (" https:", "; upgrade-insecure-requests") } else { ("", "") };
    format!(
        "sandbox; default-src 'none'; img-src {SCHEME}: data:{images}; font-src data:; \
         style-src 'unsafe-inline'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'{more}"
    )
}

/// Mails that one page shows, each shut in its own part of it.
pub trait Mails {
    /// The one the page begins with.
    fn first(&self) -> usize;
    fn page(&self, at: usize) -> Option<&Arc<Page>>;
    /// All of them. Only those that `images` tells, by their place, may ask the
    /// internet for theirs: the lock is open for all as soon as it is for one.
    /// `parts` are the styles each one starts from, on white or else on dark
    /// grey.
    fn html(&self, original: bool, images: &[bool], parts: &dyn Fn(bool) -> String) -> String;
}

/// What a page is made of.
#[derive(Clone)]
pub enum Content {
    Mail(Arc<Page>),
    Conversation(Rc<dyn Mails>),
}

impl Content {
    /// Whether the mail at this place wants images from the internet that are
    /// held back.
    fn is_held(&self, at: usize, shows: bool) -> bool {
        let page = match self {
            Self::Mail(page) => Some(page),
            Self::Conversation(mails) => mails.page(at),
        };
        !shows && page.is_some_and(|page| page.remote)
    }
}

/// The mail on the page, or those of its conversation.
#[derive(Default)]
struct Served {
    /// Another one for each showing: an earlier page gets nothing more.
    number: u64,
    content: Option<Content>,
    /// Which of its mails show their images from the internet.
    images: Vec<bool>,
    /// As its sender wrote it, on white mostly, or else on dark grey.
    original: bool,
}

impl Served {
    fn is_remote(&self) -> bool {
        self.images.contains(&true)
    }

    fn html(&self, content: &Content) -> String {
        let page = match content {
            Content::Mail(page) => page,
            Content::Conversation(mails) => {
                let mails = mails.html(self.original, &self.images, &|is_light| parts(is_light, self.is_remote()));
                return format!("{}{mails}</body></html>", head(false, self.is_remote()));
            }
        };
        let html = in_our_font(&page.html);
        let dark = if self.original { None } else { mail_store::dark(&html) };
        let head = head(dark.is_none(), self.is_remote());
        format!("{head}{}</body></html>", dark.as_deref().unwrap_or(&html))
    }

    fn address(&self) -> String {
        format!("{SCHEME}://m{}/", self.number)
    }

    /// Where it begins too: a mail of a conversation.
    fn start(&self) -> String {
        match &self.content {
            Some(Content::Conversation(mails)) if mails.first() > 0 => format!("{}#m{}", self.address(), mails.first()),
            _ => self.address(),
        }
    }

    /// The page a part of an address is about, and its number there: `3`, or
    /// `1/3` for the second mail of a conversation.
    fn part(&self, path: &str) -> Option<(&Arc<Page>, usize)> {
        match self.content.as_ref()? {
            Content::Mail(page) => Some((page, path.parse().ok()?)),
            Content::Conversation(mails) => {
                let (mail, at) = path.split_once('/')?;
                Some((mails.page(mail.parse().ok()?)?, at.parse().ok()?))
            }
        }
    }

    /// What the page of a conversation offers around its mails.
    fn offered(&self, path: &str) -> Option<Target> {
        if !matches!(self.content, Some(Content::Conversation(_))) {
            return None;
        }
        let two = |path: &str| path.split_once('/').and_then(|(mail, at)| Some((mail.parse().ok()?, at.parse().ok()?)));
        let file = |path, save| two(path).map(|(mail, file)| Target::File { mail, file, save });
        match path.split_once('/') {
            None if path == "avant" => Some(Target::Earlier),
            Some(("repondre", at)) => at.parse().ok().map(Target::Answer),
            Some(("tous", at)) => at.parse().ok().map(Target::AnswerAll),
            Some(("transferer", at)) => at.parse().ok().map(Target::Forward),
            Some(("fichier", path)) => file(path, false),
            Some(("garder", path)) => file(path, true),
            _ => None,
        }
    }

    fn answer(&self, request: &SchemeRequest) -> Option<SchemeResponse> {
        let content = self.content.as_ref().filter(|_| request.method == "GET")?;
        let path = without_place(&request.url).strip_prefix(&self.address())?;
        let (kind, body) = match path.strip_prefix("image/") {
            Some(at) => {
                let (page, at) = self.part(at)?;
                let picture = page.images.get(at)?;
                (picture.kind.clone(), picture.bytes.clone())
            }
            None if path.is_empty() => ("text/html; charset=utf-8".into(), self.html(content).into_bytes()),
            None => return None,
        };
        let headers = [
            ("Content-Type", kind),
            ("Content-Security-Policy", lock(self.is_remote())),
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
        if let Some(path) = url.strip_prefix(&self.address()) {
            let Some(at) = path.strip_prefix("lien/") else { return self.offered(path) };
            let (page, at) = self.part(at)?;
            return Some(Target::Lying(page.lying.get(at)?.clone()));
        }
        let known = |scheme: &str| url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme));
        if known("mailto:") {
            return Some(Target::Mail(address_of(url)));
        }
        (known("https://") || known("http://")).then(|| Target::Site(url.to_owned()))
    }
}

/// An address without the place in its page.
fn without_place(url: &str) -> &str {
    url.split('#').next().unwrap_or_default()
}

/// `lea@studio.example` of `mailto:lea%40studio.example?subject=x`. The rest
/// stays out, other people included: a link in a mail does not write one.
fn address_of(url: &str) -> String {
    let to = url["mailto:".len()..].split('?').next().unwrap_or_default();
    let to = to.replace("%40", "@").replace("%2B", "+").replace("%2C", ",");
    text::people(&to).next().filter(|first| !first.contains('%')).and_then(text::address_of).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Site(String),
    /// Its text names another site.
    Lying(String),
    Mail(String),
    /// Of a conversation, by the place of its mails: the older ones, an answer
    /// to one or to all those it went to, a file of one.
    Earlier,
    Answer(usize),
    AnswerAll(usize),
    Forward(usize),
    File {
        mail: usize,
        file: usize,
        save: bool,
    },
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

/// The image of the page, asked for: it takes a moment.
struct Shot {
    /// The showing it is of.
    number: u64,
    began: Instant,
    image: RefCell<Option<Still>>,
    waiting: RefCell<Option<Waker>>,
}

impl Shot {
    /// Waits for it, no longer than `most`.
    async fn image(&self, most: Duration) -> Option<Still> {
        let mut late = pin!(zgx::timer::sleep(most));
        poll_fn(|cx| {
            let image = self.image.take();
            if image.is_some() || late.as_mut().poll(cx).is_ready() {
                return Poll::Ready(image);
            }
            *self.waiting.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// While it lives, the page has a place in the window.
struct Placed {
    places: Rc<Cell<usize>>,
    still: Signal<Still>,
    aside: Signal<bool>,
    over: Signal<bool>,
}

impl Drop for Placed {
    fn drop(&mut self) {
        self.places.set(self.places.get() - 1);
        // The next one to show is not this one.
        if self.places.get() == 0 {
            self.aside.set(false);
            self.over.set(false);
            self.still.set(Still::Live);
        }
    }
}

pub struct Sheet {
    web: WebView,
    served: Rc<RefCell<Served>>,
    follow: Rc<RefCell<Option<Follow>>>,
    tasks: Tasks,
    /// The showing that is on the page.
    drawn: Signal<u64>,
    /// The one asked for.
    wanted: Signal<u64>,
    /// Whether images of the internet are held back, until asked for.
    pub held: Signal<bool>,
    /// Whether this mail shows in its own colours.
    pub original: Signal<bool>,
    /// Nothing can be shown here: the text is.
    pub broken: Signal<bool>,
    still: Signal<Still>,
    /// Whether the page itself is out of sight, for its image to be blurred:
    /// zgx draws what is over a page of WebView2 apart, and sharp.
    aside: Signal<bool>,
    /// Whether its image is over the page that comes back, and not only under.
    over: Signal<bool>,
    /// How many places it has in the window: two at most, from a mail to the next.
    places: Rc<Cell<usize>>,
    /// Its image, asked for ahead.
    ahead: RefCell<Option<Rc<Shot>>>,
    covering: Rc<Cell<bool>>,
    freezing: Rc<Cell<bool>>,
    began: Rc<Cell<Option<Instant>>>,
    _heard: WebViewSubscription,
}

impl Sheet {
    pub fn new(runtime: &Runtime, tasks: &Tasks) -> Self {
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
            if request.main_frame && request.url == served.borrow().start() {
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
        let began: Rc<Cell<Option<Instant>>> = Rc::default();
        let heard = web.on_event(with!([served, drawn, broken, began] move |event| {
            let WebViewEvent::NavigationFinished { url } = event else { return };
            let served = served.borrow();
            if without_place(url) == served.address() {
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
            held: runtime.signal(false),
            original: runtime.signal(false),
            broken,
            still: runtime.signal(Still::Live),
            aside: runtime.signal(false),
            over: runtime.signal(false),
            places: Rc::default(),
            ahead: RefCell::default(),
            covering: Rc::default(),
            freezing: Rc::default(),
            began,
            _heard: heard,
        }
    }

    /// Who hears a click on a link.
    pub fn hear(&self, follow: impl Fn(Target) + 'static) {
        *self.follow.borrow_mut() = Some(Rc::new(follow));
    }

    /// Puts a mail or a conversation on the page, in place of the one before.
    /// `images` tells which of its mails show those from the internet.
    pub fn show(&self, content: Content, images: Vec<bool>) {
        self.draw(content, images, false);
    }

    /// The same mail, with these images from the internet.
    pub fn show_images(&self, images: Vec<bool>) {
        let (content, original) = (self.served.borrow().content.clone(), self.served.borrow().original);
        if let Some(content) = content {
            self.draw(content, images, original);
        }
    }

    /// The same mail in its own colours, or back on dark grey.
    pub fn show_original(&self, original: bool) {
        let (content, images) = (self.served.borrow().content.clone(), self.served.borrow().images.clone());
        if let Some(content) = content {
            self.draw(content, images, original);
        }
    }

    fn draw(&self, content: Content, images: Vec<bool>, original: bool) {
        let held = images.iter().enumerate().any(|(at, shows)| content.is_held(at, *shows));
        let number = self.served.borrow().number + 1;
        *self.served.borrow_mut() = Served { number, content: Some(content), images, original };
        self.original.set(original);
        self.began.set(Some(Instant::now()));
        self.wanted.set(number);
        self.held.set(held);
        self.web.load_url(self.served.borrow().start());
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

    /// Whether its image shows in its place.
    pub fn is_image(&self) -> bool {
        self.still.with_untracked(|still| *still != Still::Live)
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

    /// The page has its place in the window, until what this gives is dropped.
    pub fn placed(&self) -> impl Drop + 'static {
        self.places.set(self.places.get() + 1);
        let (still, aside, over) = (self.still.clone(), self.aside.clone(), self.over.clone());
        Placed { places: self.places.clone(), still, aside, over }
    }

    /// Whether the page itself shows, with nothing in its place.
    fn is_bare(&self) -> bool {
        self.places.get() > 0 && !self.is_image()
    }

    fn shoot(&self) -> Rc<Shot> {
        let shot = Rc::new(Shot {
            number: self.served.borrow().number,
            began: Instant::now(),
            image: RefCell::default(),
            waiting: RefCell::default(),
        });
        let asked = shot.clone();
        self.web.snapshot(SnapshotArea::Visible, move |image| {
            let took = asked.began.elapsed().as_millis();
            measure(&match &image {
                Ok(_) => format!("image de la page : {took} ms\n"),
                Err(error) => format!("pas d'image de la page : {error}\n"),
            });
            *asked.image.borrow_mut() = Some(image.map_or(Still::Hidden, Still::Image));
            if let Some(waiting) = asked.waiting.take() {
                waiting.wake();
            }
        });
        shot
    }

    /// Asks for the image of the page ahead of `cover`: the button is pressed.
    pub fn prepare(&self) {
        if self.is_bare() {
            *self.ahead.borrow_mut() = Some(self.shoot());
        }
    }

    /// Puts the image of the page in its place, then goes on. Reading that
    /// image holds the window up, so nothing may move before. Goes on at once
    /// without a page, and without its image if that is too long to come.
    pub fn cover(&self, then: impl FnOnce() + 'static) {
        if !self.is_bare() {
            return then();
        }
        if self.covering.replace(true) {
            return;
        }
        let number = self.served.borrow().number;
        let ahead = self.ahead.take().filter(|shot| shot.number == number && shot.began.elapsed() < FRESH);
        let shot = ahead.unwrap_or_else(|| self.shoot());
        let (served, places, covering) = (self.served.clone(), self.places.clone(), self.covering.clone());
        let (still, aside) = (self.still.clone(), self.aside.clone());
        self.tasks.spawn(async move {
            let is_same = || places.get() > 0 && served.borrow().number == number;
            if let Some(image) = shot.image(LONGEST_WAIT).await.filter(|_| is_same()) {
                still.set(image);
                // Under the page before the page goes: no gap between the two.
                zgx::timer::sleep(*SHOWN_IN).await;
                if is_same() {
                    aside.set(true);
                } else {
                    still.set(Still::Live);
                }
            }
            covering.set(false);
            then();
        });
    }

    /// Has the image of the page show in its place, while `needed` holds.
    pub fn freeze(&self, needed: impl Fn() -> bool + 'static) {
        // There already, from `cover`, or not gone since the last time.
        if self.is_image() {
            self.aside.set(true);
            return;
        }
        if self.freezing.replace(true) {
            return;
        }
        let (shot, freezing) = (self.shoot(), self.freezing.clone());
        let (still, aside) = (self.still.clone(), self.aside.clone());
        self.tasks.spawn(async move {
            let image = shot.image(PATIENCE).await;
            freezing.set(false);
            // It takes a moment: the settings may be closed already.
            if !needed() {
                return;
            }
            still.set(image.unwrap_or(Still::Hidden));
            zgx::timer::sleep(*SHOWN_IN).await;
            if needed() {
                aside.set(true);
            }
        });
    }

    /// The page comes back under its image, which then goes.
    pub fn thaw(&self) {
        self.over.set(self.is_image());
        self.aside.set(false);
        if !self.is_image() {
            return;
        }
        let (still, aside, over) = (self.still.clone(), self.aside.clone(), self.over.clone());
        self.tasks.spawn(async move {
            zgx::timer::sleep(BACK_IN).await;
            if !aside.with_untracked(|aside| *aside) {
                still.set(Still::Live);
                over.set(false);
            }
        });
    }

    pub fn view(&self) -> View {
        let (drawn, wanted) = (self.drawn.clone(), self.wanted.clone());
        // Until the mail is there, not the one before. Covered, not faded: zgx
        // gives a page that is not drawn no place, and WebView2 waits for one.
        let cover = switch_or_none(
            move || drawn.get() != wanted.get(),
            |waiting, _| waiting.then(|| div().w_full().h_full().bg(BACKGROUND)),
        );
        // Empty, it is still over the page: the pointer goes through it.
        let cover = cover.w_full().h_full().pointer_events(false);
        // Windows shows the page, and what is over it, apart from the rest of
        // the window: an image that waits under it is there the moment it goes.
        let image_if = |shows: Rc<dyn Fn() -> bool>| {
            let still = self.still.clone();
            let image = switch_or_none(
                move || if shows() { still.get() } else { Still::Live },
                |still, _| match still {
                    Still::Live => None,
                    Still::Image(page) => Some(image("Le mail", page).w_full().h_full().object_fit(ObjectFit::Fill)),
                    Still::Hidden => Some(div().w_full().h_full().bg(BACKGROUND)),
                },
            );
            image.w_full().h_full().pointer_events(false)
        };
        let over = self.over.clone();
        let (under, over) = (image_if(Rc::new(|| true)), image_if(Rc::new(move || over.get())));
        let (aside, web) = (self.aside.clone(), self.web.clone());
        // Taken away, not faded: as long as it has a place, what is over it is
        // drawn apart.
        let page =
            switch_or_none(move || aside.get(), move |aside, _| (!aside).then(|| web_view(&web).w_full().h_full()));
        overlay().child(under).child(page.w_full().h_full()).child(cover).child(over)
    }

    /// Where the link under the pointer leads.
    pub fn pointed(&self) -> Option<Target> {
        let url = self.web.hovered_link()?;
        let target = self.served.borrow().target(&url)?;
        matches!(target, Target::Site(_) | Target::Lying(_) | Target::Mail(_)).then_some(target)
    }
}

/// For the trials on Windows: how long pages take, and what the blur is over.
pub fn measure(line: &str) {
    use std::io::Write;
    let Some(file) = std::env::var_os("MAIL_MESURE") else { return };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::Settings,
        conversation::tests::{message, opened},
        trial::Trial,
    };
    use mail_data::Picture;

    fn served(remote: bool) -> Served {
        let picture = Picture { kind: "image/png".into(), bytes: vec![1, 2] };
        let page = Page {
            html: "<p>x</p>".into(),
            images: vec![picture],
            remote: true,
            print: "a".into(),
            lying: vec!["https://p.example/".into()],
        };
        Served { number: 3, content: Some(Content::Mail(Arc::new(page))), images: vec![remote], original: false }
    }

    #[test]
    fn the_settings_open_once_the_page_has_its_image() {
        let here = Trial::new();
        let app = &here.app;
        let is_open = || app.settings.with_untracked(Option::is_some);
        // No page: at once.
        app.open_settings(Settings::Accounts);
        assert!(is_open() && !app.sheet.is_image());
        app.settings.set(None);
        // Without WebView2 there is no image: the page goes all the same.
        let place = app.sheet.placed();
        app.open_settings(Settings::Accounts);
        assert!(!is_open());
        here.until("réglages ouverts", is_open);
        assert!(app.sheet.is_image() && app.sheet.aside.with_untracked(|aside| *aside));
        app.sheet.thaw();
        here.until("page de retour", || !app.sheet.is_image());
        // Another mail in between: the image would not be of it.
        app.settings.set(None);
        app.open_settings(Settings::Accounts);
        app.sheet.served.borrow_mut().number += 1;
        here.until("réglages ouverts", is_open);
        assert!(!app.sheet.is_image());
        // Gone behind the settings, it leaves nothing to the next one.
        app.sheet.freeze(|| true);
        here.until("page retirée", || app.sheet.aside.with_untracked(|aside| *aside));
        drop(place);
        assert!(!app.sheet.is_image() && !app.sheet.aside.with_untracked(|aside| *aside));
    }

    #[test]
    fn an_image_too_long_to_come_is_not_waited_for() {
        let here = Trial::new();
        let shot = || {
            let (image, waiting) = (RefCell::default(), RefCell::default());
            Rc::new(Shot { number: 0, began: Instant::now(), image, waiting })
        };
        let given = |shot: &Rc<Shot>, most| {
            let (shot, given) = (shot.clone(), Rc::new(RefCell::new(None)));
            here.app.tasks.spawn(with!([given] async move { *given.borrow_mut() = Some(shot.image(most).await) }));
            given
        };
        let late = given(&shot(), Duration::from_millis(10));
        here.until("fin de l'attente", || late.borrow().is_some());
        assert!(late.take().flatten().is_none());
        let coming = shot();
        let came = given(&coming, Duration::from_secs(60));
        here.go_on(Duration::from_millis(20));
        assert!(came.borrow().is_none());
        *coming.image.borrow_mut() = Some(Still::Hidden);
        coming.waiting.take().unwrap().wake();
        here.until("image", || came.borrow().is_some());
        assert!(came.take().flatten() == Some(Still::Hidden));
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
            let page = Page { html, images: Vec::new(), remote: false, print: String::new(), lying: Vec::new() };
            let served = Served { content: Some(Content::Mail(Arc::new(page))), original, ..served(false) };
            let answer = served.answer(&get("courrier://m3/")).unwrap();
            assert!(rule(&answer).starts_with("sandbox; default-src 'none';"));
            String::from_utf8(answer.body).unwrap()
        };
        // The page has the background of the window around it.
        assert_eq!(BACKGROUND, Color(0x18, 0x18, 0x18, 255));
        assert!(body(false).contains("background: #181818;") && body(false).contains("color:#e8e8e8"));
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
    fn a_page_has_the_letters_of_the_app() {
        let page = served(false).answer(&get("courrier://m3/")).unwrap();
        assert!(rule(&page).contains("; font-src data:; "));
        let html = String::from_utf8(page.body).unwrap();
        for (_, font) in FONTS {
            assert!(html.contains(&base64(font)));
        }
        assert_eq!(
            ["", "f", "fo", "foo", "foob"].map(|text| base64(text.as_bytes())),
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }

    #[test]
    fn a_mail_of_the_app_is_read_in_its_font() {
        let html = format!("<div style=\"{SENT_IN}\"><b>Oui</b></div><p style=\"font-family:Georgia\">x</p>");
        assert_eq!(in_our_font(&html), "<div style=\"\"><b>Oui</b></div><p style=\"font-family:Georgia\">x</p>");
    }

    #[test]
    fn links_lead_where_they_should() {
        let served = served(false);
        assert_eq!(served.target("https://a.example/"), Some(Target::Site("https://a.example/".into())));
        assert_eq!(served.target("courrier://m3/lien/0"), Some(Target::Lying("https://p.example/".into())));
        assert_eq!(served.target("mailto:lea%40a.example?body=x"), Some(Target::Mail("lea@a.example".into())));
        let several = served.target("mailto:lea@a.example%2Cx@b.example,y@c.example?to=z@d.example");
        assert_eq!(several, Some(Target::Mail("lea@a.example".into())));
        for url in ["courrier://m3/avant", "courrier://m3/repondre/0", "courrier://m3/lien/0/0"] {
            assert_eq!(served.target(url), None, "{url}");
        }
        for url in ["file:///C:/a.exe", "javascript:x", "ms-settings:", "courrier://m3/lien/7", "courrier://m2/lien/0"]
        {
            assert_eq!(served.target(url), None, "{url}");
        }
    }

    #[test]
    fn a_conversation_is_one_page_that_keeps_its_mails_apart() {
        let mails = vec![message(0, Some("<img src=\"image/0\">")), message(1, None), message(2, Some("<p>c</p>"))];
        let served = Served { content: Some(Content::Conversation(Rc::new(opened(mails)))), ..served(false) };
        assert_eq!(served.start(), "courrier://m3/#m2");
        let page = served.answer(&get("courrier://m3/#m2")).unwrap();
        assert!(rule(&page).starts_with("sandbox; default-src 'none';"));
        assert_eq!(String::from_utf8(page.body).unwrap().matches("<article ").count(), 3);
        for (url, bytes) in [("courrier://m3/image/0/0", Some([0])), ("courrier://m3/image/2/0", Some([2]))] {
            assert_eq!(served.answer(&get(url)).unwrap().body, bytes.unwrap());
        }
        for url in ["courrier://m3/image/0", "courrier://m3/image/1/0", "courrier://m3/image/9/0"] {
            assert_eq!(served.answer(&get(url)), None, "{url}");
        }
        for (path, target) in [
            ("lien/2/0", Target::Lying("https://p2.example/".into())),
            ("avant", Target::Earlier),
            ("repondre/1", Target::Answer(1)),
            ("tous/2", Target::AnswerAll(2)),
            ("transferer/2", Target::Forward(2)),
            ("fichier/1/0", Target::File { mail: 1, file: 0, save: false }),
            ("garder/2/4", Target::File { mail: 2, file: 4, save: true }),
        ] {
            assert_eq!(served.target(&format!("courrier://m3/{path}")), Some(target));
        }
        for path in ["lien/1/0", "repondre/x", "fichier/1", "autre", ""] {
            assert_eq!(served.target(&format!("courrier://m3/{path}")), None, "{path}");
        }
    }
}
