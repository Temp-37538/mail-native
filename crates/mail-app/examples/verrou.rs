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

use mail_data::Page;
use sheet::Sheet;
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

fn trap(spy: &str) -> String {
    format!(
        r#"<link rel="stylesheet" href="{spy}/feuille"><link rel="prefetch" href="{spy}/avance">
        <style>@import url("{spy}/import"); @font-face {{ font-family: a; src: url({spy}/police) }}
        p {{ font-family: a; background: url({spy}/fond) }}</style>
        <script>new Image().src = "{spy}/script"; document.title = "pris"</script>
        <p>Bonjour</p><img src="{spy}/image"><img src="data:," onerror="new Image().src='{spy}/erreur'">
        <iframe src="{spy}/cadre"></iframe><video src="{spy}/film" autoplay></video><object data="{spy}/objet"></object>
        <svg width="9" height="9"><image href="{spy}/dessin" width="9" height="9"/></svg>
        <meta http-equiv="refresh" content="1;url={spy}/ailleurs">"#
    )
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
        let (runtime, tasks) = (cx.ui.runtime.clone(), cx.tasks.clone());
        let sheet = std::rc::Rc::new(Sheet::new(&runtime, &tasks));
        let open = SchemeHandler::new(
            "ouvert",
            with!([spy] move |_, responder: zgx::web_view::SchemeResponder| {
                let headers = vec![("Content-Type".into(), "text/html; charset=utf-8".into())];
                responder.respond(SchemeResponse { status: 200, headers, body: trap(&spy).into_bytes() });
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
        let page = |html: String| Arc::new(Page { html, images: Vec::new(), remote: true, lying: Vec::new() });
        tasks.spawn(async move {
            let mut times = Vec::new();
            // The first one starts the browser; the last ones are what is felt.
            for number in 0..12 {
                sheet.show(&page(format!("<h1>Mail {number}</h1>{}", "<p>Un paragraphe.</p>".repeat(200))), false);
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
            sheet.show(&page(trap(&spy)), false);
            zgx::timer::sleep(WAIT).await;
            let (locked, drawn) = (take(), sheet.is_drawn());
            println!("verrouillé, affiché {drawn} : {} appels {locked:?}", locked.len());
            sheet.show(&page(trap(&spy)), true);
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
            let good = drawn && locked.is_empty() && !program(&images) && program(&open);
            std::process::exit(i32::from(!good));
        });
    })?;
    Err("fermé avant la fin".into())
}
