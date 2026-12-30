// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Folders renamed and moved here, on a server played by the test.

use mailcraft_model::sync::{FolderPlace, FolderRenamed, RenameFolder, SyncRequest, SyncResult};

use crate::fake::{FakeImap, FakeMailbox};
use crate::tests::{pushing, sent, synced_folders, two_way};

fn id_of(request: &SyncRequest, remote: &str) -> u64 {
    request.folders.iter().find(|f| f.remote == remote).unwrap().id
}

fn moving(folder: u64, remote: &str, above: Option<u64>, make: Vec<(u64, String)>) -> RenameFolder {
    RenameFolder { folder, remote: remote.into(), place: Some(FolderPlace { above, make }), ..Default::default() }
}

fn names(imap: &FakeImap) -> Vec<String> {
    let mut names: Vec<String> = imap.world().mailboxes.iter().map(|m| m.raw.clone()).collect();
    names.sort();
    names
}

fn mailbox(imap: &FakeImap, raw: &str, uid_validity: u32) {
    let made = FakeMailbox { raw: raw.into(), flags: String::new(), uid_validity, messages: Vec::new(), refuse_open: false, next_uid: 0 };
    imap.world().mailboxes.push(made);
}

/// The server with `Clients` and `Old` (`Old/Deep` in it) beside what it has, and a request that
/// has read them all.
fn rig() -> (FakeImap, SyncRequest) {
    let imap = two_way(true, true);
    for (raw, life) in [("Clients", 71), ("Old", 72), ("Old/Deep", 73)] {
        mailbox(&imap, raw, life);
    }
    let folders = synced_folders(&imap);
    let mut request = pushing(&imap, &folders, Vec::new());
    for (n, f) in request.folders.iter_mut().enumerate() {
        f.id = 1000 + n as u64;
    }
    (imap, request)
}

fn went(result: &SyncResult) -> Vec<(&str, &str)> {
    result.renamed.iter().map(|r: &FolderRenamed| (r.from.as_str(), r.to.as_str())).collect()
}

#[test]
fn a_folder_goes_into_another_with_what_is_in_it() {
    let (imap, mut request) = rig();
    let (old, clients) = (id_of(&request, "Old"), id_of(&request, "Clients"));
    request.renames = vec![moving(old, "Old", Some(clients), vec![])];
    let result = crate::sync(&request);
    assert_eq!(result.errors, Vec::<String>::new());
    assert_eq!(went(&result), [("Old", "Clients/Old")]);
    let now = names(&imap);
    assert!(now.contains(&"Clients/Old/Deep".to_string()) && !now.iter().any(|n| n.starts_with("Old")), "{now:?}");
    let subscribed = imap.world().subscribed.clone();
    assert!(subscribed.contains(&"Clients/Old".to_string()) && subscribed.contains(&"Clients/Old/Deep".to_string()));
    // No mail was removed or moved for it.
    assert_eq!((sent(&imap, "DELETE"), sent(&imap, "EXPUNGE"), sent(&imap, "UID MOVE")), (0, 0, 0));
}

#[test]
fn a_folder_made_here_is_made_there_first_and_names_are_the_servers() {
    let (imap, mut request) = rig();
    let old = id_of(&request, "Old");
    let mut op = moving(old, "Old", None, vec![(5000, "Été / 2026".into())]);
    op.name = Some("Reçus".into());
    request.renames = vec![op];
    request.push_only = true;
    let result = crate::sync(&request);
    assert_eq!(result.errors, Vec::<String>::new());
    assert_eq!(went(&result), [("Old", "Été _ 2026/Reçus")]);
    assert_eq!((result.created[0].folder, result.created[0].remote.as_str()), (5000, "Été _ 2026"));
    assert!(names(&imap).contains(&"&AMk-t&AOk- _ 2026/Re&AOc-us/Deep".to_string()), "{:?}", names(&imap));
}

#[test]
fn a_taken_name_is_left_alone_unless_the_run_frees_it() {
    let (imap, mut request) = rig();
    let (old, clients) = (id_of(&request, "Old"), id_of(&request, "Clients"));
    let named = |folder, remote: &str, name: &str| RenameFolder { folder, remote: remote.into(), name: Some(name.into()), ..Default::default() };
    request.renames = vec![named(old, "Old", "Clients")];
    let before = names(&imap);
    let result = crate::sync(&request);
    assert_eq!((result.renamed.len(), result.rename_refused.len(), result.errors.len()), (0, 1, 1), "{:?}", result.errors);
    assert_eq!((names(&imap), sent(&imap, "RENAME")), (before, 0));
    // Freed by the one after it.
    request.renames.push(named(clients, "Clients", "People"));
    let result = crate::sync(&request);
    assert_eq!(result.errors, Vec::<String>::new());
    assert_eq!(went(&result), [("Clients", "People"), ("Old", "Clients")]);
}

#[test]
fn what_the_server_refuses_is_said_and_what_it_cant_do_now_waits() {
    let (imap, mut request) = rig();
    let (old, clients) = (id_of(&request, "Old"), id_of(&request, "Clients"));
    request.renames = vec![moving(old, "Old", Some(clients), vec![])];
    imap.world().refuse = vec!["RENAME".into()];
    let result = crate::sync(&request);
    assert_eq!((result.renamed.len(), result.rename_refused.len(), result.errors.len()), (0, 1, 1));
    // The Inbox is never renamed, whatever is asked: that would empty it.
    let inbox = id_of(&request, "INBOX");
    request.renames = vec![moving(inbox, "INBOX", Some(clients), vec![])];
    let before = sent(&imap, "RENAME");
    let result = crate::sync(&request);
    assert_eq!((result.renamed.len(), result.rename_refused.len(), sent(&imap, "RENAME")), (0, 1, before));
}

#[test]
fn an_answer_that_was_lost_is_found_by_the_next_run() {
    let (imap, mut request) = rig();
    let (old, clients) = (id_of(&request, "Old"), id_of(&request, "Clients"));
    request.renames = vec![moving(old, "Old", Some(clients), vec![])];
    // The server did it, and this computer never heard.
    assert_eq!(crate::sync(&request).renamed.len(), 1);
    let asked = sent(&imap, "RENAME");
    let result = crate::sync(&request);
    assert_eq!(went(&result), [("Old", "Clients/Old")]);
    assert_eq!((result.listed.len(), sent(&imap, "RENAME")), (0, asked), "told before a listing can make a second folder of it");
    // Another mailbox of that name, made since, isn't taken for it.
    imap.world().mailboxes.iter_mut().find(|m| m.raw == "Clients/Old").unwrap().uid_validity = 999;
    let result = crate::sync(&request);
    assert_eq!((result.renamed.len(), result.errors.len()), (0, 1), "{:?}", result.errors);
}
