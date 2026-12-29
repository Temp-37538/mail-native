//! The code to sign in, or to confirm something, that a mail brings.
use crate::text::fold;

/// How much of a mail is looked at.
const LONGEST: usize = 20_000;
/// How far from the word « code » it may be, in words: after it, and before it.
const NEAR: [usize; 2] = [14, 6];
/// The same for one that begins a line or a sentence: a page laid out by its
/// sender loses many of its lines.
const NEAR_APART: [usize; 2] = [40, 12];

/// What is said of such a code, and not of the one of a shop or of a town.
const ABOUT: [&str; 34] = [
    "verif",
    "connexion",
    "connect",
    "login",
    "log in",
    "logging in",
    "sign in",
    "sign-in",
    "signin",
    "signing in",
    "sign up",
    "securi",
    "authent",
    "identi",
    "confirm",
    "usage unique",
    "one-time",
    "one time",
    "single-use",
    "temporaire",
    "temporary",
    "expire",
    "password",
    "mot de passe",
    "inscription",
    "anmeld",
    "sicherheit",
    "bestatig",
    "iniciar sesion",
    "contrasena",
    "accesso",
    "التحقق",
    "الدخول",
    "تأكيد",
];

const CODE: [&str; 12] =
    ["code", "codes", "passcode", "otp", "pin", "codigo", "codice", "one-time", "رمز", "الرمز", "رمزك", "كود"];

/// Next to « code », they say that it is another kind.
const OTHER: [&str; 33] = [
    "promo",
    "promotion",
    "promotionnel",
    "promotional",
    "reduction",
    "remise",
    "discount",
    "coupon",
    "voucher",
    "cadeau",
    "gift",
    "avantage",
    "parrainage",
    "parrain",
    "referral",
    "invite",
    "postal",
    "postcode",
    "zip",
    "area",
    "country",
    "pays",
    "client",
    "article",
    "produit",
    "product",
    "barre",
    "barres",
    "qr",
    "source",
    "error",
    "erreur",
    "route",
];

/// Before a number, they say what it counts or names.
const NUMBERED: [&str; 17] = [
    "commande",
    "order",
    "facture",
    "invoice",
    "reference",
    "ref",
    "ticket",
    "dossier",
    "n",
    "n°",
    "nº",
    "no",
    "numero",
    "number",
    "ending",
    "copyright",
    "©",
];

/// The same, unless a mark is between them: « ton compte : 482913 ».
const HELD: [&str; 3] = ["compte", "account", "client"];

const UNITS: [&str; 12] =
    ["€", "eur", "euros", "$", "usd", "dollars", "minutes", "min", "heures", "hours", "points", "km"];

struct Word<'a> {
    /// Without the marks around it. Empty for a link or an address.
    text: &'a str,
    folded: String,
    line: usize,
    /// Whether a mark separates it from the one before, and from the next.
    opens: bool,
    closes: bool,
    /// Whether a sentence ends there, or tells what follows.
    ends: bool,
}

struct Candidate {
    first: usize,
    last: usize,
    code: String,
    is_alone: bool,
    is_apart: bool,
}

/// The code that a mail of this subject and text brings, ready to be typed.
pub fn code(subject: &str, body: &str) -> Option<String> {
    let end = body.char_indices().nth(LONGEST).map_or(body.len(), |(end, _)| end);
    let words = words(subject, &body[..end]);
    let all = words.iter().map(|word| &*word.folded).collect::<Vec<_>>().join(" ");
    if !ABOUT.iter().any(|about| all.contains(about)) {
        return None;
    }
    let named: Vec<usize> = (0..words.len()).filter(|at| is_named(&words, *at)).collect();
    let far = |candidate: &Candidate| {
        let [after, before] = if candidate.is_apart { NEAR_APART } else { NEAR };
        let far = named.iter().filter_map(|at| match *at < candidate.first {
            true => Some(candidate.first - at).filter(|far| *far <= after),
            // More often after the word than before it.
            false => Some(at - candidate.last).filter(|far| *far <= before).map(|far| far * 2),
        });
        // In thirds: one apart from the rest is the one to be seen.
        far.min().filter(|far| *far <= 2 || !is_doubtful(&words, candidate)).map(|far| match candidate.is_apart {
            true => far,
            false => far * 3,
        })
    };
    let found = candidates(&words).into_iter().filter_map(|candidate| Some((far(&candidate)?, candidate)));
    found.min_by_key(|(far, _)| *far).map(|(_, candidate)| candidate.code)
}

fn words<'a>(subject: &'a str, body: &'a str) -> Vec<Word<'a>> {
    let is_mark = |c: char| !c.is_alphanumeric() && !"#$€£%+°º©&".contains(c);
    let mut words = Vec::new();
    for (line, text) in std::iter::once(subject).chain(body.lines()).enumerate() {
        for whole in text.split_whitespace() {
            if whole.contains(['/', '@', '\\']) || whole.starts_with("www.") {
                words.push(Word { text: "", folded: String::new(), line, opens: true, closes: true, ends: false });
                continue;
            }
            for part in whole.split_inclusive([':', '=', '\'', '’']) {
                let text = part.trim_matches(is_mark);
                let ends = part.ends_with(['.', ':', '!', '?']);
                if !text.is_empty() {
                    let (opens, closes) = (part.starts_with(is_mark), part.ends_with(is_mark));
                    words.push(Word { text, folded: fold(text), line, opens, closes, ends });
                } else if let Some(last) = words.last_mut() {
                    // « compte : »
                    (last.closes, last.ends) = (true, last.ends || ends);
                }
            }
        }
    }
    words
}

/// Whether this word names such a code.
fn is_named(words: &[Word], at: usize) -> bool {
    let word = |at: usize| words.get(at).map_or("", |word| &*word.folded);
    let before = |back: usize| at.checked_sub(back).map_or("", word);
    let named = word(at);
    // « Sicherheitscode », but neither « barcode » nor « postcode ».
    let is_joined = named.len() > 9 && named.ends_with("code") && !named.starts_with("promo");
    let is_code = CODE.contains(&named) || is_joined || (named == "unique" && before(1) == "usage");
    let next = match word(at + 1) {
        "de" | "d" | "du" | "of" => word(at + 2),
        next => next,
    };
    let next = if next == "la" { word(at + 3) } else { next };
    is_code && !OTHER.contains(&next) && !OTHER.contains(&before(1))
}

fn candidates(words: &[Word]) -> Vec<Candidate> {
    let mut found = Vec::new();
    let mut first = 0;
    while first < words.len() {
        // « 482 913 » is one code in two words.
        let goes_on = |at: usize| {
            let (one, next) = (&words[at], words.get(at + 1));
            next.is_some_and(|next| {
                next.line == one.line && !one.closes && !next.opens && is_digits(one.text) && is_digits(next.text)
            })
        };
        let last = (first..words.len()).find(|at| !goes_on(*at)).unwrap_or(first);
        let (line, before) = (words[first].line, first.checked_sub(1).map(|at| &words[at]));
        let next = words.get(last + 1);
        let is_alone = before.is_none_or(|word| word.line != line) && next.is_none_or(|word| word.line != line);
        let is_apart = before.is_none_or(|word| word.line != line || word.ends);
        let is_held = |word: &&Word| HELD.contains(&&*word.folded) && !word.closes && word.line == line;
        let is_counted = before.is_some_and(|word| NUMBERED.contains(&&*word.folded) || is_held(&word))
            || next.is_some_and(|word| word.line == line && UNITS.contains(&&*word.folded));
        let parts: Vec<&str> = words[first..=last].iter().map(|word| word.text).collect();
        if !is_counted && let Some(code) = read(&parts) {
            found.push(Candidate { first, last, code, is_alone, is_apart });
        }
        first = last + 1;
    }
    found
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The code that these words are, if they look like one.
fn read(parts: &[&str]) -> Option<String> {
    let parts: Vec<&str> = match parts {
        [one] => match one.split_once('-') {
            // « G-482913 »: the letter is already in the field.
            Some((letter, digits)) if letter.len() == 1 && !is_digits(letter) && is_digits(digits) => vec![digits],
            Some((left, right)) if is_digits(left) && is_digits(right) => vec![left, right],
            _ => vec![one],
        },
        parts => parts.to_vec(),
    };
    if parts.iter().all(|part| is_digits(part)) {
        let lengths: Vec<usize> = parts.iter().map(|part| part.len()).collect();
        let is_code = match lengths[..] {
            [alone] => (4..=8).contains(&alone),
            [3, 3] | [4, 4] => true,
            _ => (4..=8).contains(&lengths.len()) && lengths.iter().all(|length| *length == 1),
        };
        return is_code.then(|| parts.concat());
    }
    let [one] = parts[..] else { return None };
    let bare = one.replacen('-', "", 1);
    let letters = bare.bytes().all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase());
    // Mixed, as « K7F2P »: « NOEL25 » or « CMD-1234 » is another thing.
    let turns = bare.as_bytes().windows(2).filter(|two| two[0].is_ascii_digit() != two[1].is_ascii_digit()).count();
    (letters && (5..=8).contains(&bare.len()) && turns >= 2).then(|| one.to_owned())
}

/// Whether it may as well be a year or the postcode of an address, when the
/// word « code » is not right by it.
fn is_doubtful(words: &[Word], candidate: &Candidate) -> bool {
    let code = &*candidate.code;
    if candidate.is_alone || !is_digits(code) {
        return false;
    }
    let begins_high = |word: &Word| word.text.starts_with(char::is_uppercase);
    let (before, next) = (candidate.first.checked_sub(1).map(|at| &words[at]), words.get(candidate.last + 1));
    let town = next.is_some_and(|word| word.line == words[candidate.last].line && begins_high(word));
    let state = before.is_some_and(|word| word.text.len() == 2 && word.text.bytes().all(|b| b.is_ascii_uppercase()));
    match code.len() {
        4 => code.starts_with("19") || code.starts_with("20"),
        5 => !words[candidate.last].closes && town || state,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_of_a_mail_is_found() {
        for (subject, body, expected) in [
            ("Ton code de connexion", "Bonjour,\n\nVoici ton code :\n\n482913\n\nIl expire dans 10 minutes.", "482913"),
            ("482913 est ton code de vérification", "Bonjour", "482913"),
            ("Your verification code", "Your code is 482 913. 10 minutes left.", "482913"),
            ("Google", "Votre code de validation est G-482913, ne le confirmez à personne", "482913"),
            ("Slack confirmation code: K7P-2QX", "", "K7P-2QX"),
            ("Votre compte Steam", "Code Steam Guard pour vous connecter :\nK7F2P\n", "K7F2P"),
            ("Connexion", "Mot de passe à usage unique : 4829", "4829"),
            ("Security alert", "Use 48291377 as your one-time passcode", "48291377"),
            ("Anmeldung", "Ihr Sicherheitscode lautet 482913.", "482913"),
            ("رمز التحقق", "رمز التحقق الخاص بك هو 482913", "482913"),
            ("Vérifie ton adresse", "Saisis ce code\n4 8 2 9 1 3\n", "482913"),
            ("Connexion", "Voici le code à saisir pour te connecter à ton compte Atelier : 482913", "482913"),
            // The lines of a page are not all there.
            (
                "Connexion",
                "Saisis ce code pour te connecter à ton compte Atelier depuis un nouvel appareil sous Windows : \
                 482913 Il expire dans 10 minutes.\nAtelier, 75011 Paris",
                "482913",
            ),
            // A code may look like a year when it is right after the word.
            ("Sign in", "Your code: 2048\n© 2026 Atelier", "2048"),
            // The closest, and not the numbers around.
            (
                "Commande 77881234",
                "Pour confirmer la commande 77881234 de 1500 euros du 27/12/2026, entre ce code :\n\n482913\n\n\
                 Atelier, 12 rue des Lilas, 75011 Paris",
                "482913",
            ),
        ] {
            assert_eq!(code(subject, body).as_deref(), Some(expected), "{subject} : {body}");
        }
    }

    #[test]
    fn other_numbers_are_no_code() {
        for (subject, body) in [
            ("Plans du salon", "Bonjour, voici les plans. Le devis 482913 est joint."),
            ("-25 % ce week-end", "Avec le code promo 482913, confirme vite ta commande. Il expire dimanche."),
            ("Soldes", "Ton code : NOEL25\nConnecte-toi pour en profiter"),
            ("Ta facture", "Facture 482913 confirmée. Ton code client 77881234 ne change pas."),
            ("Adresse à vérifier", "Ton code postal 75011 est-il le bon ?"),
            (
                "Ton lien de connexion",
                "Clique ici : https://atelier.example/?code=482913\nSi tu n'as pas demandé de code, ignore ce mail.\n\
                 Atelier, 12 rue des Lilas, 75011 Paris\n© 2026 Atelier",
            ),
            ("Sign-in link", "Did not ask for a code? Ignore it.\nAcme, 1 Main Street, San Francisco, CA 94107"),
            ("Rendez-vous confirmé", "Appelle le 06 12 34 56 78, code de l'immeuble au téléphone."),
            ("Connexion", "Le code arrive par SMS sur le numéro finissant par 12. Aide : 0800 123 456"),
            ("", ""),
        ] {
            assert_eq!(code(subject, body), None, "{subject} : {body}");
        }
    }

    #[test]
    fn a_long_mail_takes_no_time() {
        let start = std::time::Instant::now();
        let long = "Ton code de connexion 1234 5678 9012 é ".repeat(50_000);
        code("", &long);
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    }
}
