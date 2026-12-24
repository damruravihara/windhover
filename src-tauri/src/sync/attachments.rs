use super::{download, fetch_parts, message_uid, verify_message, whole_message, Location, Stream};
use crate::error::{AppError, AppResult};
use crate::mail::{self, MailFile};
use crate::models::Attachment;
use async_imap::imap_proto::{MessageSection, SectionPath};
use async_imap::Session;

pub enum AttachmentDownload {
    Selected(MailFile),
    Complete(Vec<MailFile>),
}

fn number(path: &[u32]) -> String {
    path.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// Match the list produced at sync time using the same MIME filename decoder.
/// BODYSTRUCTURE alone can omit or re-encode a filename. Never send it in a command.
async fn selected<T: Stream>(
    session: &mut Session<T>,
    location: &Location,
    uid: u32,
    shown: &[Attachment],
    index: usize,
) -> AppResult<Option<MailFile>> {
    let metadata = fetch_parts(session, uid, "(UID BODY.PEEK[HEADER] BODYSTRUCTURE)").await?;
    let Some(header) = metadata.iter().find_map(|reply| reply.header()) else {
        return Ok(None);
    };
    verify_message(location, header)?;
    let Some(paths) = metadata
        .iter()
        .find_map(|reply| reply.bodystructure())
        .and_then(download::paths)
    else {
        return Ok(None);
    };
    drop(metadata);

    let mut query = String::from("(UID");
    for (path, _) in &paths {
        // A single non-multipart message has no other files to skip.
        if path.is_empty() {
            return Ok(None);
        }
        query.push_str(&format!(" BODY.PEEK[{}.MIME]", number(path)));
    }
    query.push(')');
    if query.len() > 3500 {
        return Ok(None);
    }
    let headers = fetch_parts(session, uid, &query).await?;
    let mut position = 0;
    let mut target = None;
    for (path, octets) in paths {
        let section = SectionPath::Part(path.clone(), Some(MessageSection::Mime));
        let Some(raw) = headers.iter().find_map(|reply| reply.section(&section)) else {
            return Ok(None);
        };
        if !raw.ends_with(b"\r\n\r\n") && raw != b"\r\n" {
            return Ok(None);
        }
        let Ok(part) = mailparse::parse_mail(raw) else {
            return Ok(None);
        };
        let Some(name) = mail::part_role(&part).0 else {
            continue;
        };
        if shown.get(position).is_none_or(|file| file.name != name) {
            return Ok(None);
        }
        if position == index {
            target = Some((path, raw, octets));
        }
        position += 1;
    }
    if position != shown.len() {
        return Ok(None);
    }
    let Some((path, mime, octets)) = target else {
        return Ok(None);
    };
    let query = format!("(UID BODY.PEEK[{}])", number(&path));
    let replies = fetch_parts(session, uid, &query).await?;
    let section = SectionPath::Part(path, None);
    let Some(bytes) = replies.iter().find_map(|reply| reply.section(&section)) else {
        return Ok(None);
    };
    if bytes.len() != octets as usize {
        return Err(AppError::Mail(
            "The attachment download was incomplete. Please try again.".into(),
        ));
    }
    let raw = [mime, bytes].concat();
    drop(replies);
    let part = mailparse::parse_mail(&raw).map_err(|_| invalid_file())?;
    let decoded = part.get_body_raw().map_err(|_| invalid_file())?;
    let mut file = shown.get(index).ok_or_else(invalid_file)?.clone();
    if file.size != 0 && file.size != decoded.len() as u64 {
        return Ok(None);
    }
    file.size = decoded.len() as u64;
    Ok(Some((file, decoded)))
}

fn invalid_file() -> AppError {
    AppError::Mail("Could not decode the attachment. Sync and try again.".into())
}

pub async fn fetch_attachment<T: Stream>(
    session: &mut Session<T>,
    location: &Location,
    shown: &[Attachment],
    index: usize,
) -> AppResult<AttachmentDownload> {
    if index >= shown.len() {
        return Err(AppError::Validation(
            "That attachment is no longer available.".into(),
        ));
    }
    let uid = message_uid(session, location).await?;
    if let Some(file) = selected(session, location, uid, shown, index).await? {
        return Ok(AttachmentDownload::Selected(file));
    }
    let raw = whole_message(session, location, uid).await?;
    Ok(AttachmentDownload::Complete(mail::extract_files(&raw)?.1))
}
