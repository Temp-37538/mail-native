//! A mail server of this computer, reached through relays that can be cut.
use crate::{
    Result,
    account::{Account, NAME, write_local_config},
    tools::{self, command_line, quoted},
};
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};

const ADDRESS: &str = "essai@example.org";
/// What the server takes as password and as OAuth token. It guards nothing.
const TOKEN: &str = "jeton-de-repetition";
/// The ports GreenMail opens in its test setup.
const IMAP: u16 = 3143;
const SMTP: u16 = 3025;
/// The name of the token in the vault.
const SECRET: &str = "repetition";

pub struct Rehearsal {
    folder: PathBuf,
    online: Arc<AtomicBool>,
    server: Child,
}

impl Drop for Rehearsal {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        if cfg!(windows)
            && let Ok(coffre) = tools::path("coffre")
        {
            let _ = Command::new(coffre).args(["effacer", SECRET]).status();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

pub fn start(jar: &str) -> Result<Rehearsal> {
    if [IMAP, SMTP].iter().any(|&port| TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()) {
        return Err("un serveur mail tourne déjà sur cette machine".into());
    }
    let folder = std::env::temp_dir().join(format!("mail-native-repetition-{}", std::process::id()));
    fs::create_dir_all(&folder)?;
    let server = Command::new("java")
        .args(["-Dgreenmail.setup.test.all", "-Dgreenmail.hostname=127.0.0.1", "-Dgreenmail.users.login=email"])
        .arg(format!("-Dgreenmail.users=essai:{TOKEN}@example.org"))
        .args(["-jar", jar])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("java ne se lance pas : {error}"))?;
    let account = Rehearsal { folder, online: Arc::new(AtomicBool::new(true)), server };
    account.write_configs()?;
    account.wait_for_server()?;
    account.fill()?;
    Ok(account)
}

/// Passes connections on to `port`, or drops them while the network is cut.
fn relay(port: u16, online: Arc<AtomicBool>) -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let relayed = listener.local_addr()?.port();
    thread::spawn(move || {
        for client in listener.incoming().flatten() {
            if !online.load(SeqCst) {
                continue;
            }
            let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else { continue };
            for (from, to) in [(client.try_clone(), server.try_clone()), (Ok(server), Ok(client))] {
                let (Ok(mut from), Ok(mut to)) = (from, to) else { continue };
                thread::spawn(move || {
                    let _ = io::copy(&mut from, &mut to);
                    let _ = to.shutdown(Shutdown::Write);
                });
            }
        }
    });
    Ok(relayed)
}

/// Gives a fresh token to whoever shows the refresh token, as Google does.
fn token_server() -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let _ = client.set_read_timeout(Some(Duration::from_secs(5)));
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            // The refresh token ends the only request Ortie sends here.
            while !String::from_utf8_lossy(&request).contains("refresh_token=") {
                match client.read(&mut buffer) {
                    Ok(size) if size > 0 => request.extend_from_slice(&buffer[..size]),
                    _ => break,
                }
            }
            let body = format!(r#"{{"access_token":"{TOKEN}","token_type":"Bearer","expires_in":3600}}"#);
            let _ = write!(
                client,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Ok(port)
}

impl Rehearsal {
    fn write_configs(&self) -> Result<()> {
        // Expired, and as long as the longest real ones: the vault has to cut it.
        let expired = format!(
            r#"{{"access_token":"{}","token_type":"Bearer","expires_in":3600,"issued_at":1700000000,"refresh_token":"{}"}}"#,
            "a".repeat(3000),
            "r".repeat(1500),
        );
        let (read, write) = if cfg!(windows) {
            let coffre = tools::path("coffre")?;
            let mut child = Command::new(&coffre).args(["ecrire", SECRET]).stdin(Stdio::piped()).spawn()?;
            child.stdin.take().ok_or("entrée du coffre fermée")?.write_all(expired.as_bytes())?;
            if !child.wait()?.success() {
                return Err("le coffre refuse le jeton de répétition".into());
            }
            (command_line(&coffre, &["lire", SECRET]), command_line(&coffre, &["ecrire", SECRET]))
        } else {
            // No vault here: the token of the rehearsal guards nothing.
            let file = self.folder.join("jeton.json");
            fs::write(&file, expired)?;
            let file = file.to_string_lossy();
            (command_line(Path::new("cat"), &[&file]), command_line(Path::new("tee"), &[&file]))
        };
        let ortie = self.config("ortie");
        fs::write(
            &ortie,
            format!(
                "[accounts.{NAME}]\ndefault = true\nclient-id = \"repetition\"\n\
                 endpoints.token = \"http://127.0.0.1:{}/token\"\n\
                 storage.read.command = {read}\nstorage.write.command = {write}\n",
                token_server()?
            ),
        )?;
        let token = command_line(&tools::path("ortie")?, &["token", "show", "-c", &ortie.to_string_lossy()]);
        let address = quoted(ADDRESS);
        let server = |imap: u16, smtp: u16| {
            format!(
                "imap.server = \"imap://127.0.0.1:{imap}\"\nimap.sasl.xoauth2.username = {address}\n\
                 imap.sasl.xoauth2.token.command = {token}\n\
                 smtp.server = \"smtp://127.0.0.1:{smtp}\"\nsmtp.sasl.plain.username = {address}\n\
                 smtp.sasl.plain.password.raw = \"{TOKEN}\"\n"
            )
        };
        fs::write(
            self.config("neverest"),
            format!(
                "[accounts.{NAME}]\nstore.root = {}\nmail.filter.since = \"30d\"\nimap.item.create = true\nimap.item.delete = false\n{}",
                quoted(self.folder.join("mails").to_string_lossy()),
                server(relay(IMAP, self.online.clone())?, relay(SMTP, self.online.clone())?),
            ),
        )?;
        fs::write(self.config("serveur"), format!("[accounts.{NAME}]\ndefault = true\n{}", server(IMAP, SMTP)))?;
        write_local_config(&self.folder, ADDRESS)
    }

    /// GreenMail opens its ports before it knows its user.
    fn wait_for_server(&self) -> Result<()> {
        let start = Instant::now();
        loop {
            let answer = tools::call("himalaya", &self.config("serveur"), &["mailbox", "list"])?;
            if answer.code == 0 {
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(60) {
                return Err(format!("le faux serveur ne répond pas : {}", answer.json).into());
            }
            thread::sleep(Duration::from_millis(300));
        }
    }

    /// Gives the mailbox its folders and a few messages.
    fn fill(&self) -> Result<()> {
        let config = self.config("serveur");
        for folder in ["Sent", "Drafts"] {
            tools::call("himalaya", &config, &["mailbox", "create", folder])?.success()?;
        }
        for subject in ["Réunion déplacée", "Facture d'électricité", "Photos"] {
            let arguments = ["message", "compose", "--from", ADDRESS, "--to", ADDRESS, "--subject", subject];
            let body = ["--body", "Un message ordinaire, à retrouver sans réseau.", "--send", "--no-save"];
            tools::call("himalaya", &config, &[&arguments[..], &body[..]].concat())?.success()?;
        }
        Ok(())
    }
}

impl Account for Rehearsal {
    fn is_automatic(&self) -> bool {
        true
    }
    fn address(&self) -> &str {
        ADDRESS
    }
    fn folder(&self) -> &Path {
        &self.folder
    }
    fn report(&self) -> PathBuf {
        PathBuf::from("rapport-repetition.txt")
    }
    fn drafts(&self) -> Option<&str> {
        Some("Drafts")
    }
    fn sent(&self) -> &str {
        "Sent"
    }
    fn cut_network(&self) -> Result<()> {
        self.online.store(false, SeqCst);
        Ok(())
    }
    fn restore_network(&self) -> Result<()> {
        self.online.store(true, SeqCst);
        Ok(())
    }
}
