// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Folders of an IMAP account the owner renamed or moved here, for the server to hear of
//! ([`mailcraft_model::sync::RenameFolder`]): what waits, and what came of it.
//!
//! Only what the owner does goes up: a folder that a listing puts in its place is where the
//! server has it. A folder put in Deleted Items or Junk stays where it is on the server, as a
//! deleted one always did: some servers empty those by themselves.

use std::collections::{HashMap, HashSet};

use mailcraft_model::sync::{FolderPlace, FolderRenamed, RenameFolder};
use mailcraft_model::{AccountKind, Folder, FolderKind, Id, MAX_FOLDER_DEPTH, Mailbox, Pending};

/// A folder's name and place before a command.
pub(super) struct Was(Option<(String, Option<Id>)>);

impl Was {
    pub(super) fn of(mb: &Mailbox, id: Id) -> Was {
        Was(mb.folder(id).map(|f| (f.name.clone(), f.parent)))
    }

    /// Mark what changed since, for the server.
    pub(super) fn note(self, mb: &mut Mailbox, id: Id) {
        let imap = mb.folder(id).and_then(|f| mb.account(f.account)).is_some_and(|a| a.kind == AccountKind::Imap);
        let (Some((name, parent)), Ok(f)) = (self.0, mb.folder_mut(id)) else { return };
        if imap && goes_up(f) {
            f.to_rename |= f.name != name;
            f.to_move |= f.parent != parent;
        }
    }
}

/// An ordinary mailbox of the account's own.
fn goes_up(f: &Folder) -> bool {
    f.kind == FolderKind::Custom && !f.remote.is_empty() && !f.holds_only && f.theirs != Some(true)
}

/// What waits in `account`, parents before what is in them.
pub(super) fn waiting(mb: &Mailbox, account: Id) -> Vec<RenameFolder> {
    // (Looked at for every change made: nothing is built while nothing waits.)
    if !mb.folders.iter().any(|f| f.account == account && (f.to_rename || f.to_move))
        || mb.account(account).is_none_or(|a| a.kind != AccountKind::Imap)
    {
        return Vec::new();
    }
    let folders: HashMap<Id, &Folder> = mb.folders.iter().filter(|f| f.account == account).map(|f| (f.id, f)).collect();
    let mut out: Vec<(usize, RenameFolder)> = Vec::new();
    'folders: for f in folders.values().filter(|f| (f.to_rename || f.to_move) && goes_up(f) && !f.unlisted) {
        let mut place = FolderPlace::default();
        let (mut at, mut depth) = (f.parent, 0usize);
        while let Some(up) = at.and_then(|id| folders.get(&id)) {
            depth += 1;
            if depth > MAX_FOLDER_DEPTH || matches!(up.kind, FolderKind::Deleted | FolderKind::Junk | FolderKind::Outbox) {
                continue 'folders;
            }
            if place.above.is_none() {
                if up.remote.is_empty() {
                    place.make.push((up.id, up.name.clone()));
                } else {
                    place.above = Some(up.id);
                }
            }
            at = up.parent;
        }
        place.make.reverse();
        let name = f.to_rename.then(|| f.name.clone());
        out.push((depth, RenameFolder { folder: f.id, remote: f.remote.clone(), name, place: f.to_move.then_some(place), parent: f.parent }));
    }
    out.sort_by_key(|(depth, op)| (*depth, op.folder));
    out.into_iter().map(|(_, op)| op).collect()
}

/// Take in what the server renamed and refused: the folders follow their mailboxes by the names
/// these have now, and so does what still waits to leave them.
pub(super) fn finished(mb: &mut Mailbox, account: Id, renamed: &[FolderRenamed], refused: &[RenameFolder]) {
    for done in renamed {
        let ours = mb.folder(done.asked.folder).is_some_and(|f| f.account == account && f.remote == done.from);
        // (A path two folders here would follow is neither's to take.)
        let taken: HashSet<&str> =
            mb.folders.iter().filter(|f| f.account == account && f.id != done.asked.folder).map(|f| f.remote.as_str()).collect();
        if !ours || done.to.is_empty() || taken.contains(done.to.as_str()) {
            continue;
        }
        for f in mb.folders.iter_mut().filter(|f| f.account == account) {
            if let Some(name) = done.renames(&f.remote) {
                f.remote = name;
                (f.unlisted, f.unlisted_runs) = (false, 0);
            }
        }
        for p in mb.pending.iter_mut().filter(|p| p.account() == account) {
            let (Pending::Move { from, .. } | Pending::Delete { from, .. }) = p;
            if let Some(name) = done.renames(from) {
                *from = name;
            }
        }
    }
    // What the owner changed again meanwhile still waits.
    for asked in renamed.iter().map(|r| &r.asked).chain(refused) {
        if let Ok(f) = mb.folder_mut(asked.folder)
            && f.account == account
        {
            f.to_rename &= asked.name.as_ref() != Some(&f.name);
            f.to_move &= asked.place.is_none() || asked.parent != f.parent;
        }
    }
}

#[cfg(test)]
#[path = "folder_rename_tests.rs"]
mod folder_rename_tests;
