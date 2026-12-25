//! What waits for its server, over what Himalaya answers. Its lists follow the
//! queue of the store but its searches do not, and neither knows the moves of
//! Gmail, which wait in a file of ours ([`crate::moves`]). An agent that just
//! sorted a mail finds it where it goes, with `pending` until the server has it.
use crate::{
    Home,
    account::NAME,
    moves::{self, Moves},
    store::role,
};
use io_pimdir::{
    client::reader::{PimdirItem, PimdirReader},
    codec::PimdirAction,
    placement::PimdirFlags,
    summary::{PimdirAddress, PimdirSummary},
};
use mail_data::{Role, text::fold};
use serde_json::{Value, json};

/// Its id, and what it is.
type Folder = (String, Option<Role>);

struct Route {
    seq: i64,
    from: String,
    to: String,
}

pub struct Pending {
    /// Follows the queue.
    reader: PimdirReader,
    folders: Vec<Folder>,
    /// The moves Gmail is asked.
    ours: Vec<Route>,
    /// Those of the queue, in their order.
    queued: Vec<Route>,
    /// The other mails with a change in the queue.
    changed: Vec<(i64, String)>,
}

/// Its number, as Himalaya writes it.
fn seq(mail: &Value) -> Option<i64> {
    mail["id"].as_str()?.parse().ok()
}

fn flags(flags: &PimdirFlags) -> Value {
    let told = |flag: &String| json!({"iana": flag.strip_prefix('\\').map(str::to_lowercase), "raw": flag});
    flags.known().into_iter().flatten().map(told).collect()
}

/// A mail of the store as Himalaya lists it.
fn envelope(item: PimdirItem) -> Option<Value> {
    let Some(PimdirSummary::Mail(mail)) = item.summary else { return None };
    let people = |people: &[PimdirAddress]| -> Value {
        people.iter().map(|one| json!({"email": one.address, "name": one.name})).collect()
    };
    Some(json!({
        "date": mail.date, "flags": flags(&item.flags), "from": people(&mail.from),
        "hasAttachment": mail.attachment.unwrap_or_default(), "id": item.seq.to_string(),
        "inReplyTo": mail.in_reply_to, "messageId": mail.message_id, "size": mail.size, "subject": mail.subject,
        "to": people(&mail.to),
    }))
}

impl Pending {
    /// To be read before Himalaya is asked: a change that ends in between is
    /// then in its answer already, which this leaves as it is. Nothing before
    /// the first reception.
    pub fn open(home: &Home) -> Option<Self> {
        let reader = PimdirReader::open(home.store()).ok()?.with_pending();
        let mut collections = reader.list_collections_by_account(Some(NAME)).ok()?;
        // « Archive » before « Famille/Archive », which is the person's.
        collections.sort_by_key(|one| (one.role.is_none(), one.name.matches('/').count()));
        let folders = collections.into_iter().map(|one| (one.id.clone(), role(&one))).collect();
        let moves = Moves::open(home.data.join(moves::FILE)).ok();
        let moves = moves.iter().flat_map(|moves| moves.all());
        let ours = moves.map(|one| Route { seq: one.seq, from: one.from.clone(), to: one.to.clone() }).collect();
        let (mut queued, mut changed) = (Vec::new(), Vec::new());
        for one in reader.list_pending_actions().ok()? {
            match one.action {
                PimdirAction::Move { seq, to } => queued.push(Route { seq, from: one.collection, to: to.0 }),
                PimdirAction::SetFlags { seq, .. } => changed.push((seq, one.collection)),
                _ => {}
            }
        }
        Some(Self { reader, folders, ours, queued, changed })
    }

    /// The whole name of a folder, from its last part (« Archive ») or from
    /// what it is (« inbox »). Unknown, it is left for Himalaya to refuse.
    pub fn folder(&self, name: &str) -> String {
        let wanted = fold(name.trim());
        let last = |id: &str| fold(id.rsplit('/').next().unwrap_or(id));
        let role = match wanted.as_str() {
            "inbox" => Some(Role::Inbox),
            "sent" => Some(Role::Sent),
            "drafts" => Some(Role::Drafts),
            "trash" => Some(Role::Trash),
            "junk" | "spam" => Some(Role::Spam),
            "archive" => Some(Role::Archive),
            _ => None,
        };
        let find = |same: &dyn Fn(&Folder) -> bool| self.folders.iter().find(|folder| same(folder));
        let found = find(&|(id, _)| id == name)
            .or_else(|| role.and_then(|role| find(&|(_, known)| *known == Some(role))))
            .or_else(|| find(&|(id, _)| last(id) == wanted));
        found.map_or_else(|| name.to_owned(), |(id, _)| id.clone())
    }

    /// Where Himalaya still has a mail that is on its way to this folder.
    pub fn still(&self, folder: &str, id: &str) -> String {
        let one = self.ours.iter().find(|one| one.to == folder && one.seq.to_string() == id.trim());
        // Unless it arrived.
        let one = one.filter(|one| matches!(self.reader.get_item(&one.from, one.seq), Ok(Some(_))));
        one.map_or(folder, |one| &one.from).to_owned()
    }

    /// Whether Gmail takes a mail out of all its labels to put it there.
    fn is_apart(&self, folder: &str) -> bool {
        self.folders.iter().any(|(id, role)| id == folder && matches!(role, Some(Role::Trash | Role::Spam)))
    }

    /// Puts a mail that was found where it goes.
    pub fn place(&self, hit: &mut Value) {
        let Some(seq) = seq(hit) else { return };
        let named = hit["mailboxes"].as_array().into_iter().flatten();
        let mut folders: Vec<String> = named.filter_map(|one| Some(one.as_str()?.to_owned())).collect();
        let mut pending = self.changed.iter().any(|(one, folder)| *one == seq && folders.contains(folder));
        for (one, ours) in self.queued.iter().map(|one| (one, false)).chain(self.ours.iter().map(|one| (one, true))) {
            let Some(at) = folders.iter().position(|folder| one.seq == seq && *folder == one.from) else { continue };
            pending = true;
            folders.remove(at);
            if ours && self.is_apart(&one.to) {
                folders.clear();
            }
            if !folders.contains(&one.to) {
                folders.insert(0, one.to.clone());
            }
        }
        if !pending {
            return;
        }
        let known = |folder: &String| self.reader.get_item(self.still(folder, &seq.to_string()), seq).ok().flatten();
        if let Some(item) = folders.first().and_then(known) {
            hit["flags"] = flags(&item.flags);
        }
        (hit["mailboxes"], hit["pending"]) = (folders.into(), true.into());
    }

    /// Takes out of a list the mails that leave its folder, and adds to its
    /// first page those that come.
    pub fn list(&self, folder: &str, is_first: bool, answer: &mut Value) {
        let Some(envelopes) = answer["envelopes"].as_array_mut() else { return };
        let mut envelopes = std::mem::take(envelopes);
        let leaves = |seq: i64| {
            let mut ours = self.ours.iter().filter(|one| one.seq == seq && one.to != folder);
            ours.any(|one| one.from == folder || self.is_apart(&one.to) && self.has(&one.from, seq))
        };
        let before = envelopes.len();
        envelopes.retain(|mail| !seq(mail).is_some_and(leaves));
        let gone = before - envelopes.len();
        for mail in &mut envelopes {
            let Some(seq) = seq(mail) else { continue };
            let comes = self.queued.iter().any(|one| one.seq == seq && one.to == folder);
            if comes || self.changed.iter().any(|(one, place)| *one == seq && place == folder) {
                mail["pending"] = true.into();
            }
        }
        let mut come = 0;
        for one in self.ours.iter().filter(|one| is_first && one.to == folder) {
            // Himalaya has it there: it arrived.
            if envelopes.iter().any(|mail| seq(mail) == Some(one.seq)) || self.has(folder, one.seq) {
                continue;
            }
            let item = self.reader.get_item(&one.from, one.seq).ok().flatten();
            let Some(mut mail) = item.and_then(envelope) else { continue };
            mail["pending"] = true.into();
            envelopes.push(mail);
            come += 1;
        }
        if come > 0 {
            // All in UTC and of one shape: they sort as they are.
            envelopes.sort_by(|one, other| other["date"].as_str().cmp(&one["date"].as_str()));
        }
        if let Some(total) = answer["total"].as_u64() {
            answer["total"] = (total + come).saturating_sub(gone as u64).into();
        }
        answer["envelopes"] = envelopes.into();
    }

    fn has(&self, folder: &str, seq: i64) -> bool {
        matches!(self.reader.get_item(folder, seq), Ok(Some(_)))
    }
}
