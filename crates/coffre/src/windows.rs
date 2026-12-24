//! The Windows Credential Manager, for this user on this computer.
use crate::{Error, Result, Store};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_NOT_FOUND, FILETIME, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree, CredReadW,
        CredWriteW,
    },
    System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Call right after the function that failed.
fn last_error() -> u32 {
    // SAFETY: no requirement.
    unsafe { GetLastError() }
}

/// Keeps the other `coffre` processes of this session out until dropped: two
/// programs may refresh the same token at once.
pub struct Lock(HANDLE);

impl Lock {
    pub fn take() -> Result<Self> {
        let name = wide("Local\\mail-native-coffre");
        // SAFETY: a NUL-terminated name, and default security.
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(Error::System("verrou", last_error()));
        }
        // SAFETY: a handle just created, closed here or by `drop`.
        match unsafe { WaitForSingleObject(handle, 10_000) } {
            // Abandoned: its owner died. The head entry is still whole.
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            state => {
                let code = if state == WAIT_TIMEOUT { state } else { last_error() };
                // SAFETY: as above.
                unsafe { CloseHandle(handle) };
                Err(Error::System("verrou", code))
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: held by this thread since `take`.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

pub struct SystemStore {
    prefix: String,
}

impl SystemStore {
    /// `application` keeps this program's secrets apart from others'.
    pub fn new(application: &str) -> Self {
        Self { prefix: format!("{application}/") }
    }

    fn target(&self, name: &str) -> Vec<u16> {
        wide(&format!("{}{name}", self.prefix))
    }
}

impl Store for SystemStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let target = self.target(name);
        let mut found: *mut CREDENTIALW = null_mut();
        // SAFETY: a NUL-terminated name and an out-pointer to a local.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
            return match last_error() {
                ERROR_NOT_FOUND => Ok(None),
                code => Err(Error::System("lecture", code)),
            };
        }
        // SAFETY: on success `found` is a credential whose blob has the size it
        // says; it is copied before the one call that frees it.
        unsafe {
            let credential = &*found;
            let value = if credential.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize).to_vec()
            };
            CredFree(found.cast());
            Ok(Some(value))
        }
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<()> {
        let mut target = self.target(name);
        let mut value = value.to_vec();
        let mut user = wide("mail-native");
        let credential = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: null_mut(),
            LastWritten: FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
            CredentialBlobSize: value.len() as u32,
            CredentialBlob: value.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: null_mut(),
            TargetAlias: null_mut(),
            UserName: user.as_mut_ptr(),
        };
        // SAFETY: every pointer is to a local that outlives the call, the
        // strings end in NUL and the blob has the size given.
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            return Err(Error::System("écriture", last_error()));
        }
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<()> {
        let target = self.target(name);
        // SAFETY: a NUL-terminated name.
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let code = last_error();
            if code != ERROR_NOT_FOUND {
                return Err(Error::System("suppression", code));
            }
        }
        Ok(())
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>> {
        let filter = self.target(&format!("{prefix}*"));
        let mut count = 0;
        let mut found: *mut *mut CREDENTIALW = null_mut();
        // SAFETY: a NUL-terminated filter and out-pointers to locals.
        if unsafe { CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut found) } == 0 {
            return match last_error() {
                ERROR_NOT_FOUND => Ok(Vec::new()),
                code => Err(Error::System("liste", code)),
            };
        }
        // SAFETY: on success `found` holds `count` credentials whose names end
        // in NUL; they are copied before the one call that frees them all. Wine
        // does not align the credentials, hence `read_unaligned`.
        let names = unsafe {
            let names = std::slice::from_raw_parts(found, count as usize)
                .iter()
                .map(|credential| {
                    let start = (&raw const (**credential).TargetName).read_unaligned();
                    let units = (0..).map(|i| start.add(i).read_unaligned()).take_while(|&unit| unit != 0);
                    String::from_utf16_lossy(&units.collect::<Vec<_>>())
                })
                .collect::<Vec<_>>();
            CredFree(found.cast());
            names
        };
        Ok(names.iter().filter_map(|name| name.strip_prefix(&self.prefix)).map(String::from).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_vault_keeps_a_long_secret() {
        let store = SystemStore::new(&format!("mail-native-test-{}", std::process::id()));
        let _lock = Lock::take().unwrap();
        for size in [9000, 10, 2560] {
            let secret = vec![0xE9; size];
            crate::write(&store, "essai", &secret).unwrap();
            assert_eq!(crate::read(&store, "essai").unwrap(), Some(secret));
        }
        assert_eq!(store.list("").unwrap().len(), 2);
        crate::erase(&store, "essai").unwrap();
        assert_eq!(crate::read(&store, "essai").unwrap(), None);
        assert!(store.list("").unwrap().is_empty());
    }
}
