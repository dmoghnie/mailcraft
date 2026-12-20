//! Files moved between a MailCraft chat and Chrome. An upload's bytes go to Chrome in parts its
//! messages can carry (at most 1 MB each), before the action that uses them. A download is the
//! file Chrome saved: read here, within its size, and handed to MailCraft once Chrome was told
//! to delete it.
use mailcraft_engine::model::job::{CHROME_DOWNLOAD_MOST, ChromeOp};
use serde_json::{Value, json};
use std::{fs, io::Read, path::Path};

/// The base64 characters of an upload in one message to Chrome.
const PART: usize = 512 * 1024;

/// Upload `op`'s bytes in the messages Chrome takes for action `seq`, and the action's operation
/// without them; none for another operation.
pub(super) fn upload_parts(seq: u64, op: &ChromeOp) -> Option<(Vec<Value>, Value)> {
    let ChromeOp::Upload { data, .. } = op else { return None };
    let mut action = serde_json::to_value(op).ok()?;
    action.as_object_mut()?.remove("data");
    let parts: Vec<&[u8]> = data.as_bytes().chunks(PART).collect();
    let messages = parts
        .iter()
        .enumerate()
        .map(|(i, part)| json!({"type":"file","id":seq,"part":i,"parts":parts.len(),"data":String::from_utf8_lossy(part)}))
        .collect();
    Some((messages, action))
}

/// The file Chrome downloaded, as its reply `result` names it: its name, type and bytes, when it
/// is a plain file (never a link) of at most [`CHROME_DOWNLOAD_MOST`] bytes.
pub(super) fn collect(result: &Value) -> Result<Value, &'static str> {
    const TOO_LARGE: &str = "The file is over 25 MB, so MailCraft didn't take it; Chrome deleted it.";
    const UNREADABLE: &str = "Chrome downloaded the file, but MailCraft couldn't read it.";
    let path = Path::new(result["path"].as_str().ok_or(UNREADABLE)?);
    let meta = fs::symlink_metadata(path).map_err(|_| UNREADABLE)?;
    if !path.is_absolute() || !meta.is_file() {
        return Err(UNREADABLE);
    }
    if meta.len() > CHROME_DOWNLOAD_MOST as u64 {
        return Err(TOO_LARGE);
    }
    let mut data = Vec::new();
    fs::File::open(path).and_then(|f| f.take(CHROME_DOWNLOAD_MOST as u64 + 1).read_to_end(&mut data)).map_err(|_| UNREADABLE)?;
    if data.len() > CHROME_DOWNLOAD_MOST {
        return Err(TOO_LARGE);
    }
    let text = |v: &Value, most: usize| v.as_str().filter(|s| !s.is_empty() && s.len() <= most).map(str::to_owned);
    let name = text(&result["name"], 255).or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    Ok(json!({"name":name,"mime":text(&result["mime"], 127),"size":data.len(),"data":mailcraft_engine::model::base64::encode(&data)}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upload_goes_in_parts_chrome_can_take_and_the_action_carries_no_bytes() {
        let data = "QUJD".repeat(PART);
        let op = ChromeOp::Upload {
            tab: 1,
            host: "a.example".into(),
            selector: "input".into(),
            name: "a.txt".into(),
            mime: "text/plain".into(),
            data: data.clone(),
            drop: false,
        };
        let (parts, action) = upload_parts(7, &op).unwrap();
        assert_eq!(parts.len(), 4);
        assert!(parts.iter().all(|p| p["data"].as_str().unwrap().len() <= PART && p["id"] == 7 && p["parts"] == 4));
        assert_eq!(parts.iter().map(|p| p["data"].as_str().unwrap()).collect::<String>(), data);
        assert!(action.get("data").is_none() && action["name"] == "a.txt");
        for part in &parts {
            assert!(serde_json::to_vec(part).unwrap().len() <= super::super::frame::MAX, "each fits one of Chrome's messages");
        }
        assert!(upload_parts(1, &ChromeOp::ListTabs {}).is_none());
    }

    #[test]
    fn a_download_is_taken_only_as_a_plain_file_within_its_size() {
        let dir = std::env::temp_dir().join(format!("mc-collect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("invoice.pdf");
        fs::write(&file, b"%PDF fixture").unwrap();
        let got = collect(&json!({"path":file,"name":"invoice.pdf","mime":"application/pdf"})).unwrap();
        assert_eq!((got["name"].clone(), got["size"].clone(), got["data"].clone()), (json!("invoice.pdf"), json!(12), json!("JVBERiBmaXh0dXJl")));
        std::os::unix::fs::symlink(&file, dir.join("link.pdf")).unwrap();
        assert!(collect(&json!({"path":dir.join("link.pdf")})).is_err(), "never through a link");
        assert!(collect(&json!({"path":"relative.pdf"})).is_err());
        assert!(collect(&json!({"path":dir})).is_err(), "not a folder");
        let big = dir.join("big.bin");
        fs::File::create(&big).unwrap().set_len(CHROME_DOWNLOAD_MOST as u64 + 1).unwrap();
        assert!(collect(&json!({"path":big})).unwrap_err().contains("over 25 MB"));
        fs::remove_dir_all(dir).unwrap();
    }
}
