//! What waits or takes time, done on the thread of the window.
use std::{pin::Pin, rc::Rc};
use zgx_desktop::TaskSpawner;

type Task = Pin<Box<dyn Future<Output = ()>>>;

/// The window does them. Without one, a trial does.
#[derive(Clone)]
pub struct Tasks(Rc<dyn Fn(Task)>);

impl Tasks {
    pub fn new(run: impl Fn(Task) + 'static) -> Self {
        Self(Rc::new(run))
    }

    pub fn spawn(&self, task: impl Future<Output = ()> + 'static) {
        (self.0)(Box::pin(task));
    }
}

impl From<&TaskSpawner> for Tasks {
    fn from(window: &TaskSpawner) -> Self {
        let window = window.clone();
        Self::new(move |task| window.spawn(task))
    }
}
