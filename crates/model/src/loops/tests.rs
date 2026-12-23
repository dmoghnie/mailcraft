//! Open loops: the record made sound, the state machine and the gate; commitments as the model
//! gives them and as they're kept.

use super::*;

mod commitments;
mod gate;
mod reasons;
mod record;
mod standing;
mod state;
mod wake;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

/// A loop the assistant made in chat `c1`, writing from the studio account.
fn agent_loop() -> LoopItem {
    LoopItem::new("l0123456789".into(), "Get the contract signed", "studio", "Sam@Studio.example", CreatedBy::Chat { id: "c1".into() }, NOW)
}

/// A loop the person tracks themselves.
fn person_loop() -> LoopItem {
    LoopItem::new("l00000000aa".into(), "Hear back from the print shop", "studio", "sam@studio.example", CreatedBy::Person, NOW)
}

/// Approved: three follow-ups to Dana and Lee in their conversation, for 30 days.
fn approval() -> ThreadApproval {
    ThreadApproval {
        account: "studio".into(),
        from: "sam@studio.example".into(),
        recipients: ["dana@client.example", "lee@client.example"].map(String::from).into(),
        thread_ids: ["<m1@client.example>", "<m2@studio.example>"].map(String::from).into(),
        subject_key: "contract".into(),
        sends_left: FOLLOW_UPS_DEFAULT,
        approved_at: NOW,
        expires_at: NOW + APPROVAL_DAYS_DEFAULT * DAY,
        receipts: false,
    }
}
