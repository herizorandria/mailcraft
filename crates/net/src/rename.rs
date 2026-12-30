// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Folders renamed or moved here, on the IMAP server ([`SyncRequest::renames`]): one RENAME each,
//! which takes what is under the mailbox along (RFC 3501, 6.3.5).
//!
//! It is the last thing a run does, so that nothing else of it speaks of a mailbox by a name it
//! no longer has. No mail is touched: a name that is taken is left alone, so are the Inbox and
//! any mailbox with a standard job, and nothing is ever deleted. A run whose answer was lost
//! after the server had renamed is found out by the next one, from its listing, before that
//! listing gives the mailbox a second folder here ([`lost_answers`]).

use std::collections::HashMap;

use mailcraft_i18n::{Text, said};
use mailcraft_model::Id;
use mailcraft_model::sync::{Created, FolderRenamed, RenameFolder, SyncResult, SyncStage, SyncStep};
use mailcraft_proto::ProtoError;
use mailcraft_proto::imap::{Imap, Mailbox, decode_utf7, encode_utf7};

use crate::push::for_now;
use crate::sync::{Run, because, shown};
use crate::transport::Stream;
use crate::{NetError, kinds};

/// Most folders renamed in one run; the rest wait for the next.
const MAX_RENAMES: usize = 500;
/// Most levels made above one folder.
const MAX_LEVELS: usize = 32;

/// The server's mailboxes as they are now, and the one each folder here follows.
struct Tree {
    mailboxes: Vec<Mailbox>,
    follows: HashMap<Id, String>,
    prefix: String,
    delimiter: Option<char>,
}

/// Where a folder goes: the levels to make first, and its new name as the server writes it.
struct Target {
    make: Vec<(Id, String)>,
    raw: String,
}

enum Done {
    /// The server did it, or had it so.
    Yes,
    /// The name is taken, for now at least: another rename of the run may free it.
    Taken(Text),
    /// It can't be; it isn't asked for again.
    Refused(Text),
    /// Not this time.
    Later(Text),
}

impl Tree {
    fn of(run: &Run<'_>, mailboxes: &[Mailbox], personal: Option<(&str, Option<char>)>) -> Tree {
        let inbox = mailboxes.iter().find(|m| kinds::is_inbox(m)).and_then(|m| m.delimiter);
        Tree {
            mailboxes: mailboxes.to_vec(),
            follows: run.request.folders.iter().filter(|f| !f.remote.is_empty()).map(|f| (f.id, f.remote.clone())).collect(),
            prefix: personal.map(|p| p.0.to_string()).unwrap_or_default(),
            delimiter: personal.and_then(|p| p.1).or(inbox).or_else(|| mailboxes.iter().find_map(|m| m.delimiter)),
        }
    }

    fn named(&self, remote: &str) -> Option<&Mailbox> {
        self.mailboxes.iter().find(|m| kinds::remote_name(m) == remote)
    }

    fn at(&self, raw: &str) -> Option<&Mailbox> {
        self.mailboxes.iter().find(|m| m.raw == raw || (kinds::is_inbox(m) && raw.eq_ignore_ascii_case("INBOX")))
    }

    /// Where `op` puts the mailbox written `raw` now; `None` when no name can be made of it.
    fn target(&self, op: &RenameFolder, raw: &str) -> Option<Target> {
        let delimiter = self.named(&op.remote).and_then(|m| m.delimiter).or(self.delimiter);
        let (above, last) = match delimiter.and_then(|d| raw.rsplit_once(d)) {
            Some((above, last)) => (above.to_string(), last.to_string()),
            None => (String::new(), raw.to_string()),
        };
        let level = |name: &str| {
            // A name can't hold the character that parts the levels.
            let name: String = name.chars().filter(|c| !c.is_control()).map(|c| if Some(c) == delimiter { '_' } else { c }).collect();
            Some(encode_utf7(name.trim())).filter(|n| !n.is_empty())
        };
        let below = |above: &str, last: &str| match delimiter {
            _ if above.is_empty() => Some(last.to_string()),
            Some(d) if above.ends_with(d) => Some(format!("{above}{last}")),
            Some(d) => Some(format!("{above}{d}{last}")),
            None => None,
        };
        let mut make = Vec::new();
        let above = match &op.place {
            None => above,
            Some(place) => {
                let mut at = match place.above {
                    None => self.prefix.clone(),
                    Some(id) => self.named(self.follows.get(&id)?)?.raw.clone(),
                };
                if place.make.len() > MAX_LEVELS {
                    return None;
                }
                for (id, name) in &place.make {
                    at = below(&at, &level(name)?)?;
                    // (Made for a folder before this one in the run.)
                    if self.follows.get(id).is_none_or(|r| *r != decode_utf7(&at)) {
                        make.push((*id, at.clone()));
                    }
                }
                at
            }
        };
        let last = match &op.name {
            Some(name) => level(name)?,
            None => last,
        };
        Some(Target { make, raw: below(&above, &last)? })
    }

    /// Take note that the mailbox written `old` is `new` now, with all under it. The change as
    /// the mailbox here takes it in.
    fn renamed(&mut self, asked: &RenameFolder, old: &str, new: &str) -> FolderRenamed {
        let delimiter = self.at(old).and_then(|m| m.delimiter).or(self.delimiter);
        for m in &mut self.mailboxes {
            if let Some(raw) = moved_name(&m.raw, old, new, delimiter) {
                (m.name, m.raw) = (decode_utf7(&raw), raw);
            }
        }
        let done = FolderRenamed { asked: asked.clone(), from: decode_utf7(old), to: decode_utf7(new), delimiter };
        for remote in self.follows.values_mut() {
            if let Some(name) = done.renames(remote) {
                *remote = name;
            }
        }
        done
    }
}

/// `name` once `old` is `new`: itself, or under it. `None` when it is neither.
fn moved_name(name: &str, old: &str, new: &str, delimiter: Option<char>) -> Option<String> {
    let rest = name.strip_prefix(old)?;
    (rest.is_empty() || delimiter.is_some_and(|d| rest.starts_with(d))).then(|| format!("{new}{rest}"))
}

/// Whether the mailbox may be given another name: not the Inbox (its RENAME moves its mail out),
/// nor one with a standard job.
fn ordinary(m: &Mailbox) -> bool {
    !kinds::is_inbox(m) && kinds::kind_from_flags(m).is_none() && !["\\All", "\\Flagged", "\\Important"].iter().any(|f| m.has_flag(f))
}

/// The renames an earlier run made whose answer never came: the mailbox isn't listed under its
/// old name, and is, in the same life (`UIDVALIDITY`), under the new one. Noted in the run's
/// answer. Whether there were any (the run then ends, its listing left out: the next one reads
/// the folders by their names of now); `Err` when the connection is gone.
pub(crate) fn lost_answers(
    run: &mut Run<'_>,
    imap: &mut Imap<Stream<'_>>,
    mailboxes: &[Mailbox],
    personal: Option<(&str, Option<char>)>,
) -> Result<bool, NetError> {
    let mut tree = Tree::of(run, mailboxes, personal);
    let mut any = false;
    for op in run.request.renames.iter().take(MAX_RENAMES) {
        let now = tree.follows.get(&op.folder).cloned().unwrap_or_default();
        if now.is_empty() || tree.named(&now).is_some() {
            continue;
        }
        let old = encode_utf7(&now);
        let Some(target) = tree.target(op, &old).filter(|t| t.make.is_empty()) else { continue };
        let Some(there) = tree.at(&target.raw).filter(|m| ordinary(m) && kinds::selectable(m)) else { continue };
        let name = kinds::remote_name(there);
        let life = run.request.folders.iter().find(|f| f.id == op.folder).map_or(0, |f| f.uid_validity);
        if life == 0 || tree.follows.values().any(|r| *r == name) {
            continue;
        }
        match imap.select(&target.raw, true) {
            Ok(selected) if selected.uid_validity == life => {
                run.out.renamed.push(tree.renamed(op, &old, &target.raw));
                any = true;
            }
            Ok(_) | Err(ProtoError::Rejected(_)) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(any)
}

/// Rename and move on the server what was renamed and moved here. Whether the connection is
/// still good.
pub(crate) fn rename<'r>(run: &mut Run<'r>, imap: &mut Imap<Stream<'r>>, mailboxes: &[Mailbox], personal: Option<(&str, Option<char>)>) -> bool {
    let request = run.request;
    if request.renames.is_empty() || run.cancelled() {
        return true;
    }
    // Never stopped between a command and its answer.
    imap.get_mut().watch(None);
    // Some servers don't rename the mailbox that is open.
    if let Err(e) = imap.select("INBOX", true)
        && !matches!(e, ProtoError::Rejected(_))
    {
        run.out.problem(because(said!("Couldn't bring the server up to date"), &e.into()));
        return false;
    }
    let mut tree = Tree::of(run, mailboxes, personal);
    let mut left: Vec<&RenameFolder> = request.renames.iter().take(MAX_RENAMES).collect();
    loop {
        let before = left.len();
        let mut taken = Vec::new();
        for op in std::mem::take(&mut left) {
            if run.cancelled() {
                break;
            }
            match one(&mut tree, imap, op, &mut run.out) {
                Ok(Done::Yes) => {}
                Ok(Done::Taken(why)) => taken.push((op, why)),
                Ok(Done::Later(why)) => run.out.problem(why),
                Ok(Done::Refused(why)) => {
                    run.out.problem(why);
                    run.out.rename_refused.push(op.clone());
                }
                Err(e) => {
                    run.out.problem(because(said!("Couldn't bring the server up to date"), &e));
                    return false;
                }
            }
        }
        if taken.is_empty() {
            break;
        }
        // None of the names that were taken is free yet.
        if taken.len() == before {
            for (op, why) in taken {
                run.out.problem(why);
                run.out.rename_refused.push(op.clone());
            }
            break;
        }
        left = taken.into_iter().map(|(op, _)| op).collect();
    }
    if run.out.has_news() {
        run.hand_over_in(imap, SyncStep::new(SyncStage::Updating, "", 0, 0));
    }
    true
}

fn one(tree: &mut Tree, imap: &mut Imap<Stream<'_>>, op: &RenameFolder, out: &mut SyncResult) -> Result<Done, NetError> {
    let now = tree.follows.get(&op.folder).cloned().unwrap_or_default();
    let name = shown(&now);
    // (Left out of the list this once, perhaps: it waits.)
    let Some(here) = tree.named(&now) else {
        return Ok(Done::Later(said!("Couldn't bring \"{name}\" up to date: the folder is not on the server", name)));
    };
    if !ordinary(here) {
        return Ok(Done::Refused(said!("\"{name}\" keeps its name and its place on the server: it is one of the server's own folders", name)));
    }
    let old = here.raw.clone();
    let Some(target) = tree.target(op, &old) else {
        return Ok(Done::Refused(said!("\"{name}\" couldn't be renamed or moved on the server: it stays there as it was", name)));
    };
    if target.raw == old {
        out.renamed.push(tree.renamed(op, &old, &old));
        return Ok(Done::Yes);
    }
    let taken = || said!("\"{name}\" couldn't be renamed or moved on the server: it has another folder of that name there", name = name.clone());
    if tree.at(&target.raw).is_some() {
        return Ok(Done::Taken(taken()));
    }
    for (folder, raw) in &target.make {
        let remote = decode_utf7(raw);
        if let Some(there) = tree.at(raw) {
            let listed = kinds::remote_name(there);
            // Another folder's, or one with a job: nothing is put in it for this one.
            if !ordinary(there) || !kinds::selectable(there) || tree.follows.values().any(|r| *r == listed) {
                return Ok(Done::Taken(taken()));
            }
        } else {
            match imap.create(raw) {
                Ok(()) => {}
                Err(e) if for_now(&e) => {
                    return Ok(Done::Later(because(said!("Couldn't make the folder \"{name}\" on the server", name = shown(&remote)), &e.into())));
                }
                Err(e @ ProtoError::Rejected(_)) => {
                    return Ok(Done::Refused(because(said!("Couldn't make the folder \"{name}\" on the server", name = shown(&remote)), &e.into())));
                }
                Err(e) => return Err(e.into()),
            }
            listed_too(imap.subscribe(raw))?;
            tree.mailboxes.push(Mailbox { name: remote.clone(), raw: raw.clone(), delimiter: tree.delimiter, flags: Vec::new() });
        }
        out.created.push(Created { folder: *folder, remote: remote.clone() });
        tree.follows.insert(*folder, remote);
    }
    match imap.rename(&old, &target.raw) {
        Ok(()) => {}
        Err(e) if for_now(&e) => {
            return Ok(Done::Later(because(said!("Couldn't rename or move \"{name}\" on the server", name), &e.into())));
        }
        Err(e @ ProtoError::Rejected(_)) => {
            return Ok(Done::Refused(because(said!("Couldn't rename or move \"{name}\" on the server", name), &e.into())));
        }
        Err(e) => return Err(e.into()),
    }
    let delimiter = tree.at(&old).and_then(|m| m.delimiter).or(tree.delimiter);
    let under: Vec<(String, String)> =
        tree.mailboxes.iter().filter_map(|m| Some((m.raw.clone(), moved_name(&m.raw, &old, &target.raw, delimiter)?))).collect();
    out.renamed.push(tree.renamed(op, &old, &target.raw));
    // Other mail programs list subscribed mailboxes only, and a RENAME doesn't carry that over.
    for (was, is) in under {
        listed_too(imap.subscribe(&is))?;
        listed_too(imap.unsubscribe(&was))?;
    }
    Ok(Done::Yes)
}

/// A server that keeps no list of subscribed mailboxes loses nothing by refusing.
fn listed_too(answer: Result<(), ProtoError>) -> Result<(), NetError> {
    match answer {
        Ok(()) | Err(ProtoError::Rejected(_)) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod rename_tests;
