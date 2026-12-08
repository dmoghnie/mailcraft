//! Only committed database notifications cross the private desktop channel.
use crate::{PGlite, StoreError};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

/// A notice's kind (`event`, `message` or `channel`), its row ID, and a channel message's
/// channel. Nothing else: the content stays in the tables.
pub type Notice = (&'static str, i64, Option<i64>);

fn deliver(to: &SyncSender<Notice>, notice: Notice) {
    #[cfg(unix)]
    let _ = to.send(notice);
    #[cfg(windows)]
    let _ = to.try_send(notice);
}

pub async fn subscribe(db: &PGlite) -> Result<Receiver<Notice>, StoreError> {
    let (send, receive) = sync_channel(256);
    let events = send.clone();
    crate::listen(db, move |id| deliver(&events, ("event", id, None))).await?;
    let messages = send.clone();
    db.listen("mailcraft_agent_messages", move |payload| {
        if let Some(id) = payload.parse::<i64>().ok().filter(|n| *n > 0) {
            deliver(&messages, ("message", id, None));
        }
    })
    .await?;
    db.listen(crate::channel::NOTIFICATION, move |payload| {
        if let Some((channel, message)) = channel_payload(payload) {
            deliver(&send, ("channel", message, Some(channel)));
        }
    })
    .await?;
    Ok(receive)
}

/// `channel:message`, both positive row IDs.
fn channel_payload(payload: &str) -> Option<(i64, i64)> {
    let (channel, message) = payload.split_once(':')?;
    let positive = |text: &str| text.parse::<i64>().ok().filter(|n| *n > 0);
    Some((positive(channel)?, positive(message)?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_channel_notice_names_the_channel_and_the_message() {
        assert_eq!(super::channel_payload("3:17"), Some((3, 17)));
        for bad in ["", "3", "3:", ":17", "0:17", "3:-1", "3:17:1", "a:b"] {
            assert_eq!(super::channel_payload(bad), None, "{bad}");
        }
    }
}
