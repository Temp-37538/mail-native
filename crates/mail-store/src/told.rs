//! What Himalaya refuses, told in a sentence. It answers an error in JSON and
//! in English, with what a program needs rather than who asked.
use chrono::{DateTime, Local, Utc};
use serde_json::Value;
use std::time::Duration;

const EARLY: &str = "Aucun mail n'est encore reçu : la première réception commence.";

/// Its error, from the JSON it answers.
fn error(answer: &Value) -> (&str, &str) {
    let text = answer["error"].as_str().or(answer.as_str()).unwrap_or("pas de réponse");
    (answer["code"].as_str().unwrap_or_default(), text.trim())
}

pub fn no_folder(name: &str, known: &str) -> String {
    format!("Le dossier « {name} » n'existe pas. Les dossiers : {known}.")
}

pub fn no_mail(folder: &str, id: &str) -> String {
    format!("Aucun mail « {id} » dans le dossier « {folder} ». Cherche-le à nouveau : il a pu changer de dossier.")
}

/// Whether nothing was received yet.
fn is_empty(answer: &Value) -> bool {
    error(answer).1.starts_with("No pimdir store at")
}

/// Why it refused `asked`, the arguments it was given.
pub fn refused(answer: &Value, asked: &Value) -> String {
    let (code, text) = error(answer);
    let given = |name: &str, otherwise| asked[name].as_str().unwrap_or(otherwise).to_owned();
    let folder = given("mailbox", "inbox");
    match code {
        _ if is_empty(answer) => EARLY.into(),
        "mailbox-not-found" => match text.split_once("which holds: ") {
            Some((_, known)) => no_folder(&folder, known),
            None => EARLY.into(),
        },
        "message-not-found" => no_mail(&folder, &given("message-id", "?")),
        "usage-invalid" if text.contains("`page`") => "Cette page n'existe pas : la première est la page 1.".into(),
        _ => format!("Himalaya refuse : {text}"),
    }
}

/// Whether what it refused is an attachment that the mail does not have.
pub fn is_no_file(answer: &Value) -> bool {
    error(answer).1.starts_with("No attachment with id")
}

/// `files`, the ids of the attachments there are, with their names.
pub fn no_file(id: &str, files: &[(String, String)]) -> String {
    let named: Vec<_> = files.iter().map(|(id, name)| format!("{id} ({name})")).collect();
    match named.is_empty() {
        true => "Ce mail n'a pas de pièce jointe.".into(),
        false => format!("Ce mail n'a pas de pièce « {id} ». Ses pièces : {}.", named.join(", ")),
    }
}

/// Why a search was refused, or nothing when there is no index yet.
pub fn search_refused(answer: &Value) -> Option<String> {
    let (_, text) = error(answer);
    if text.starts_with("Open the pimdir search index") || is_empty(answer) {
        return None;
    }
    let Some((kind, about)) = text.strip_prefix("Query refused, ").and_then(|rest| rest.split_once(" at ")) else {
        return Some(format!("La recherche a échoué : {text}"));
    };
    let field = about.split('"').nth(1).unwrap_or_default();
    let why = match kind {
        "empty-query" => "elle est vide.".into(),
        "unknown-field" => {
            format!("« {field}: » n'est pas un champ. Pour chercher ce texte, le mettre entre guillemets.")
        }
        "invalid-date" => {
            format!("« {field} » n'est pas une date. Par exemple : date:2026-03-15, date:2026-01..2026-03 ou date:7d..")
        }
        "unterminated-phrase" => "il manque un guillemet à la fin.".into(),
        "unbalanced-parenthesis" => "il manque une parenthèse.".into(),
        "dangling-operator" => "« and », « or » et « not » veulent un mot après eux.".into(),
        "invalid-wildcard" => "« * » se met à la fin d'un mot, après deux lettres au moins.".into(),
        _ => about.split_once(": ").map_or(about, |(_, why)| why).to_owned(),
    };
    Some(format!("La recherche n'est pas bien écrite : {why}"))
}

/// `à 14:32:05, il y a 40 s`
pub fn when(time: DateTime<Utc>) -> String {
    let ago = (Utc::now() - time).to_std().unwrap_or_default();
    let (time, today) = (time.with_timezone(&Local), Local::now().date_naive());
    let day = if time.date_naive() == today { "à %H:%M:%S" } else { "le %d/%m/%Y à %H:%M" };
    format!("{}, il y a {}", time.format(day), lasting(ago))
}

fn lasting(time: Duration) -> String {
    match time.as_secs() {
        seconds @ 0..120 => format!("{seconds} s"),
        seconds @ 120..7200 => format!("{} min", seconds / 60),
        seconds @ 7200..172_800 => format!("{} h", seconds / 3600),
        seconds => format!("{} jours", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_refusal_is_a_sentence() {
        let asked = json!({"mailbox": "Rien", "message-id": "7"});
        let told = |code: &str, text: &str| refused(&json!({"backtrace": null, "code": code, "error": text}), &asked);
        assert_eq!(
            told("mailbox-not-found", "Mailbox `Rien` not found in the pimdir store, which holds: a/INBOX, a/Maison"),
            "Le dossier « Rien » n'existe pas. Les dossiers : a/INBOX, a/Maison."
        );
        assert_eq!(told("mailbox-not-found", "Mailbox `Rien` not found in the pimdir store"), EARLY);
        assert!(told("message-not-found", "Message `7` not found").starts_with("Aucun mail « 7 » dans"));
        assert!(told("", "No pimdir store at `/x`; check").starts_with("Aucun mail n'est encore reçu"));
        assert_eq!(told("other", "Broken"), "Himalaya refuse : Broken");
        assert_eq!(refused(&json!("Broken"), &asked), "Himalaya refuse : Broken");
        assert!(is_no_file(&json!({"code": null, "error": "No attachment with id 9 on message `7`"})));
        assert_eq!(
            no_file("9", &[("3".into(), "plans.pdf".into())]),
            "Ce mail n'a pas de pièce « 9 ». Ses pièces : 3 (plans.pdf)."
        );
    }

    #[test]
    fn a_search_refused_says_what_to_change() {
        let told = |text: &str| search_refused(&json!({"code": null, "error": text}));
        assert_eq!(told("Open the pimdir search index of `/x`"), None);
        let date = told("Query refused, invalid-date at 5..7: \"zz\" is no date or date range; expected YYYY").unwrap();
        assert!(date.contains("« zz » n'est pas une date"), "{date}");
        let other = told("Query refused, limit-exceeded at 0..9: Too long").unwrap();
        assert_eq!(other, "La recherche n'est pas bien écrite : Too long");
    }

    #[test]
    fn a_time_says_how_long_ago_it_was() {
        assert!(when(Utc::now() - Duration::from_secs(41)).contains(", il y a 41 s"));
        let durations = [119, 120, 7200, 200_000].map(|seconds| lasting(Duration::from_secs(seconds)));
        assert_eq!(durations, ["119 s", "2 min", "2 h", "2 jours"]);
    }
}
