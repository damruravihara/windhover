//! Sync readable content and attachment metadata without downloading file bodies.
use super::{drain, timed, uid_set, RemoteFlags, Stream};
use crate::error::AppResult;
use crate::mail::{index_sections, parse_rfc822};
use crate::models::IncomingMessage;
use async_imap::imap_proto::{BodyStructure, MessageSection, SectionPath};
use async_imap::types::Fetch;
use async_imap::Session;
use std::collections::HashMap;

#[derive(Eq, Hash, PartialEq)]
struct Leaf {
    path: Vec<u32>,
    body: bool,
}

fn plan(
    body: &BodyStructure<'_>,
    path: &mut Vec<u32>,
    leaves: &mut Vec<(Leaf, u32)>,
) -> Option<()> {
    // Bound the generated FETCH command, including deeply nested messages.
    if path.len() > 12 || leaves.len() >= 64 {
        return None;
    }
    let (common, octets) = match body {
        BodyStructure::Multipart { bodies, .. } => {
            if bodies.is_empty() {
                return None;
            }
            for (index, child) in bodies.iter().enumerate() {
                path.push(index as u32 + 1);
                plan(child, path, leaves)?;
                path.pop();
            }
            return Some(());
        }
        BodyStructure::Text { common, other, .. }
        | BodyStructure::Basic { common, other, .. }
        | BodyStructure::Message { common, other, .. } => (common, other.octets),
    };
    let ty = &common.ty;
    let named = |params: &async_imap::imap_proto::BodyParams<'_>, key: &str| {
        params.iter().flatten().any(|(k, v)| {
            k.split('*')
                .next()
                .unwrap_or_default()
                .eq_ignore_ascii_case(key)
                && !v.trim().is_empty()
        })
    };
    let body = ty.ty.eq_ignore_ascii_case("text")
        && (ty.subtype.eq_ignore_ascii_case("plain") || ty.subtype.eq_ignore_ascii_case("html"))
        && !named(&ty.params, "name")
        && !common.disposition.as_ref().is_some_and(|d| {
            d.ty.eq_ignore_ascii_case("attachment") || named(&d.params, "filename")
        });
    leaves.push((
        Leaf {
            path: path.clone(),
            body,
        },
        octets,
    ));
    Some(())
}

pub(super) fn paths(body: &BodyStructure<'_>) -> Option<Vec<(Vec<u32>, u32)>> {
    let mut leaves = Vec::new();
    plan(body, &mut Vec::new(), &mut leaves)?;
    Some(
        leaves
            .into_iter()
            .map(|(leaf, size)| (leaf.path, size))
            .collect(),
    )
}

fn layout(body: &BodyStructure<'_>) -> Option<Vec<Leaf>> {
    let mut leaves = Vec::new();
    plan(body, &mut Vec::new(), &mut leaves)?;
    // Sizes vary per message and must not split otherwise identical batches.
    let mut leaves: Vec<_> = leaves.into_iter().map(|(leaf, _)| leaf).collect();
    // Whole-message fetch is cheaper when every part is readable text.
    if leaves.iter().all(|part| part.body) {
        return None;
    }
    // For a single file the top-level header already contains its metadata.
    leaves.retain(|part| !part.path.is_empty());
    Some(leaves)
}

fn query(leaves: &[Leaf]) -> Option<String> {
    let mut query = String::from("(UID BODY.PEEK[HEADER]");
    for leaf in leaves {
        let number = leaf
            .path
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(".");
        query.push_str(&format!(" BODY.PEEK[{number}.MIME]"));
        if leaf.body {
            query.push_str(&format!(" BODY.PEEK[{number}]"));
        }
    }
    query.push(')');
    (query.len() <= 3500).then_some(query)
}

fn assemble(
    replies: &[Fetch],
    uid: u32,
    leaves: &[Leaf],
    flags: RemoteFlags,
) -> Option<IncomingMessage> {
    let matching = || replies.iter().filter(|reply| reply.uid == Some(uid));
    let header = matching().find_map(Fetch::header)?;
    let mut sections = Vec::new();
    for leaf in leaves {
        let mime = SectionPath::Part(leaf.path.clone(), Some(MessageSection::Mime));
        let mut raw = matching().find_map(|reply| reply.section(&mime))?.to_vec();
        if !raw.ends_with(b"\r\n\r\n") && raw != b"\r\n" {
            return None;
        }
        if leaf.body {
            let path = SectionPath::Part(leaf.path.clone(), None);
            raw.extend_from_slice(matching().find_map(|reply| reply.section(&path))?);
        }
        sections.push((raw, leaf.body));
    }
    index_sections(header, &sections, uid, flags.read, flags.starred)
}

async fn fetch<T: Stream>(
    session: &mut Session<T>,
    uids: &[u32],
    query: &str,
) -> AppResult<Vec<Fetch>> {
    let context = "The download was interrupted";
    let stream = timed(context, session.uid_fetch(uid_set(uids), query)).await?;
    drain(context, stream).await
}

pub(super) async fn chunk<T: Stream>(
    session: &mut Session<T>,
    uids: &[u32],
    server: &HashMap<u32, RemoteFlags>,
) -> AppResult<Vec<IncomingMessage>> {
    let structures = fetch(session, uids, "(UID BODYSTRUCTURE)").await?;
    // Group matching layouts so a page of similar messages takes one body request.
    let mut groups: HashMap<Vec<Leaf>, Vec<u32>> = HashMap::new();
    for &uid in uids {
        if let Some(parts) = structures
            .iter()
            .filter(|reply| reply.uid == Some(uid))
            .find_map(Fetch::bodystructure)
            .and_then(layout)
        {
            groups.entry(parts).or_default().push(uid);
        }
    }
    drop(structures);
    let mut messages = HashMap::new();
    for (parts, group) in groups {
        let Some(request) = query(&parts) else {
            continue;
        };
        let replies = fetch(session, &group, &request).await?;
        for uid in group {
            if let Some(message) = assemble(&replies, uid, &parts, server[&uid]) {
                messages.insert(uid, message);
            }
        }
    }

    // Missing structures or sections must not leave a partial body in the offline index.
    let whole: Vec<u32> = uids
        .iter()
        .copied()
        .filter(|uid| !messages.contains_key(uid))
        .collect();
    if !whole.is_empty() {
        for reply in fetch(session, &whole, "(UID FLAGS BODY.PEEK[])").await? {
            let (Some(uid), Some(raw)) = (reply.uid, reply.body()) else {
                continue;
            };
            if !whole.contains(&uid) {
                continue;
            }
            let flags = server[&uid];
            if let Ok(message) = parse_rfc822(raw, uid, flags.read, flags.starred) {
                messages.insert(uid, message);
            }
        }
    }
    Ok(uids.iter().filter_map(|uid| messages.remove(uid)).collect())
}
