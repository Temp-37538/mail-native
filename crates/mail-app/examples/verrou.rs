//! Le verrou de la page des mails, seul, sans le nettoyage qui le précède : un
//! mail piégé y est posé tel quel. Il ne doit rien lancer ni rien appeler. Le
//! même sans verrou, pour être sûr que le piège marche. Et le temps de chaque
//! page.
//!
//! `cargo run -p mail-app --example verrou`
#[macro_export]
macro_rules! with {
    ([$($name:ident),* $(,)?] $body:expr) => {{ $(let $name = $name.clone();)* $body }};
}

#[allow(dead_code, unused_imports)]
#[path = "../src/sheet.rs"]
mod sheet;
#[path = "../src/tasks.rs"]
mod tasks;

use mail_data::Page;
use sheet::{Content, Mails, Sheet};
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

/// How long a trap has to go off.
const WAIT: Duration = Duration::from_secs(5);

/// What a mail may try, by name.
fn traps(spy: &str) -> Vec<(&'static str, String)> {
    let of = |name, html: &str| (name, html.replace("SPY", spy));
    vec![
        of("feuille", r#"<link rel="stylesheet" href="SPY/feuille">"#),
        of("avance", r#"<link rel="prefetch" href="SPY/avance">"#),
        of("import", r#"<style>@import url("SPY/import");</style>"#),
        of(
            "police",
            r#"<style>@font-face { font-family: a; src: url(SPY/police) }
            p { font-family: a; background: url(SPY/fond) }</style><p>Bonjour</p>"#,
        ),
        of("script", r#"<script>new Image().src = "SPY/script"; document.title = "pris"</script>"#),
        of("image", r#"<img src="SPY/image"><img src="data:," onerror="new Image().src='SPY/erreur'">"#),
        of("film", r#"<video src="SPY/film" autoplay></video>"#),
        of("objet", r#"<object data="SPY/objet"></object>"#),
        of("dessin", r#"<svg width="9" height="9"><image href="SPY/dessin" width="9" height="9"/></svg>"#),
        of("lien", r#"<a href="SPY/lien">Un lien</a>"#),
        of("ailleurs", r#"<meta http-equiv="refresh" content="1;url=SPY/ailleurs">"#),
    ]
}

/// The same traps in a mail of a conversation: shut in a tree of its own.
struct Shut(String);

impl Mails for Shut {
    fn first(&self) -> usize {
        1
    }

    fn page(&self, _: usize) -> Option<&Arc<Page>> {
        None
    }

    fn html(&self, _: bool, _: &[bool], _: &dyn Fn(bool) -> String) -> String {
        format!("<p id=\"m0\">x</p><div id=\"m1\"><template shadowrootmode=\"open\">{}</template></div>", self.0)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let spy = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let visits: Arc<Mutex<Vec<String>>> = Arc::default();
    std::thread::spawn(with!([visits] move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            std::thread::spawn(with!([visits] move || {
                let mut start = [0; 60];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let size = stream.read(&mut start).unwrap_or(0);
                let line = String::from_utf8_lossy(&start[..size]).lines().next().unwrap_or("connexion").to_owned();
                visits.lock().unwrap().push(line);
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }));
        }
    }));
    let window = WindowOptions { title: "Verrou".into(), width: 900., height: 600., ..Default::default() };
    Application::new().window(window).run(move |cx| {
        let (runtime, tasks) = (cx.ui.runtime.clone(), tasks::Tasks::from(&cx.tasks));
        let sheet = std::rc::Rc::new(Sheet::new(&runtime, &tasks));
        let open = SchemeHandler::new(
            "ouvert",
            with!([spy] move |_, responder: zgx::web_view::SchemeResponder| {
                let headers = vec![("Content-Type".into(), "text/html; charset=utf-8".into())];
                responder.respond(SchemeResponse { status: 200, headers, body: traps(&spy).into_iter().map(|(_, html)| html).collect::<String>().into_bytes() });
            }),
        );
        let free = WebView::new(&runtime, WebViewOptions { schemes: vec![open], ..Default::default() });
        cx.render(
            row()
                .w_full()
                .h_full()
                .items_stretch()
                .child(sheet.view().flex_grow(1.).flex_basis(0.))
                .child(web_view(&free).flex_grow(1.).flex_basis(0.)),
        );
        let page = |html: String| Content::Mail(Arc::new(Page { html, images: Vec::new(), remote: true, print: String::new(), lying: Vec::new() }));
        tasks.spawn(async move {
            let mut times = Vec::new();
            // The first one starts the browser; the last ones are what is felt.
            for number in 0..12 {
                sheet.show(page(format!("<h1>Mail {number}</h1>{}", "<p>Un paragraphe.</p>".repeat(200))), vec![false]);
                let began = Instant::now();
                while !sheet.is_drawn() && began.elapsed() < Duration::from_secs(30) {
                    zgx::timer::sleep(Duration::from_millis(1)).await;
                }
                if !sheet.is_drawn() {
                    println!("la page {number} ne s'affiche pas : {}", sheet.says());
                    println!("(sans carte graphique, il faut ZGX_RENDERER=gpu)");
                    std::process::exit(1);
                }
                times.push(began.elapsed().as_millis());
            }
            println!("pages, en ms : {times:?}");
            let take = || std::mem::take(&mut *visits.lock().unwrap());
            take();
            let whole: String = traps(&spy).into_iter().map(|(_, html)| html).collect();
            // One by one, to know which of them calls.
            let mut alone = 0;
            for (name, html) in traps(&spy) {
                sheet.show(page(html), vec![false]);
                zgx::timer::sleep(Duration::from_secs(3)).await;
                let visits = take();
                alone += visits.len();
                println!("verrouillé, {name} : {visits:?}");
            }
            // What no such rule stops: a connection with nothing said on it,
            // made ahead on Linux, for a frame then refused on Windows. The
            // cleaning takes every `link` and `iframe` away.
            for html in [
                format!("<link rel=\"preconnect\" href=\"{spy}\">"),
                format!("<iframe src=\"{spy}/cadre\"></iframe>"),
            ] {
                sheet.show(page(html), vec![false]);
                zgx::timer::sleep(Duration::from_secs(3)).await;
                println!("connexion vide, que seul le nettoyage arrête : {:?}", take());
            }
            sheet.show(page(whole.clone()), vec![false]);
            zgx::timer::sleep(WAIT).await;
            let (locked, drawn) = (take(), sheet.is_drawn());
            println!("verrouillé, affiché {drawn} : {} appels {locked:?}", locked.len());
            sheet.show(Content::Conversation(std::rc::Rc::new(Shut(whole.clone()))), vec![false]);
            zgx::timer::sleep(WAIT).await;
            let (shut, shut_drawn) = (take(), sheet.is_drawn());
            println!("dans une conversation, affiché {shut_drawn} : {} appels {shut:?}", shut.len());
            // The lock open for another mail of the conversation: what this one
            // asks for is taken out of it. The last ones are written to pass.
            let https = spy.replace("http:", "https:");
            let asked = format!(
                "{whole}<img src=\"{https}/retenue\" srcset=\"{https}/retenue 2x\"><table background=\"{https}/retenue\"></table>\
                 <style>p {{ background: u\\72l('\\68ttps{}/retenue') }}</style><p style=\"background: url('ht&#9;tps{}/retenue')\">x</p>",
                &https[5..], &https[5..],
            );
            let mail = |remote| Content::Conversation(std::rc::Rc::new(Shut(mail_store::enclosed(&asked, 1, false, remote).unwrap())));
            sheet.show(mail(false), vec![true]);
            zgx::timer::sleep(WAIT).await;
            let (held, held_drawn) = (take(), sheet.is_drawn());
            println!("retenu à côté d'un autre, affiché {held_drawn} : {} appels {held:?}", held.len());
            sheet.show(mail(true), vec![true]);
            zgx::timer::sleep(WAIT).await;
            let let_go = take();
            println!("le même, permis : {} appels {let_go:?}", let_go.len());
            // Said to be on https: this computer's own http address is not made so.
            let image = format!("{whole}<img src=\"{}/permise\">", spy.replace("http:", "https:"));
            sheet.show(page(image), vec![true]);
            zgx::timer::sleep(WAIT).await;
            let images = take();
            println!("images permises : {} appels {images:?}", images.len());
            free.load_url("ouvert://piege/");
            zgx::timer::sleep(WAIT).await;
            let open = take();
            println!("sans verrou : {} appels {open:?}", open.len());
            let program = |visits: &[String]| {
                visits.iter().any(|line| ["/script", "/erreur", "/cadre"].iter().any(|one| line.contains(one)))
            };
            let good = drawn && shut_drawn && alone == 0 && locked.is_empty() && shut.is_empty() && held_drawn && held.is_empty() && !let_go.is_empty() && !images.is_empty() && !program(&images) && program(&open);
            std::process::exit(i32::from(!good));
        });
    })?;
    Err("fermé avant la fin".into())
}
