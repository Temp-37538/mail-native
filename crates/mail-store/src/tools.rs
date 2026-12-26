//! The programs of Pimalaya, called without a window and answering in JSON.
use serde_json::Value;
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// Where the programs are.
#[derive(Debug, Clone)]
pub struct Tools {
    pub neverest: PathBuf,
    pub himalaya: PathBuf,
    pub ortie: PathBuf,
    pub carillon: PathBuf,
    /// The application by which Microsoft knows Ortie.
    pub microsoft: PathBuf,
    /// The command of the vault, before `lire` or `ecrire` and a name.
    pub vault: Vec<String>,
}

impl Tools {
    pub fn vault(&self, verb: &str, name: &str) -> Vec<String> {
        self.vault.iter().cloned().chain([verb.into(), name.into()]).collect()
    }
}

/// A TOML string. JSON escapes are all valid there.
pub fn quoted(text: impl AsRef<str>) -> String {
    Value::from(text.as_ref()).to_string()
}

/// A TOML array running a program directly, with no shell in between.
pub fn command_line(words: &[String]) -> String {
    format!("[{}]", words.iter().map(quoted).collect::<Vec<_>>().join(", "))
}

pub struct Answer {
    pub code: i32,
    pub json: Value,
}

impl Answer {
    /// The one of an exchange that had nothing to bring.
    pub fn nothing_new() -> Self {
        Self { code: 0, json: Value::Null }
    }

    pub fn new(output: &Output) -> Self {
        // Progress events come first, one a line; the result is the last.
        let text = String::from_utf8_lossy(&output.stdout);
        let last = text.lines().rfind(|line| !line.trim().is_empty()).unwrap_or_default();
        let json = serde_json::from_str(last)
            .unwrap_or_else(|_| Value::from(String::from_utf8_lossy(&output.stderr).trim().to_owned()));
        Self { code: output.status.code().unwrap_or(-1), json }
    }

    /// The folders found empty, or nearly, that Neverest did not believe.
    pub fn absences(&self) -> Vec<Value> {
        let accounts = self.json["accounts"].as_array().into_iter().flatten();
        accounts.flat_map(|account| account["report"]["absences"].as_array().cloned().unwrap_or_default()).collect()
    }

    /// The bytes of the mails that came.
    pub fn downloaded(&self) -> u64 {
        let accounts = self.json["accounts"].as_array().into_iter().flatten();
        let sources = accounts.flat_map(|account| account["report"]["downloaded"].as_array().into_iter().flatten());
        sources.filter_map(|source| source["bytes"].as_u64()).sum()
    }

    /// What an exchange that went well could not bring to the server, without
    /// the names of the messages. Empty when all of it got there.
    pub fn held(&self) -> Vec<String> {
        let mut held = Vec::new();
        for account in self.json["accounts"].as_array().into_iter().flatten() {
            for list in ["errors", "parked", "forbidden"] {
                for one in account["report"][list].as_array().into_iter().flatten() {
                    held.push(format!("{list} : {}", said(one)));
                }
            }
        }
        held
    }

    /// Whether an exchange did all but send.
    pub fn only_sending_failed(&self) -> bool {
        let accounts = self.json["accounts"].as_array();
        accounts.is_some_and(|accounts| {
            accounts.iter().all(|account| {
                let errors = account["report"]["errors"].as_array();
                account["error"].is_null()
                    && errors.is_some_and(|errors| errors.iter().all(|error| error["kind"] == "submitted"))
            })
        })
    }

    /// Why mails did not leave. The senders of the mails received choose their
    /// names, which are in the rest: nothing is looked for there.
    pub fn sending_errors(&self) -> String {
        let accounts = self.json["accounts"].as_array().into_iter().flatten();
        let errors = accounts.flat_map(|account| account["report"]["errors"].as_array().into_iter().flatten());
        errors.filter(|error| error["kind"] == "submitted").map(said).collect::<Vec<_>>().join("\n")
    }

    /// Why it failed. The rest of a result names messages, which have no
    /// place in a log.
    pub fn reason(&self) -> String {
        let mut reasons = Vec::new();
        for part in std::iter::once(&self.json).chain(self.json["accounts"].as_array().into_iter().flatten()) {
            for value in [&part["code"], &part["error"], &part["sources"]] {
                if !value.is_null() && value.as_array().is_none_or(|list| !list.is_empty()) {
                    reasons.push(value.to_string());
                }
            }
            reasons.extend(part["report"]["errors"].as_array().into_iter().flatten().map(said));
        }
        if let Some(text) = self.json.as_str() {
            reasons.push(text.into());
        }
        format!("code {} : {}", self.code, reasons.join(", "))
    }
}

/// What a line of a report says, but for the name of the message.
fn said(one: &Value) -> String {
    let said = ["kind", "action", "collection", "reason", "error", "sources"];
    said.iter().filter_map(|name| one.get(name)).map(Value::to_string).collect::<Vec<_>>().join(", ")
}

/// A program with its configuration, showing no window.
pub fn command(program: &Path, config: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(arguments).arg("-c").arg(config).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// The console programs would open one each.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Runs a program to its end and reads its JSON result.
pub fn call(program: &Path, config: &Path, arguments: &[&str]) -> io::Result<Answer> {
    Ok(Answer::new(&command(program, config, arguments).arg("--json").output()?))
}

/// Runs a program to its end, or stops it when it takes longer than `most`.
pub fn output_within(mut command: Command, most: Duration) -> io::Result<Output> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let mut printed = Vec::new();
        let _ = tell.send(stdout.read_to_end(&mut printed).map(|_| printed));
    });
    let printed = told.recv_timeout(most);
    if printed.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let stdout = printed.map_err(|_| io::ErrorKind::TimedOut)??;
    Ok(Output { status, stdout, stderr: Vec::new() })
}

/// A program that waits for the person. Dropped, it is stopped.
pub struct Waiting(Option<Child>);

impl Waiting {
    pub fn start(mut command: Command, input: &str) -> io::Result<Self> {
        command.arg("--json");
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let given = child.stdin.take().map(|mut stdin| stdin.write_all(input.as_bytes()));
        let waiting = Self(Some(child));
        given.transpose()?;
        Ok(waiting)
    }

    /// Its answer, once it has ended.
    pub fn answer(&mut self) -> io::Result<Option<Answer>> {
        let ended = match &mut self.0 {
            Some(child) => child.try_wait()?.is_some(),
            None => false,
        };
        let Some(child) = self.0.take_if(|_| ended) else { return Ok(None) };
        Ok(Some(Answer::new(&child.wait_with_output()?)))
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_program_that_hangs_is_stopped() {
        let run = |words: &str, most| {
            let mut command = Command::new("sh");
            command.args(["-c", words]);
            output_within(command, Duration::from_millis(most))
        };
        // More than a pipe holds.
        let output = run("head -c 300000 /dev/zero; exit 3", 10_000).unwrap();
        assert_eq!((output.stdout.len(), output.status.code()), (300_000, Some(3)));
        assert_eq!(run("exec sleep 60", 100).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_failure_says_why_and_names_no_message() {
        let sync = r#"{"accounts":[{"error":null,"report":{"itemPatch":[{"id":"secret@example.org"}],"errors":[{"kind":"unreached"}]}}]}"#;
        let answer = Answer { code: 4, json: serde_json::from_str(sync).unwrap() };
        assert_eq!(answer.reason(), r#"code 4 : "unreached""#);
    }

    #[test]
    fn an_emptied_folder_is_noticed() {
        let sync = r#"{"accounts":[{"report":{"absences":[{"collection":"INBOX","absent":2}]}},{"error":"x"}]}"#;
        let answer = Answer { code: 3, json: serde_json::from_str(sync).unwrap() };
        assert_eq!(answer.absences(), [serde_json::json!({"collection": "INBOX", "absent": 2})]);
    }

    #[test]
    fn what_the_server_did_not_take_is_told_without_the_message() {
        let sync =
            r#"{"accounts":[{"report":{"errors":[{"id":"secret@example.org","kind":"rejected","error":"no"}]}}]}"#;
        let answer = Answer { code: 3, json: serde_json::from_str(sync).unwrap() };
        assert_eq!(answer.held(), [r#"errors : "rejected", "no""#]);
    }

    #[test]
    fn a_mail_kept_from_leaving_is_not_a_failed_reception() {
        let failed = |sync: &str| Answer { code: 4, json: serde_json::from_str(sync).unwrap() }.only_sending_failed();
        assert!(failed(r#"{"accounts":[{"error":null,"report":{"errors":[{"kind":"submitted"}]}}]}"#));
        assert!(!failed(r#"{"accounts":[{"report":{"errors":[{"kind":"submitted"},{"kind":"unreached"}]}}]}"#));
        assert!(!failed(r#"{"accounts":[{"error":"x"}]}"#));
        assert!(!failed(r#""x""#));
    }

    #[test]
    fn a_path_of_windows_is_a_valid_toml_string() {
        assert_eq!(quoted(r"C:\Users\Zoé\mails"), r#""C:\\Users\\Zoé\\mails""#);
        assert_eq!(command_line(&["a b".into(), "lire".into()]), r#"["a b", "lire"]"#);
    }
}
