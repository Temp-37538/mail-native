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
    reactive::{Runtime, Signal},
    web_view::{
        NavigationKind, NavigationRequest, SchemeHandler, SchemeRequest, SchemeResponse, WebProfile, WebView,
        WebViewEvent, WebViewOptions, WebViewSubscription, web_view,
    },
};
use zgx_desktop::TaskSpawner;

/// Its own scheme: a page has no address on the internet nor on the disk.
const SCHEME: &str = "courrier";
/// How long before the text is shown instead: no WebView2, or none that works.
const PATIENCE: Duration = Duration::from_secs(8);

/// Before the mail. Its own styles come after, and win.
const HEAD: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Mail</title>\
<meta name=\"color-scheme\" content=\"light\"><style>\
html { background: #fff; color: #111 }\
body { margin: 0; padding: 20px 24px; font: 15px/1.6 \"Segoe UI\", sans-serif; overflow-wrap: break-word }\
img { max-width: 100% }\
blockquote { margin: 0 0 0 8px; padding-left: 12px; border-left: 2px solid #ddd }\
</style></head><body>";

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
}

impl Served {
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
            None if path.is_empty() => {
                ("text/html; charset=utf-8".into(), format!("{HEAD}{}</body></html>", page.html).into_bytes())
            }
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
    /// Nothing can be shown here: the text is.
    pub broken: Signal<bool>,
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
            broken,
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
        let number = self.served.borrow().number + 1;
        *self.served.borrow_mut() = Served { number, page: Some(page.clone()), remote };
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

    /// Whether the mail asked for is on the page, for `examples/verrou.rs`.
    #[allow(dead_code)]
    pub fn is_drawn(&self) -> bool {
        self.wanted.with_untracked(|wanted| self.drawn.with_untracked(|drawn| wanted == drawn))
    }

    /// What the page says of itself, for the same.
    #[allow(dead_code)]
    pub fn says(&self) -> String {
        self.web.state().with_untracked(|state| {
            format!("{} loading {} progress {} error {:?}", state.url, state.loading, state.progress, state.error)
        })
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
        overlay().child(web_view(&self.web).w_full().h_full()).child(cover)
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
        Served { number: 3, page: Some(Arc::new(page)), remote }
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
