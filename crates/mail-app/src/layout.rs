//! What the sidebar shows unfolded, kept from one start to the next.
use mail_data::{Place, Role};
use std::{fs, path::PathBuf};
use zgx::reactive::{Runtime, Signal};

/// The places under « Plus ». Once opened they are also among the recent ones.
pub const MORE: [Place; 3] = [Place::Folder(Role::Archive), Place::Starred, Place::Folder(Role::Spam)];

const NAMES: [(Place, &str); 8] = [
    (Place::Folder(Role::Inbox), "reception"),
    (Place::Folder(Role::Trash), "corbeille"),
    (Place::Folder(Role::Sent), "envoyes"),
    (Place::Folder(Role::Drafts), "brouillons"),
    (Place::Blocked, "bloque"),
    (Place::Folder(Role::Archive), "archives"),
    (Place::Starred, "suivis"),
    (Place::Folder(Role::Spam), "spam"),
];

pub struct Layout {
    /// None for the fake mailboxes, which leave nothing behind.
    file: Option<PathBuf>,
    /// The places that show their accounts.
    pub unfolded: Signal<Vec<Place>>,
    pub more: Signal<bool>,
    pub recents: Signal<Vec<Place>>,
}

/// One line a list: its name, then those of its places.
fn read(text: &str, list: &str) -> Vec<Place> {
    let line = text.lines().find_map(|line| line.strip_prefix(list)?.strip_prefix(" :"));
    let place = |word: &str| NAMES.iter().find(|(_, name)| *name == word).map(|(place, _)| *place);
    line.unwrap_or_default().split_whitespace().filter_map(place).collect()
}

fn write(list: &str, places: &[Place]) -> String {
    let names = NAMES.iter().filter(|(place, _)| places.contains(place)).map(|(_, name)| format!(" {name}"));
    format!("{list} :{}\n", names.collect::<String>())
}

impl Layout {
    pub fn open(file: Option<PathBuf>, r: &Runtime) -> Self {
        let spam = Place::Folder(Role::Spam);
        let (unfolded, recents) = match file.as_ref().and_then(|file| fs::read_to_string(file).ok()) {
            Some(text) => (read(&text, "deplies"), read(&text, "recents")),
            None => (vec![Place::Folder(Role::Inbox), spam], vec![spam]),
        };
        Self { file, unfolded: r.signal(unfolded), more: r.signal(false), recents: r.signal(recents) }
    }

    /// Losing it costs a click: a failure is not told.
    fn keep(&self) {
        if let Some(file) = &self.file {
            let text = self.unfolded.with_untracked(|all| write("deplies", all))
                + &self.recents.with_untracked(|all| write("recents", all));
            let _ = fs::write(file, text);
        }
    }

    pub fn fold_or_unfold(&self, place: Place) {
        self.unfolded.update(|all| match all.iter().position(|one| *one == place) {
            Some(at) => drop(all.remove(at)),
            None => all.push(place),
        });
        self.keep();
    }

    /// Notes that a place was opened.
    pub fn visit(&self, place: Place) {
        if MORE.contains(&place) && !self.recents.with_untracked(|all| all.contains(&place)) {
            self.recents.update(|all| all.push(place));
            self.keep();
        }
    }

    pub fn clear_recents(&self) {
        self.recents.set(Vec::new());
        self.keep();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_unfolded_is_found_again() {
        let file = std::env::temp_dir().join(format!("mail-barre-{}.txt", std::process::id()));
        let _ = fs::remove_file(&file);
        let (inbox, spam) = (Place::Folder(Role::Inbox), Place::Folder(Role::Spam));
        let r = Runtime::new();
        let open = || Layout::open(Some(file.clone()), &r);
        let first = open();
        assert_eq!(first.unfolded.with_untracked(Vec::clone), [inbox, spam]);
        first.fold_or_unfold(inbox);
        first.clear_recents();
        first.visit(Place::Starred);
        first.visit(Place::Starred);
        first.visit(inbox);
        let again = open();
        assert_eq!(again.unfolded.with_untracked(Vec::clone), [spam]);
        assert_eq!(again.recents.with_untracked(Vec::clone), [Place::Starred]);
        again.clear_recents();
        assert!(open().recents.with_untracked(Vec::is_empty));
        fs::remove_file(file).unwrap();
    }
}
