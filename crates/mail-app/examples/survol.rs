//! Passer la souris sur un lien, puis appuyer dessus sans lâcher : le moteur
//! va-t-il vers le site avant le clic ? Chaque cas a sa porte et son nom.
//! La souris est la vraie : Windows seulement. Les noms sont mis d'avance
//! dans le fichier hosts, voir survol.yml.
#[macro_export]
macro_rules! with {
    ([$($name:ident),* $(,)?] $body:expr) => {{ $(let $name = $name.clone();)* $body }};
}

#[allow(dead_code, unused_imports)]
#[path = "../src/sheet.rs"]
mod sheet;
#[path = "../src/tasks.rs"]
mod tasks;

#[cfg(windows)]
mod trial {
    use super::*;
    use mail_data::Page;
    use sheet::{Content, Sheet};
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    use zgx::{
        compose::prelude::*,
        web_view::{SchemeHandler, SchemeResponse, WebView, WebViewOptions, web_view},
    };
    use zgx_desktop::{Application, WindowOptions};

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> isize;
        fn ClientToScreen(window: isize, point: *mut [i32; 2]) -> i32;
        fn SetForegroundWindow(window: isize) -> i32;
        fn SetCursorPos(x: i32, y: i32) -> i32;
        fn mouse_event(what: u32, x: i32, y: i32, data: i32, extra: usize);
    }

    fn move_to(x: i32, y: i32) {
        let title: Vec<u16> = "Survol\0".encode_utf16().collect();
        let mut point = [x, y];
        // SAFETY: plain calls, with a title and a point that outlive them.
        unsafe {
            let window = FindWindowW(std::ptr::null(), title.as_ptr());
            SetForegroundWindow(window);
            ClientToScreen(window, &mut point);
            SetCursorPos(point[0], point[1]);
        }
    }

    fn button(what: u32) {
        // SAFETY: a plain call.
        unsafe { mouse_event(what, 0, 0, 0, 0) }
    }

    type Visits = Arc<Mutex<Vec<String>>>;

    /// A site at a door of its own: what comes to it, by its first words.
    fn site(page: String) -> (u16, Visits) {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let visits = Visits::default();
        std::thread::spawn(with!([visits] move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                std::thread::spawn(with!([visits, page] move || {
                    let at = { let mut all = visits.lock().unwrap(); all.push("connexion".into()); all.len() - 1 };
                    let mut start = [0; 400];
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
                    let size = stream.read(&mut start).unwrap_or(0);
                    let said = match start[..size].first() {
                        None => "connexion vide".into(),
                        Some(0x16) => "connexion chiffrée".into(),
                        _ => String::from_utf8_lossy(&start[..size]).lines().next().unwrap_or_default().to_owned(),
                    };
                    if let Some(one) = visits.lock().unwrap().get_mut(at) { *one = said }
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
                }));
            }
        }));
        (port, visits)
    }

    fn link(to: &str, more: &str) -> String {
        format!("{more}<a draggable=\"false\" href=\"{to}\" style=\"display:block;height:400px;font-size:40px\">Un lien {to}</a>")
    }

    pub fn main() -> Result<(), Box<dyn std::error::Error>> {
        let shown: Arc<Mutex<String>> = Arc::default();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(120));
            println!("bloqué");
            std::process::exit(2);
        });
        Application::new().window(WindowOptions { title: "Survol".into(), width: 900., height: 600., ..Default::default() }).run(move |cx| {
            let (runtime, tasks) = (cx.ui.runtime.clone(), tasks::Tasks::from(&cx.tasks));
            let sheet = std::rc::Rc::new(Sheet::new(&runtime, &tasks));
            let open = SchemeHandler::new("ouvert", with!([shown] move |_, responder: zgx::web_view::SchemeResponder| {
                let headers = vec![("Content-Type".into(), "text/html; charset=utf-8".into())];
                responder.respond(SchemeResponse { status: 200, headers, body: shown.lock().unwrap().clone().into_bytes() });
            }));
            let free = WebView::new(&runtime, WebViewOptions { schemes: vec![open], ..Default::default() });
            cx.render(row().w_full().h_full().items_stretch()
                .child(sheet.view().flex_grow(1.).flex_basis(0.))
                .child(web_view(&free).flex_grow(1.).flex_basis(0.)));
            tasks.spawn(async move {
                let sleep = |ms| zgx::timer::sleep(Duration::from_millis(ms));
                let (mut good, began_at) = (true, Instant::now());
                println!("debut {:?}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() % 3600);
                // Whether what must be seen is: the mouse over it, then the site called.
                let cases = [
                    ("mail-nom", "https", ""), ("libre-nom", "https", ""),
                    ("temoin-nom", "https", "<link rel=\"dns-prefetch\" href=\"SITE\">"),
                    ("mail-http", "http", ""), ("mail-https", "https", ""), ("mail-images", "https", ""),
                    ("libre-https", "https", ""),
                    ("web-https", "https", ""),
                    // The mouse alone has this one call: the trial works.
                    ("temoin", "http", "<style>a:hover{background:url(SITE/survol)}</style>"),
                ];
                for (name, scheme, more) in cases {
                    let (port, visits) = site(String::new());
                    let to = format!("{scheme}://{name}.example:{port}");
                    let html = link(&format!("{to}/page"), &more.replace("SITE", &to));
                    move_to(450, 590);
                    let mail = name.starts_with("mail");
                    if mail {
                        let page = Page { html, images: Vec::new(), remote: true, lying: Vec::new() };
                        sheet.show(Content::Mail(Arc::new(page)), name == "mail-images");
                        let began = Instant::now();
                        while !sheet.is_drawn() && began.elapsed() < Duration::from_secs(30) { sleep(20).await }
                    } else if name == "web-https" {
                        let (door, _) = site(html);
                        free.load_url(format!("http://pageweb.example:{door}/"));
                    } else {
                        *shown.lock().unwrap() = html;
                        free.load_url(format!("ouvert://{name}/"));
                    }
                    sleep(2500).await;
                    let take = || std::mem::take(&mut *visits.lock().unwrap());
                    let before = take();
                    let x = if mail { 200 } else { 650 };
                    for step in 0..10 { move_to(x + step * 4, 150 + step * 5); sleep(30).await }
                    sleep(4000).await;
                    let over = if mail { sheet.pointed().map(|to| format!("{to:?}")) } else { free.hovered_link() };
                    let hovered = take();
                    println!("{} {name} : souris sur {over:?} | avant {before:?} | survol {hovered:?}", began_at.elapsed().as_millis());
                    // Let go from a thread of its own: a drag would hold this one.
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(2600));
                        move_to(x, 590);
                        std::thread::sleep(Duration::from_millis(100));
                        button(4);
                    });
                    button(2);
                    sleep(2500).await;
                    let pressed = take();
                    sleep(700).await;
                    println!("{} {name} : appui {pressed:?}", began_at.elapsed().as_millis());
                    good &= over.is_some() && before.is_empty() && hovered.is_empty() == (name != "temoin");
                }
                println!("bon : {good}");
                std::process::exit(i32::from(!good));
            });
        })?;
        Err("fermé avant la fin".into())
    }
}

#[cfg(windows)]
use trial::main;

#[cfg(not(windows))]
fn main() {}
