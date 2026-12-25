//! The app without a window, on the mailboxes of the demonstration, for the
//! tests: what is done, and where it shows.
use crate::{
    app::{App, Exits},
    clock,
    layout::Layout,
    preferences::Preferences,
    tasks::Tasks,
    ui,
};
use mail_data::{Accounts, Mailbox, Place, Query, Role, Summary, demo::Demo};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    thread::sleep,
    time::{Duration, Instant},
};
use zgx::{
    compose::{TaskRunner, prelude::*, provide},
    frame::FrameClock,
    scene::{NodeKind, Rect},
    task::LocalExecutor,
    timer::Hosted,
    widgets::Ui,
};

pub struct Trial {
    pub app: App,
    demo: Arc<Demo>,
    ui: RefCell<Ui>,
    timers: Hosted,
    executor: Rc<RefCell<LocalExecutor>>,
}

impl Trial {
    pub fn new() -> Self {
        let timers = zgx::timer::host(|| {});
        let ui = Ui::new(1280., 820.);
        let executor = Rc::new(RefCell::new(LocalExecutor::new()));
        let spawner = executor.borrow().spawner();
        let handles = RefCell::new(Vec::new());
        let tasks = Tasks::new(move |task| handles.borrow_mut().extend(spawner.spawn_scoped(task)));
        let demo = Arc::new(Demo::new(1, clock::now));
        let accounts = Accounts::new(vec![demo.clone() as Arc<dyn Mailbox>], None).unwrap();
        let exits =
            Exits { add: Rc::new(|_| {}), sign_in: Rc::new(|_| {}), leave: Rc::new(|_| {}), erase: Rc::new(|| {}) };
        let r = &ui.runtime;
        let app = App::new(accounts, Layout::open(None, r), Preferences::new(None, r), r, &tasks, exits).unwrap();
        Self { app, demo, ui: RefCell::new(ui), timers, executor }
    }

    fn step(&self) {
        self.timers.fire();
        self.executor.borrow_mut().tick();
        sleep(Duration::from_millis(2));
    }

    /// Goes on until it is so.
    pub fn until(&self, what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            self.step();
        }
    }

    pub fn go_on(&self, time: Duration) {
        let start = Instant::now();
        while start.elapsed() < time {
            self.step();
        }
    }

    /// The mails of this subject in a folder, as the mailbox has them.
    pub fn found(&self, role: Role, subject: &str) -> Vec<Arc<Summary>> {
        let place = Place::Folder(role);
        let query = Query { place, text: String::new(), unread_only: false, keep: None, blocked: Arc::default() };
        self.demo.list(&query).unwrap().into_iter().filter(|mail| mail.subject == subject).collect()
    }

    /// Lays out a view in this width: its texts, and where each one is.
    pub fn laid_out(&self, width: f32, view: View) -> Vec<(String, Rect)> {
        let mut ui = self.ui.borrow_mut();
        let tasks = TaskRunner::from_executor(self.executor.clone());
        let view = column().w(width).items_stretch().font_family(ui::SANS).text_size(14.).child(view);
        let mounted = ui.mount(provide(tasks, provide(FrameClock::new(), view)));
        for _ in 0..20 {
            self.step();
            ui.prepare_frame();
        }
        let scene = ui.scene.borrow();
        let mut texts = Vec::new();
        let mut nodes = vec![scene.root()];
        while let Some(node) = nodes.pop() {
            if let NodeKind::Text { text, .. } = scene.kind(node) {
                texts.push((text.to_string(), scene.bounds(node)));
            }
            nodes.extend(scene.children(node).iter().rev());
        }
        drop(scene);
        mounted.unmount();
        texts
    }
}
