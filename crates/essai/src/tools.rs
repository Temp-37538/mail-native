//! The programs of Pimalaya, called as the application and the agents will.
use crate::Result;
use serde_json::Value;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// A program shipped beside this one.
pub fn path(name: &str) -> Result<PathBuf> {
    let folder = std::env::current_exe()?.parent().ok_or("dossier du programme introuvable")?.to_path_buf();
    let path = folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if path.is_file() { Ok(path) } else { Err(format!("{} manque à côté d'essai", path.display()).into()) }
}

/// A TOML string. JSON escapes are all valid there.
pub fn quoted(text: impl AsRef<str>) -> String {
    Value::from(text.as_ref()).to_string()
}

/// A TOML array running `program` directly, with no shell in between.
pub fn command_line(program: &Path, arguments: &[&str]) -> String {
    let program = program.to_string_lossy();
    let words: Vec<String> = std::iter::once(&*program).chain(arguments.iter().copied()).map(quoted).collect();
    format!("[{}]", words.join(", "))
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

    pub fn success(self) -> Result<Value> {
        if self.code == 0 { Ok(self.json) } else { Err(self.reason().into()) }
    }

    /// Why it failed. The rest of a sync's result names messages, which have no
    /// place in a report.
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

/// Runs `name` with its own configuration and reads its JSON result.
pub fn call(name: &str, config: &Path, arguments: &[&str]) -> Result<Answer> {
    let output =
        Command::new(path(name)?).args(arguments).arg("--json").arg("-c").arg(config).stdin(Stdio::null()).output()?;
    Ok(Answer::new(&output))
}

pub fn version(name: &str) -> Result<String> {
    let output = Command::new(path(name)?).arg("--version").output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
}

/// The tools an agent is offered by the MCP server of Himalaya.
pub fn mcp_tools(config: &Path) -> Result<Vec<Value>> {
    let mut server = Command::new(path("himalaya")?)
        .args(["mcp", "-c"])
        .arg(config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let messages = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"essai","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n",
    );
    // Closing its input ends the server.
    server.stdin.take().ok_or("entrée du serveur MCP fermée")?.write_all(messages.as_bytes())?;
    let answer = Answer::new(&server.wait_with_output()?).json;
    let tools = answer["result"]["tools"].as_array().ok_or("le serveur MCP ne donne pas ses outils")?;
    Ok(tools.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_why_and_names_no_message() {
        let sync = r#"{"accounts":[{"error":null,"report":{"itemPatch":[{"id":"secret@example.org"}],"errors":[{"kind":"unreached"}]}}]}"#;
        let answer = Answer { code: 4, json: serde_json::from_str(sync).unwrap() };
        assert_eq!(answer.reason(), r#"code 4 : [{"kind":"unreached"}]"#);
        let answer = Answer { code: 1, json: Value::from("panne") };
        assert_eq!(answer.reason(), "code 1 : panne");
    }
}
