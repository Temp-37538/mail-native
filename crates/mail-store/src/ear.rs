//! Hears from the server that something changed in the inbox, as it happens.
//! Carillon holds a connection there and waits (IMAP IDLE); it only tells that
//! there is something: an exchange, as any other, then brings it.
use crate::{Home, tools};
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader},
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::spawn,
};

/// Carillon, at work for an account. Dropped, it is stopped.
pub struct Ear {
    child: Child,
    /// Whether the server would tell now.
    open: Arc<AtomicBool>,
}

impl Ear {
    /// Sets `wanted` each time there may be something to receive. A connection
    /// that is cut is opened again by Carillon, more and more slowly.
    pub fn start(home: &Home, wanted: Arc<AtomicBool>) -> io::Result<Self> {
        let mut command = tools::command(&home.tools.carillon, &home.carillon_config(), &["watch", "--json"]);
        let mut child = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        // Before anything that may fail: it would go on without the window.
        with_this_program(&child);
        let stdout = child.stdout.take();
        let open = Arc::new(AtomicBool::new(false));
        let ear = Self { child, open: open.clone() };
        let (stdout, home) = (stdout.ok_or(io::ErrorKind::BrokenPipe)?, home.clone());
        spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                match heard(&line) {
                    Heard::Opened => {
                        open.store(true, Ordering::Relaxed);
                        // Something may have come while nobody listened.
                        wanted.store(true, Ordering::Relaxed);
                    }
                    Heard::Changed => wanted.store(true, Ordering::Relaxed),
                    Heard::Lost(why) => {
                        open.store(false, Ordering::Relaxed);
                        home.log("ecoute", &why);
                    }
                    Heard::Nothing => {}
                }
            }
            open.store(false, Ordering::Relaxed);
        });
        Ok(ear)
    }

    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    /// Whether it still runs, even while its connection is cut.
    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug, PartialEq)]
enum Heard {
    Opened,
    Changed,
    Lost(String),
    Nothing,
}

/// What a line of Carillon says.
fn heard(line: &str) -> Heard {
    let line: Value = serde_json::from_str(line).unwrap_or_default();
    match line["event"].as_str() {
        Some("session-opened") => Heard::Opened,
        Some("changed") => Heard::Changed,
        Some("session-lost") => Heard::Lost(format!("{}, {}, {}", line["code"], line["error"], line["sources"])),
        _ => Heard::Nothing,
    }
}

/// Has Windows stop it with this program, even one that is killed: nothing
/// else would, and it would hold its connection for nobody.
#[cfg(windows)]
fn with_this_program(child: &Child) {
    use std::{os::windows::io::AsRawHandle, sync::OnceLock};
    use windows::Win32::{
        Foundation::HANDLE,
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
    };
    /// Never closed: Windows does it as this program ends.
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        // SAFETY: the job was just made, and `limits` is what this class takes.
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size).ok()?;
            Some(job.0 as usize)
        }
    });
    if let Some(job) = job {
        // SAFETY: the job is never closed, and the child is not waited for yet.
        let _ = unsafe { AssignProcessToJobObject(HANDLE(*job as *mut _), HANDLE(child.as_raw_handle())) };
    }
}

/// Elsewhere, for tests only.
#[cfg(not(windows))]
fn with_this_program(_: &Child) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_carillon_says_is_understood() {
        let opened = r#"{"event":"session-opened","account":"compte","backend":"imap","method":"idle"}"#;
        let changed = r#"{"event":"changed","account":"compte","change":{"kind":"item-added","id":"8"}}"#;
        let lost = r#"{"event":"session-lost","account":"compte","code":null,"error":"cut","sources":["reset"]}"#;
        assert_eq!([opened, changed].map(heard), [Heard::Opened, Heard::Changed]);
        assert_eq!(heard(lost), Heard::Lost(r#"null, "cut", ["reset"]"#.into()));
        assert_eq!(["", "x", r#"{"stoppedBy":"signal"}"#].map(heard), [(); 3].map(|()| Heard::Nothing));
    }
}
