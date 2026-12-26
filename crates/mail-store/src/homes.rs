//! Where each account is on this computer. The first one is in the data folder
//! itself, where it was when there could be a single one; the others are each
//! in a folder of `comptes`, named after their number.
use crate::{
    Account, Home, Tools,
    account::{FILE, NAME},
    tools::quoted,
};
use mail_data::Error;
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread::sleep,
    time::{Duration, Instant},
};

const FOLDER: &str = "comptes";
/// What Himalaya reads for all the accounts at once, each named after its
/// address: agents use it while the window is closed.
const AGENTS: &str = "himalaya-comptes.toml";

/// How long a folder is given to be free of the other programs.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct Homes {
    pub data: PathBuf,
    pub tools: Tools,
}

impl Homes {
    fn home(&self, number: u32) -> Home {
        let data = match number {
            1 => self.data.clone(),
            _ => self.data.join(FOLDER).join(number.to_string()),
        };
        Home { data, tools: self.tools.clone(), number }
    }

    /// The accounts of an earlier start, in the order of their numbers.
    pub fn saved(&self) -> Vec<(Home, Account)> {
        let others = fs::read_dir(self.data.join(FOLDER)).into_iter().flatten().flatten();
        let mut numbers: Vec<u32> = others.filter_map(|one| one.file_name().to_str()?.parse().ok()).collect();
        numbers.retain(|number| *number > 1);
        numbers.push(1);
        numbers.sort_unstable();
        let homes = numbers.into_iter().map(|number| self.home(number));
        homes.filter_map(|home| Account::saved(&home).map(|account| (home, account))).collect()
    }

    /// Where a new account goes.
    pub fn free(&self) -> Home {
        let mut homes = (1..).map(|number| self.home(number));
        homes.find(|home| !home.data.join(FILE).exists()).expect("numbers have no end")
    }

    /// Whether an account is there, even one that does not open.
    pub fn any(data: &Path) -> bool {
        let others = fs::read_dir(data.join(FOLDER)).into_iter().flatten().flatten();
        data.join(FILE).exists() || others.into_iter().any(|one| one.path().join(FILE).exists())
    }

    /// Takes everything off this computer: the accesses first, then the folder
    /// of the app with all it holds. Nothing changes on the servers. The
    /// stores must be forgotten before: Windows keeps what is open.
    pub fn erase(&self) -> Result<(), Error> {
        crate::vault::erase_all()?;
        Ok(erase_folder(&self.data)?)
    }

    /// What Himalaya reads for the agents.
    pub fn agents_config(&self) -> PathBuf {
        self.data.join(AGENTS)
    }

    /// Tells agents of the accounts there are now. It names no secret.
    pub fn write_agents(&self) -> Result<(), Error> {
        let mut text = String::new();
        for (at, (home, account)) in self.saved().into_iter().enumerate() {
            let address = quoted(&account.address);
            text += &format!(
                "[accounts.{address}]\ndefault = {}\nemail = {address}\npimdir.root = {}\npimdir.account = \"{NAME}\"\n\n",
                at == 0,
                quoted(home.store().to_string_lossy()),
            );
        }
        Ok(fs::write(self.agents_config(), text)?)
    }
}

/// An antivirus, or an agent that was reading, may hold a file for a moment.
pub fn erase_folder(folder: &Path) -> io::Result<()> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        match fs::remove_dir_all(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) if Instant::now() < deadline => sleep(Duration::from_millis(250)),
            outcome => return outcome,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_account_stays_where_it_was_and_others_have_their_folder() {
        let data = std::env::temp_dir().join(format!("mail-comptes-{}", std::process::id()));
        let none = PathBuf::new;
        let tools = Tools {
            neverest: none(),
            himalaya: none(),
            ortie: none(),
            carillon: none(),
            microsoft: none(),
            vault: Vec::new(),
        };
        let homes = Homes { data: data.clone(), tools };
        let account = |address: &str| format!(r#"{{"address":"{address}","access":"outlook"}}"#);
        let add = |address: &str| {
            let home = homes.free();
            fs::create_dir_all(&home.data).unwrap();
            fs::write(home.data.join(FILE), account(address)).unwrap();
            (home.number, home.secret(), home.data)
        };
        assert_eq!(add("a@x.example"), (1, "compte-1".into(), data.clone()));
        assert_eq!(add("b@x.example"), (2, "compte-2".into(), data.join("comptes/2")));
        assert_eq!(add("c@x.example").0, 3);
        fs::remove_file(data.join(FILE)).unwrap();
        let saved = || homes.saved().into_iter().map(|(home, one)| (home.number, one.address)).collect::<Vec<_>>();
        assert_eq!(saved(), [(2, "b@x.example".to_owned()), (3, "c@x.example".to_owned())]);
        homes.write_agents().unwrap();
        let agents = fs::read_to_string(data.join(AGENTS)).unwrap();
        assert!(agents.starts_with("[accounts.\"b@x.example\"]\ndefault = true\n"), "{agents}");
        assert!(Homes::any(&data));
        assert_eq!(add("d@x.example").0, 1);
        erase_folder(&data).unwrap();
        assert!(!data.exists() && !Homes::any(&data));
        erase_folder(&data).unwrap();
    }
}
