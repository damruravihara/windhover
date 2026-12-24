#[cfg(test)]
mod tests;

use super::{fetch_parts, message_uid, verify_message, whole_message, Location, Stream};
use crate::error::AppResult;
use crate::mail::{self, InlineImages, IMAGE_BUDGET};
use async_imap::imap_proto::{BodyStructure, MessageSection, SectionPath};
use async_imap::Session;
use std::collections::HashSet;

struct Image {
    id: String,
    path: Vec<u32>,
    octets: usize,
}

fn locate(
    body: &BodyStructure<'_>,
    ids: &[String],
    path: &mut Vec<u32>,
    seen: &mut HashSet<String>,
    found: &mut Vec<Image>,
) {
    let (common, other) = match body {
        BodyStructure::Multipart { bodies, .. } => {
            for (index, child) in bodies.iter().enumerate() {
                path.push(index as u32 + 1);
                locate(child, ids, path, seen, found);
                path.pop();
            }
            return;
        }
        // Attached messages have their own CID namespace.
        BodyStructure::Basic { common, other, .. }
        | BodyStructure::Text { common, other, .. }
        | BodyStructure::Message { common, other, .. } => (common, other),
    };
    let Some(header) = &other.id else { return };
    let Some(id) = mail::requested_cid(header, ids) else {
        return;
    };
    if !seen.insert(id.to_owned()) {
        found.retain(|image| image.id != id);
    } else if common.ty.ty.eq_ignore_ascii_case("image") {
        found.push(Image {
            id: id.to_owned(),
            path: if path.is_empty() {
                vec![1]
            } else {
                path.clone()
            },
            octets: other.octets as usize,
        });
    }
}

/// None means the server did not supply the requested structure or sections.
/// A valid structure with no eligible images must not trigger a full download.
async fn selective<T: Stream>(
    session: &mut Session<T>,
    location: &Location,
    uid: u32,
    ids: &[String],
) -> AppResult<Option<InlineImages>> {
    let metadata = fetch_parts(session, uid, "(UID BODY.PEEK[HEADER] BODYSTRUCTURE)").await?;
    let Some(header) = metadata.iter().find_map(|reply| reply.header()) else {
        return Ok(None);
    };
    verify_message(location, header)?;
    let Some(body) = metadata.iter().find_map(|reply| reply.bodystructure()) else {
        return Ok(None);
    };
    let mut parts = Vec::new();
    locate(body, ids, &mut Vec::new(), &mut HashSet::new(), &mut parts);
    drop(metadata);
    // Allow room for transfer encoding, then enforce the decoded limit separately.
    let mut wire_budget = IMAGE_BUDGET * 2;
    parts.retain(|image| {
        if image.octets == 0 || image.octets > wire_budget {
            return false;
        }
        wire_budget -= image.octets;
        true
    });
    let mut images = InlineImages::new();
    if parts.is_empty() {
        return Ok(Some(images));
    }

    // Only locally generated section numbers go into the command.
    let mut query = String::from("(UID");
    for image in &parts {
        let number = image
            .path
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(".");
        query.push_str(&format!(" BODY.PEEK[{number}.MIME] BODY.PEEK[{number}]"));
    }
    query.push(')');
    let replies = fetch_parts(session, uid, &query).await?;
    let mut remaining = IMAGE_BUDGET;
    for image in parts {
        let mime = SectionPath::Part(image.path.clone(), Some(MessageSection::Mime));
        let data = SectionPath::Part(image.path, None);
        let Some(header) = replies.iter().find_map(|reply| reply.section(&mime)) else {
            return Ok(None);
        };
        let Some(bytes) = replies.iter().find_map(|reply| reply.section(&data)) else {
            return Ok(None);
        };
        if header.len() > 64 * 1024 || bytes.len() > image.octets {
            continue;
        }
        let raw = [header, bytes].concat();
        if let Ok(part) = mailparse::parse_mail(&raw) {
            if part
                .ctype
                .mimetype
                .to_ascii_lowercase()
                .starts_with("image/")
            {
                mail::collect_images(&part, &[image.id], &mut images, &mut remaining);
            }
        }
    }
    images.retain(|_, url| !url.is_empty());
    Ok(Some(images))
}

pub async fn fetch_inline_images<T: Stream>(
    session: &mut Session<T>,
    location: &Location,
    ids: &[String],
) -> AppResult<InlineImages> {
    let uid = message_uid(session, location).await?;
    if let Some(images) = selective(session, location, uid, ids).await? {
        return Ok(images);
    }
    let raw = whole_message(session, location, uid).await?;
    mail::inline_images(&raw, ids)
}
