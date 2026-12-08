use crate::{backend::Failure, session};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, Generate, KeyInit},
};
use gtk::glib;
use matrix_sdk::ruma::OwnedEventId;
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::PathBuf,
    rc::Rc,
};
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub tabs: Vec<String>,
    pub active: Option<String>,
    pub activity: BTreeMap<matrix_sdk::ruma::OwnedRoomId, u64>,
    pub selected_at: i64,
    pub drafts: BTreeMap<String, String>,
    pub anchors: BTreeMap<String, OwnedEventId>,
    pub thread_drafts: BTreeMap<String, BTreeMap<OwnedEventId, String>>,
    pub thread: Option<(String, OwnedEventId)>,
}
pub struct File {
    path: PathBuf,
    cipher: XChaCha20Poly1305,
}
impl File {
    pub fn load(id: uuid::Uuid) -> Result<(Self, Saved), Failure> {
        use sha2::{Digest, Sha256};
        let (dir, secret) = session::workspace_secret(id)?;
        let key = Sha256::new()
            .chain_update(b"matrix-native workspace v1\0")
            .chain_update(secret.as_bytes())
            .finalize();
        let file = Self {
            path: dir.join("workspace.v1"),
            cipher: XChaCha20Poly1305::new_from_slice(&key)?,
        };
        let saved = match std::fs::read(&file.path) {
            Ok(bytes) => {
                let (n, data) = bytes
                    .split_at_checked(24)
                    .ok_or("Incomplete saved workspace")?;
                let clear = file
                    .cipher
                    .decrypt(&XNonce::try_from(n)?, data)
                    .map_err(|_| "Could not decrypt saved workspace")?;
                serde_json::from_slice(&clear)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(e.into()),
        };
        Ok((file, saved))
    }
    fn save(&self, s: &Saved) -> Result<(), Failure> {
        let nonce = XNonce::generate();
        let mut bytes = nonce.to_vec();
        bytes.extend(
            self.cipher
                .encrypt(&nonce, serde_json::to_vec(s)?.as_ref())
                .map_err(|_| "Could not encrypt workspace")?,
        );
        glib::file_set_contents(&self.path, &bytes)?;
        Ok(())
    }
}
type AccountFiles = BTreeMap<String, (File, Saved, bool)>;
#[derive(Default, Clone)]
pub struct Workspace {
    accounts: Rc<RefCell<AccountFiles>>,
    pending: Rc<Cell<bool>>,
}
impl Workspace {
    pub fn insert(&self, name: String, file: File, saved: Saved) {
        self.accounts
            .borrow_mut()
            .insert(name, (file, saved, false));
    }
    pub fn forget(&self, name: &str) {
        self.accounts.borrow_mut().remove(name);
    }
    pub fn get<T>(&self, name: &str, f: impl FnOnce(&Saved) -> T) -> Option<T> {
        self.accounts.borrow().get(name).map(|(_, s, _)| f(s))
    }
    pub fn change(&self, name: &str, f: impl FnOnce(&mut Saved)) {
        let mut a = self.accounts.borrow_mut();
        let Some((_, s, dirty)) = a.get_mut(name) else {
            return;
        };
        f(s);
        *dirty = true;
        if !self.pending.replace(true) {
            let this = self.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
                this.pending.set(false);
                this.flush()
            });
        }
    }
    pub fn flush(&self) {
        for (file, s, dirty) in self.accounts.borrow_mut().values_mut() {
            if *dirty {
                match file.save(s) {
                    Ok(()) => *dirty = false,
                    Err(e) => glib::g_warning!("matrix-native", "Cannot save workspace: {e}"),
                }
            }
        }
    }
}
