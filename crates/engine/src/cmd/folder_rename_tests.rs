// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What goes up of folders renamed and moved here, and what is taken in of the answers.

use mailcraft_model::sync::{ListedFolder, SyncResult};
use serde_json::json;

use super::*;
use crate::Session;
use crate::cmd::account::{apply_sync, unpushed};

fn rig() -> (Session, Id, [Id; 3]) {
    let mut s = Session::at(Mailbox::with_local_account("", ""), 1_800_000_000, 0);
    let added = s.run("account.add", &json!({"email": "ada@mail.example", "incoming": {"host": "imap.mail.example"}})).unwrap();
    let account = added["id"].as_u64().unwrap();
    let mut make = |parent, name: &str, remote: &str| {
        let id = s.mailbox.add_folder(account, parent, name).unwrap();
        let f = s.mailbox.folder_mut(id).unwrap();
        (f.remote, f.theirs, f.uid_validity) = (remote.into(), Some(false), 7);
        id
    };
    let clients = make(None, "Clients", "Clients");
    let old = make(None, "Old", "Old");
    let deep = make(Some(old), "Deep", "Old.Deep");
    (s, account, [clients, old, deep])
}

fn done(asked: &RenameFolder, to: &str) -> FolderRenamed {
    FolderRenamed { asked: asked.clone(), from: asked.remote.clone(), to: to.into(), delimiter: Some('.') }
}

fn answer(account: Id) -> SyncResult {
    SyncResult { account, email: "ada@mail.example".into(), ..Default::default() }
}

#[test]
fn a_move_waits_goes_up_once_and_the_folders_follow() {
    let (mut s, account, [clients, old, deep]) = rig();
    assert_eq!(unpushed(&s, account), 0);
    s.run("folder.move", &json!({"id": old, "parent": clients})).unwrap();
    let asked = waiting(&s.mailbox, account);
    assert_eq!((asked.len(), unpushed(&s, account)), (1, 1));
    assert_eq!((asked[0].name.clone(), asked[0].place.clone().unwrap().above), (None, Some(clients)));
    s.mailbox.pending.push(Pending::Delete { account, from: "Old.Deep".into(), uid: 4, message_id: String::new(), seen: None });
    apply_sync(&mut s, SyncResult { renamed: vec![done(&asked[0], "Clients.Old")], ..answer(account) }).unwrap();
    let remote = |id| s.mailbox.folder(id).unwrap().remote.clone();
    assert_eq!((remote(old), remote(deep), remote(clients)), ("Clients.Old".into(), "Clients.Old.Deep".into(), "Clients".into()));
    assert_eq!(s.mailbox.pending[0].source().0, "Clients.Old.Deep");
    assert!(waiting(&s.mailbox, account).is_empty());
}

#[test]
fn a_change_made_meanwhile_still_waits_and_a_refusal_ends_it() {
    let (mut s, account, [clients, old, _]) = rig();
    s.run("folder.rename", &json!({"id": old, "name": "Older"})).unwrap();
    let asked = waiting(&s.mailbox, account);
    s.run("folder.rename", &json!({"id": old, "name": "Oldest"})).unwrap();
    s.run("folder.move", &json!({"id": old, "parent": clients})).unwrap();
    apply_sync(&mut s, SyncResult { renamed: vec![done(&asked[0], "Older")], ..answer(account) }).unwrap();
    let left = waiting(&s.mailbox, account);
    assert_eq!((left[0].remote.as_str(), left[0].name.as_deref()), ("Older", Some("Oldest")));
    assert!(left[0].place.is_some());
    apply_sync(&mut s, SyncResult { rename_refused: left, ..answer(account) }).unwrap();
    assert!(waiting(&s.mailbox, account).is_empty());
}

#[test]
fn a_listing_doesnt_undo_a_move_to_the_top_that_waits() {
    let (mut s, account, [_, old, deep]) = rig();
    s.run("folder.move", &json!({"id": deep, "parent": null})).unwrap();
    let listed = |remote: &str, parent: &str, name: &str| ListedFolder {
        remote: remote.into(),
        parent: parent.into(),
        name: name.into(),
        ..Default::default()
    };
    let listing = vec![listed("Clients", "", "Clients"), listed("Old", "", "Old"), listed("Old.Deep", "Old", "Deep")];
    apply_sync(&mut s, SyncResult { listed: listing.clone(), listed_all: true, ..answer(account) }).unwrap();
    let f = s.mailbox.folder(deep).unwrap();
    assert_eq!((f.parent, f.name.as_str()), (None, "Deep"), "nor gives it its old path for a name");
    // Refused, it goes back where the server has it.
    let asked = waiting(&s.mailbox, account);
    apply_sync(&mut s, SyncResult { rename_refused: asked, ..answer(account) }).unwrap();
    apply_sync(&mut s, SyncResult { listed: listing, listed_all: true, ..answer(account) }).unwrap();
    assert_eq!(s.mailbox.folder(deep).unwrap().parent, Some(old));
}

#[test]
fn an_undo_goes_up_too_and_a_deleted_folder_does_not() {
    let (mut s, account, [clients, old, _]) = rig();
    s.run("folder.move", &json!({"id": old, "parent": clients})).unwrap();
    let asked = waiting(&s.mailbox, account);
    apply_sync(&mut s, SyncResult { renamed: vec![done(&asked[0], "Clients.Old")], ..answer(account) }).unwrap();
    s.run("edit.undo", &json!({})).unwrap();
    let back = waiting(&s.mailbox, account);
    assert_eq!((s.mailbox.folder(old).unwrap().parent, back[0].remote.as_str()), (None, "Clients.Old"));
    assert_eq!(back[0].place, Some(FolderPlace::default()));
    s.run("folder.delete", &json!({"id": old})).unwrap();
    assert!(waiting(&s.mailbox, account).is_empty());
}
