//! Only committed database notifications cross the private desktop channel.
use crate::{PGlite, StoreError};
use std::sync::mpsc::{Receiver, sync_channel};

pub async fn subscribe(db: &PGlite) -> Result<Receiver<(&'static str, i64)>, StoreError> {
    let (send, receive) = sync_channel(256);
    let events = send.clone();
    crate::listen(db, move |id| {
        #[cfg(unix)]
        let _ = events.send(("event", id));
        #[cfg(windows)]
        let _ = events.try_send(("event", id));
    })
    .await?;
    db.listen("mailcraft_agent_messages", move |payload| {
        if let Some(id) = payload.parse::<i64>().ok().filter(|n| *n > 0) {
            #[cfg(unix)]
            let _ = send.send(("message", id));
            #[cfg(windows)]
            let _ = send.try_send(("message", id));
        }
    })
    .await?;
    Ok(receive)
}
