//! Go To on GNOME (docs/palette.md; DESIGN.md, "Go To"): what it learned, the members it has seen, and its window.
//!
//! What it learns is kept per device in the app's data folder (`vox_core::palette::STORE_FILE`), written a few seconds
//! after a change and when the app quits, never on a timer of its own.

use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;
use std::time::{Duration, SystemTime};
use gtk::glib;
use vox_core::palette::quickpick::{FileStore, Store};
use vox_core::palette::sources::Members;
use vox_core::talk_api::participants::Participant;

/// How long after a change what was learned is written: picks come in bursts, a file write per pick is not needed.
const SAVE_AFTER: Duration = Duration::from_secs(3);

pub struct Palette {
    learned: RefCell<FileStore>,
    members: RefCell<Members>,
    save_pending: Cell<bool>,
}

impl Palette {
    pub fn new(path: std::path::PathBuf) -> Rc<Self> {
        Rc::new(Palette { learned: RefCell::new(FileStore::open(path)), members: RefCell::new(Members::default()), save_pending: Cell::new(false) })
    }

    /// What was learned, to rank by.
    pub fn learned(&self) -> Ref<'_, Store> {
        Ref::map(self.learned.borrow(), FileStore::store)
    }

    /// A conversation's participants as just fetched: its members, for two names finding it.
    pub fn remember_members(&self, token: &str, participants: &[Participant], own_user: &str) {
        self.members.borrow_mut().remember(token, participants, own_user);
    }

    /// `id` was used: a place opened from anywhere, a command run.
    pub fn used(self: &Rc<Self>, id: &str) {
        self.change(|store| store.used(id, SystemTime::now()));
    }

    /// An account signed out: its places go, the rest of what was learned stays.
    pub fn forget_account(self: &Rc<Self>, account: &str) {
        self.members.borrow_mut().clear();
        self.change(|store| store.retain(|id| !vox_core::palette::belongs_to(id, account)));
        self.save_now();
    }

    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Store)) {
        self.learned.borrow_mut().change(change);
        if self.save_pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(SAVE_AFTER, move || {
            if let Some(this) = weak.upgrade() {
                this.save_now();
            }
        });
    }

    /// Writes what changed now (quitting, Forget).
    pub fn save_now(&self) {
        self.save_pending.set(false);
        if let Err(error) = self.learned.borrow_mut().save() {
            eprintln!("vox-nubis: what Go To learned could not be written: {error}");
        }
    }
}
