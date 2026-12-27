//! Les faux mails : quelques-uns écrits à la main, et des milliers composés.
use super::{ACCOUNTS, HOUR, Mail};
use crate::{Attachment, MailId, Person, Role, Summary, text::preview, threads};

const DAY: i64 = 24 * HOUR;
/// How many are composed in each folder.
const COMPOSED: [(Role, usize); 5] =
    [(Role::Inbox, 280), (Role::Sent, 400), (Role::Archive, 9_600), (Role::Spam, 24), (Role::Trash, 24)];

/// The folders of its own that a mailbox has, and how many mails are in each.
pub fn own(number: u32) -> &'static [(Role, usize)] {
    match number {
        1 => &[
            (Role::Own("Famille"), 31),
            (Role::Own("Maison"), 12),
            (Role::Own("Maison/Factures"), 48),
            (Role::Own("Maison/Travaux"), 9),
            (Role::Own("Voyages"), 17),
        ],
        2 => &[
            (Role::Own("Clients"), 64),
            (Role::Own("Comptabilité"), 26),
            // As Outlook has them, the folder they are in being empty.
            (Role::Own("Problèmes de synchronisation/Conflits"), 3),
            (Role::Own("Problèmes de synchronisation/Défaillances locales"), 5),
        ],
        _ => &[],
    }
}

pub fn owner(number: u32) -> Person {
    person("Moi", ["moi@boite.example", "contact@mon-atelier.example", "perso@courrier.example"][number as usize - 1])
}

fn mail_id(account: u32, local: String) -> MailId {
    MailId { account, local }
}

fn person(name: &str, address: &str) -> Person {
    Person { name: name.into(), address: address.into() }
}

/// Where a sender asks the answers to go, for the one that does.
pub fn reply_to(sender: &str) -> Vec<String> {
    let elsewhere = (sender == "suivi@colibri.example").then(|| "service.client@colibri.example".to_owned());
    elsewhere.into_iter().collect()
}

struct Written {
    /// How long ago, in minutes.
    ago: i64,
    from: (&'static str, &'static str),
    subject: &'static str,
    body: &'static str,
    unread: bool,
    starred: bool,
    attachments: &'static [(&'static str, u64)],
}

const WRITTEN: [Written; 14] = [
    Written {
        ago: 6,
        from: ("Léa Fontanel", "lea@atelier-fontanel.example"),
        subject: "Plans du salon, version 3",
        body: "Bonjour,\n\nVoici la troisième version des plans. J'ai tenu compte de tes remarques :\n\n– la bibliothèque passe sur le mur du fond ;\n– la porte coulissante remplace la porte battante ;\n– le bureau gagne 40 cm.\n\nIl me reste une question : préfères-tu garder le radiateur sous la fenêtre, ou le déplacer près de l'entrée ? Le déplacer coûte environ 350 €, mais libère toute la longueur du mur.\n\nSi c'est bon pour toi, je lance la commande des panneaux lundi.\n\nBonne journée,\nLéa",
        unread: true,
        starred: true,
        attachments: &[("plans-salon-v3.pdf", 2_410_000), ("vue-3d.png", 1_180_000)],
    },
    Written {
        ago: 31,
        from: ("Transports Colibri", "suivi@colibri.example"),
        subject: "Votre colis arrive aujourd'hui",
        body: "Bonjour,\n\nVotre colis sera livré aujourd'hui entre 14 h et 16 h.\n\nNuméro de suivi : CLB-0042-7781\nContenu : 1 carton, 3,2 kg\n\nEn cas d'absence, le livreur le déposera au point relais le plus proche. Vous aurez dix jours pour le récupérer.\n\nL'équipe Colibri",
        unread: true,
        starred: false,
        attachments: &[],
    },
    Written {
        ago: 74,
        from: ("Karim Belhadj", "karim@belhadj.example"),
        subject: "Samedi matin ?",
        body: "Salut,\n\nJe passe dans ton coin samedi matin. On se retrouve vers 10 h pour prendre un café et regarder le vélo ? J'apporte les outils et la chambre à air.\n\nDis-moi si l'heure te va, sinon dimanche marche aussi.\n\nKarim",
        unread: true,
        starred: false,
        attachments: &[],
    },
    Written {
        ago: 142,
        from: ("Cuisines Marval", "contact@marval.example"),
        subject: "Devis cuisine n° 2026-318",
        body: "Bonjour,\n\nSuite à notre rendez-vous, vous trouverez ci-joint le devis de votre cuisine.\n\nMeubles et façades : 4 280 €\nPlan de travail : 960 €\nPose : 1 150 €\n\nTotal : 6 390 €, valable 30 jours.\n\nLa pose demande trois jours. Les prochaines dates libres sont à partir du 18 janvier.\n\nCordialement,\nNadia Marval",
        unread: true,
        starred: true,
        attachments: &[("devis-2026-318.pdf", 318_000)],
    },
    Written {
        ago: 265,
        from: ("École Al-Bayane", "cours@al-bayane.example"),
        subject: "Cours d'arabe : leçon 4",
        body: "As-salâmu ʿalaykum,\n\nLa leçon 4 porte sur la phrase nominale. À préparer pour la prochaine fois :\n\nالكتابُ جديدٌ\nالبيتُ كبيرٌ\nالطالبُ في المدرسةِ\n\nLisez chaque phrase à voix haute, puis repérez le sujet et l'attribut. La fiche d'exercices est jointe.\n\nLe cours commence à 18 h 30.",
        unread: false,
        starred: false,
        attachments: &[("lecon-4.pdf", 540_000)],
    },
    Written {
        ago: 390,
        from: ("Banque Orée", "releves@oree.example"),
        subject: "Votre relevé de décembre est disponible",
        body: "Bonjour,\n\nVotre relevé de compte du mois de décembre est disponible dans votre espace client.\n\nNous ne vous demanderons jamais votre code par mail.\n\nBanque Orée",
        unread: false,
        starred: false,
        attachments: &[],
    },
    Written {
        ago: 1_490,
        from: ("Inès Carrel", "ines@studio-nord.example"),
        subject: "Compte rendu de la réunion",
        body: "Bonjour à tous,\n\nLe résumé de la réunion d'hier :\n\n1. La nouvelle version sort le 12 janvier.\n2. Hugo termine la page d'accueil avant vendredi.\n3. On garde l'ancien formulaire jusqu'à la fin du mois.\n4. Prochaine réunion mardi à 9 h 30.\n\nDites-moi si j'ai oublié quelque chose.\n\nInès",
        unread: true,
        starred: false,
        attachments: &[],
    },
    Written {
        ago: 1_720,
        from: ("Hugo Tessier", "hugo@studio-nord.example"),
        subject: "Re: Page d'accueil",
        body: "J'ai poussé la nouvelle page. Elle se charge en 0,4 s au lieu de 1,9 s : les images sont enfin à la bonne taille.\n\nTu peux regarder quand tu as cinq minutes ? Je voudrais ton avis sur le titre, je le trouve un peu long.\n\nHugo",
        unread: false,
        starred: false,
        attachments: &[("avant-apres.png", 860_000)],
    },
    Written {
        ago: 2_950,
        from: ("Cabinet Dr Aumont", "rdv@cabinet-aumont.example"),
        subject: "Rappel : rendez-vous mercredi à 11 h 15",
        body: "Bonjour,\n\nNous vous rappelons votre rendez-vous mercredi à 11 h 15.\n\nMerci d'arriver dix minutes en avance avec votre carte et votre dernière ordonnance. Pour annuler, prévenez-nous au moins 24 heures avant.\n\nLe secrétariat",
        unread: false,
        starred: true,
        attachments: &[],
    },
    Written {
        ago: 4_400,
        from: ("Rail Horizon", "billets@rail-horizon.example"),
        subject: "Votre billet Lyon – Paris",
        body: "Bonjour,\n\nVotre billet est confirmé.\n\nDépart : Lyon, 8 h 04\nArrivée : Paris, 10 h 02\nVoiture 7, place 42, côté fenêtre\n\nPrésentez le billet joint, imprimé ou sur votre téléphone.\n\nBon voyage,\nRail Horizon",
        unread: false,
        starred: false,
        attachments: &[("billet.pdf", 96_000)],
    },
    Written {
        ago: 5_900,
        from: ("Maman", "maman@famille.example"),
        subject: "Les photos de dimanche",
        body: "Coucou,\n\nVoici les photos de dimanche. Celle du jardin est ma préférée !\n\nPense à me rapporter le grand plat la prochaine fois. Et couvre-toi, il va faire froid cette semaine.\n\nJe t'embrasse",
        unread: false,
        starred: false,
        attachments: &[("jardin.jpg", 3_900_000), ("repas.jpg", 4_200_000), ("famille.jpg", 4_050_000)],
    },
    Written {
        ago: 7_300,
        from: ("Agence Les Tilleuls", "location@tilleuls.example"),
        subject: "Quittance de loyer",
        body: "Bonjour,\n\nVous trouverez ci-joint la quittance de votre loyer.\n\nNous vous informons aussi que l'ascenseur sera en maintenance jeudi, de 9 h à 12 h.\n\nCordialement,\nAgence Les Tilleuls",
        unread: false,
        starred: false,
        attachments: &[("quittance.pdf", 74_000)],
    },
    Written {
        ago: 8_900,
        from: ("Librairie du Port", "commandes@librairie-port.example"),
        subject: "Votre livre est arrivé",
        body: "Bonjour,\n\nLe livre que vous avez commandé est arrivé. Il vous attend à la librairie pendant quinze jours.\n\nNous sommes ouverts du mardi au samedi, de 10 h à 19 h.\n\nÀ bientôt,\nLa Librairie du Port",
        unread: false,
        starred: false,
        attachments: &[],
    },
    Written {
        ago: 9_800,
        from: ("Énergie Verdon", "clients@verdon.example"),
        subject: "Votre facture d'électricité",
        body: "Bonjour,\n\nVotre facture est prête.\n\nMontant : 63,20 €\nPrélèvement : le 5 janvier\n\nVotre consommation baisse de 8 % par rapport à l'an dernier à la même période.\n\nÉnergie Verdon",
        unread: false,
        starred: false,
        attachments: &[("facture.pdf", 121_000)],
    },
];

/// How many minutes ago, by whom (nobody else: the owner), and what.
type Said = (i64, Option<(&'static str, &'static str)>, &'static str);

/// A conversation: each mail with how long ago it came, in minutes, and who
/// wrote it, or no one for the owner.
struct Exchange {
    subject: &'static str,
    other: (&'static str, &'static str),
    mails: &'static [Said],
    unread: usize,
}

const PAUL: (&str, &str) = ("Paul Mercier", "paul@mercier.example");
const NORA: (&str, &str) = ("Nora Haddad", "nora@haddad.example");

const EXCHANGES: [Exchange; 2] = [
    Exchange {
        subject: "Week-end à la montagne",
        other: PAUL,
        mails: &[
            (
                1_560,
                None,
                "Salut Paul,\n\nEst-ce que le chalet est toujours libre le deuxième week-end de janvier ?\n\nOn serait quatre, on arriverait le vendredi soir.",
            ),
            (
                1_390,
                Some(PAUL),
                "Salut,\n\nOui, il est libre ! Il y a six couchages, donc aucun souci.\n\nPense aux chaînes, la route est enneigée après le col.\n\nPaul\n\nLe 26 décembre à 15 h, Moi a écrit :\n> Est-ce que le chalet est toujours libre le deuxième week-end de janvier ?\n> On serait quatre, on arriverait le vendredi soir.",
            ),
            (95, None, "Parfait, on prend les chaînes.\n\nOn apporte quoi pour le repas du soir ?"),
            (
                18,
                Some(PAUL),
                "Le fromage, je m'occupe du reste.\n\nLes clés sont chez la voisine, au numéro 12. Je la préviens que vous arrivez vers 20 h.\n\nÀ bientôt,\nPaul\n\nLe 27 décembre à 15 h, Moi a écrit :\n> Parfait, on prend les chaînes.\n>\n> On apporte quoi pour le repas du soir ?",
            ),
        ],
        unread: 1,
    },
    Exchange {
        subject: "Réunion de rentrée",
        other: NORA,
        mails: &[
            (
                1_900,
                Some(NORA),
                "Bonjour,\n\nJe propose le mardi 5 janvier à 18 h pour la réunion de rentrée. Ça vous va ?\n\nNora",
            ),
            (1_700, Some(("Samir Ouali", "samir@ouali.example")), "Mardi me va très bien.\n\nSamir"),
            (1_650, Some(NORA), "Super, c'est noté pour mardi. Je réserve la salle.\n\nNora"),
        ],
        unread: 0,
    },
];

fn exchanged(at: usize, exchange: &Exchange, now: i64) -> Vec<Mail> {
    let me = owner(1);
    let last = exchange.mails.len();
    let one = |(place, (ago, from, body)): (usize, &Said)| {
        let subject = if place == 0 { exchange.subject.to_owned() } else { format!("Re: {}", exchange.subject) };
        let summary = Summary {
            id: mail_id(1, format!("exchange-{at}-{place}")),
            folder: if from.is_some() { Role::Inbox } else { Role::Sent },
            from: from.map_or_else(|| me.clone(), |(name, address)| person(name, address)),
            to: if from.is_some() { me.address.clone() } else { exchange.other.1.to_owned() },
            subject,
            preview: preview(body),
            date: now - ago * 60,
            seen: place + exchange.unread < last,
            starred: false,
            attached: false,
            thread: threads::key(&format!("exchange-{at}")),
        };
        Mail::new(summary, (*body).to_owned(), Vec::new())
    };
    exchange.mails.iter().enumerate().map(one).collect()
}

const PEOPLE: [(&str, &str); 16] = [
    ("Inès Carrel", "ines@studio-nord.example"),
    ("Hugo Tessier", "hugo@studio-nord.example"),
    ("Karim Belhadj", "karim@belhadj.example"),
    ("Léa Fontanel", "lea@atelier-fontanel.example"),
    ("Samir Ouali", "samir@ouali.example"),
    ("Claire Dumont", "claire@dumont.example"),
    ("Yanis Moreau", "yanis@moreau.example"),
    ("Sofia Lindgren", "sofia@lindgren.example"),
    ("Banque Orée", "releves@oree.example"),
    ("Transports Colibri", "suivi@colibri.example"),
    ("Rail Horizon", "billets@rail-horizon.example"),
    ("Énergie Verdon", "clients@verdon.example"),
    ("Librairie du Port", "commandes@librairie-port.example"),
    ("Agence Les Tilleuls", "location@tilleuls.example"),
    ("Mairie de Valmont", "accueil@valmont.example"),
    ("Assurances Brume", "contrats@brume.example"),
];

const SUBJECTS: [&str; 15] = [
    "Point sur le dossier",
    "Votre facture",
    "Question rapide",
    "Rendez-vous de la semaine",
    "Confirmation de commande",
    "Documents à signer",
    "Nouvelle version à relire",
    "Horaires modifiés",
    "Merci pour ton aide",
    "Relance",
    "Suivi de livraison",
    "Compte rendu",
    "Invitation",
    "Mise à jour de votre contrat",
    "Idées pour la suite",
];

const OPENINGS: [&str; 7] = [
    "Je reviens vers toi au sujet de notre dernier échange.",
    "Voici les informations demandées, avec les corrections de la semaine.",
    "Petit message pour te tenir au courant de l'avancement.",
    "Nous avons bien reçu votre demande et nous la traitons.",
    "Tout est prêt de notre côté, il ne manque que votre accord.",
    "J'ai relu le document et je n'ai que deux remarques.",
    "La date a changé, merci de le noter dans votre agenda.",
];

const MIDDLES: [&str; 8] = [
    "Le premier point est réglé. Pour le second, il faut encore attendre une réponse, sans doute avant la fin de la semaine.",
    "Le montant reste le même que l'an dernier. Aucune démarche n'est nécessaire si votre adresse n'a pas changé.",
    "Peux-tu regarder la page 3 en priorité ? C'est là que se trouvent les changements les plus importants.",
    "Le rendez-vous aura lieu au même endroit, une demi-heure plus tard que prévu.",
    "La livraison est prévue sous trois à cinq jours. Vous recevrez un message la veille.",
    "J'ai tout rangé dans le dossier partagé, avec un fichier par sujet pour s'y retrouver.",
    "Si une date vous convient mieux, répondez simplement à ce message.",
    "On peut en parler de vive voix si c'est plus simple, je suis libre demain après 15 h.",
];

const CLOSINGS: [&str; 5] = ["Bonne journée,", "À bientôt,", "Cordialement,", "Merci d'avance,", "Bien à vous,"];

/// Always the same draws, for the same mails at each start.
struct Draws(u64);

impl Draws {
    fn below(&mut self, limit: usize) -> usize {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    fn one<T: Copy>(&mut self, among: &[T]) -> T {
        among[self.below(among.len())]
    }
}

/// Those written by hand are shared between the accounts. The first one has
/// most of those composed.
pub fn all(number: u32, now: i64) -> Vec<Mail> {
    let mine = |at: &usize| at % ACCOUNTS as usize == number as usize - 1;
    let mut mails: Vec<Mail> = WRITTEN
        .iter()
        .enumerate()
        .filter(|(at, _)| mine(at))
        .map(|(at, mail)| written(number, at, mail, now))
        .collect();
    if number == 1 {
        mails.push(draft(number, now));
        mails.extend(EXCHANGES.iter().enumerate().flat_map(|(at, exchange)| exchanged(at, exchange, now)));
    }
    let mut draws = Draws(number.into());
    for (role, count) in COMPOSED {
        let count = if number == 1 { count } else { count / 8 };
        // After those written by hand.
        let mut date = now - 7 * DAY;
        for at in 0..count {
            date -= 600 + draws.below(5 * HOUR as usize) as i64;
            mails.push(composed(number, role, at, date, &mut draws));
        }
    }
    for (role, count) in own(number) {
        let mut date = now - DAY;
        for at in 0..*count {
            date -= 600 + draws.below(4 * DAY as usize) as i64;
            mails.push(composed(number, *role, at, date, &mut draws));
        }
    }
    mails
}

fn written(number: u32, at: usize, mail: &Written, now: i64) -> Mail {
    let summary = Summary {
        id: mail_id(number, format!("written-{at}")),
        folder: Role::Inbox,
        from: person(mail.from.0, mail.from.1),
        to: owner(number).address,
        subject: mail.subject.into(),
        preview: preview(mail.body),
        date: now - mail.ago * 60,
        seen: !mail.unread,
        starred: mail.starred,
        attached: !mail.attachments.is_empty(),
        thread: threads::key(&format!("written-{at}")),
    };
    let attachments = mail.attachments.iter().map(|&(name, bytes)| Attachment { name: name.into(), bytes }).collect();
    Mail::new(summary, mail.body.into(), attachments)
}

fn draft(number: u32, now: i64) -> Mail {
    let body = "Bonjour Nadia,\n\nMerci pour le devis. Avant de signer, j'aurais une question sur le plan de travail :";
    let summary = Summary {
        id: mail_id(number, "draft-0".into()),
        folder: Role::Drafts,
        from: owner(number),
        to: "contact@marval.example".into(),
        subject: "Re: Devis cuisine n° 2026-318".into(),
        preview: preview(body),
        date: now - 2 * HOUR,
        seen: true,
        starred: false,
        attached: false,
        thread: threads::key("draft-0"),
    };
    Mail::new(summary, body.into(), Vec::new())
}

fn composed(number: u32, role: Role, at: usize, date: i64, draws: &mut Draws) -> Mail {
    let other = draws.one(&PEOPLE);
    let me = owner(number);
    let sent = role == Role::Sent;
    let (from, to) = match sent {
        true => (me, other.1.to_owned()),
        false => (person(other.0, other.1), me.address),
    };
    let subject = draws.one(&SUBJECTS);
    let subject = if draws.below(4) == 0 { format!("Re: {subject}") } else { subject.to_owned() };
    let mut body = format!("Bonjour,\n\n{}\n\n", draws.one(&OPENINGS));
    for _ in 0..1 + draws.below(3) {
        body.push_str(draws.one(&MIDDLES));
        body.push_str("\n\n");
    }
    body.push_str(draws.one(&CLOSINGS));
    if !sent {
        body.push('\n');
        body.push_str(&from.name);
    }
    let attachments = match draws.below(6) {
        0 => vec![Attachment { name: "document.pdf".into(), bytes: 40_000 + draws.below(2_000_000) as u64 }],
        _ => Vec::new(),
    };
    let summary = Summary {
        id: mail_id(number, format!("{role:?}-{at}").to_lowercase()),
        folder: role,
        from,
        to,
        subject,
        preview: preview(&body),
        date,
        seen: true,
        starred: draws.below(90) == 0,
        attached: !attachments.is_empty(),
        thread: threads::key(&format!("{role:?}-{at}")),
    };
    Mail::new(summary, body, attachments)
}
