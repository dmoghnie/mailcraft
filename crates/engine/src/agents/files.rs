//! `read_attachment`: a file attached to a message, read for an outside agent as MailCraft's AI
//! reads one (`session/ai/about/attachment.rs`): a text file's text, a PDF's, a Word, Excel or
//! PowerPoint file's, or a picture as it is (5 MB at most). A PDF with no text, as a scan is,
//! is said to be one: no pages are drawn for an outside agent. Nothing goes to a model here:
//! the agent reads it, under the access it has (an account kept from agents has no files).

use mailcraft_model::summary::MessageKey;

use super::*;
use crate::session::{AttachmentContents, PICTURE_MOST, attachment_contents, picture_type};

/// The type of picture `data` is, by its first bytes: one of those `picture_type` names, else none.
fn picture_in(data: &[u8]) -> Option<&'static str> {
    match data {
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

impl Session {
    pub(super) fn agent_attachment(&mut self, args: &Value) -> Result<Value, String> {
        let id = text(args, "key").ok_or("say which message (its key)")?;
        let key = MessageKey::from_id(id).ok_or_else(|| format!("`{id}` isn't a message's key"))?;
        if !self.agent_sees(&key.account) {
            return Err(format!("no message `{id}`"));
        }
        let index = args
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .ok_or("say which file (its index, as read_message lists it)")?;
        let raw = self.body_raw(&key).ok_or("the message isn't downloaded yet (read_message says when it is), or there's no such message")?;
        let m = mailcraft_mime::parse(&raw).ok_or("the message couldn't be read")?;
        let a = m.attachments.iter().find(|a| a.index == index).ok_or_else(|| format!("the message has no file {index}"))?;
        let mut v = json!({"key": key.to_id(), "index": index, "name": a.name, "mime": a.mime, "size": a.size});
        if picture_type(&a.mime, &a.name).is_some() {
            let data = mailcraft_mime::attachment_data(&raw, index).ok_or("the picture couldn't be read")?;
            if data.len() > PICTURE_MOST {
                return Err("the picture is over 5 MB: too big to give".into());
            }
            // Given as the picture it is, not as its name or type says: a client's model refuses
            // a picture of another type than it's told, or none at all, and a sender says either.
            let media_type = picture_in(&data).ok_or("the file is named or typed as a picture, but it isn't a PNG, JPEG, GIF or WebP picture")?;
            v["picture"] = json!({"mimeType": media_type, "data": mailcraft_model::encoding::base64::encode(&data)});
            return Ok(v);
        }
        if !crate::ai_reads_file(&a.mime, &a.name) {
            return Err("MailCraft reads text files, PDFs, Word, Excel and PowerPoint files and pictures: not this kind of file".into());
        }
        match attachment_contents(&raw, a).map_err(|e| e.to_string())? {
            AttachmentContents::Text(text) => {
                v["truncated"] = json!(text.chars().nth(TEXT_MAX).is_some());
                v["text"] = json!(cut_text(&text, TEXT_MAX));
            }
            AttachmentContents::Scan(_) => {
                v["scan"] = json!(true);
                v["note"] = json!("The PDF has no text: it's likely a scan, and its pages aren't given as pictures.");
            }
        }
        Ok(v)
    }
}
