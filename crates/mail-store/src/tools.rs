//! The programs of Pimalaya, called without a window and answering in JSON.
use serde_json::Value;
use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// Where the programs are.
#[derive(Debug, Clone)]
pub struct Tools {
    pub neverest: PathBuf,
    pub himalaya: PathBuf,
    /// The command that prints a secret, given its name last.
    pub vault: Vec<String>,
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
    fn new(output: &Output) -> Self {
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

    /// Why it failed. The rest of a result names messages, which have no
    /// place in a log.
    pub fn reason(&self) -> String {
        let mut reasons = Vec::new();
        for part in std::iter::once(&self.json).chain(self.json["accounts"].as_array().into_iter().flatten()) {
            for value in [&part["code"], &part["error"], &part["sources"], &part["report"]["errors"]] {
                if !value.is_null() && value.as_array().is_none_or(|list| !list.is_empty()) {
                    reasons.push(value.to_string());
                }
            }
        }
        if let Some(text) = self.json.as_str() {
            reasons.push(text.into());
        }
        format!("code {} : {}", self.code, reasons.join(", "))
    }
}

/// Runs a program to its end.
pub fn run(program: &Path, arguments: &[impl AsRef<OsStr>]) -> io::Result<Output> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// The console programs would open one each.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    crate::vault::lend(&mut command);
    command.output()
}

/// Runs a program with its configuration and reads its JSON result.
pub fn call(program: &Path, config: &Path, arguments: &[&str]) -> io::Result<Answer> {
    let mut arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
    arguments.extend([OsStr::new("--json"), OsStr::new("-c"), config.as_os_str()]);
    Ok(Answer::new(&run(program, &arguments)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_why_and_names_no_message() {
        let sync = r#"{"accounts":[{"error":null,"report":{"itemPatch":[{"id":"secret@example.org"}],"errors":[{"kind":"unreached"}]}}]}"#;
        let answer = Answer { code: 4, json: serde_json::from_str(sync).unwrap() };
        assert_eq!(answer.reason(), r#"code 4 : [{"kind":"unreached"}]"#);
    }

    #[test]
    fn an_emptied_folder_is_noticed() {
        let sync = r#"{"accounts":[{"report":{"absences":[{"collection":"INBOX","absent":2}]}},{"error":"x"}]}"#;
        let answer = Answer { code: 3, json: serde_json::from_str(sync).unwrap() };
        assert_eq!(answer.absences(), [serde_json::json!({"collection": "INBOX", "absent": 2})]);
    }

    #[test]
    fn a_path_of_windows_is_a_valid_toml_string() {
        assert_eq!(quoted(r"C:\Users\Zoé\mails"), r#""C:\\Users\\Zoé\\mails""#);
        assert_eq!(command_line(&["a b".into(), "lire".into()]), r#"["a b", "lire"]"#);
    }
}
