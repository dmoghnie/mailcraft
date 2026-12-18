//! What MailCraft's control requests mean to the channel (`craft-control`'s [`Protocol`]): which
//! change something, which the person may be asked about, which only the window answers, and the
//! methods there are.

use craft_control::Effect;
use craft_control::server::{Protocol, Summary};
use serde_json::{Value, json};

#[cfg(all(windows, target_arch = "x86_64"))]
use super::store;

/// What MailCraft's requests mean to the channel.
pub(super) struct Mail;

/// The requests that change something, so the person may be asked before they run.
pub(super) fn may_ask(method: &str) -> bool {
    matches!(method, "engine.execute" | "agents.scriptPropose" | "agents.scriptRun") || store_write(method)
}

/// What only the window can answer, which work in the background (design H) refuses at once
/// with [`presence::WINDOW_NEEDED`], running nothing: every request that changes something
/// (asked about in the window, or a claim on a task kept or given back), a proposal made or
/// taken back (design G: proposals wait in the window), and a look at the window or a picture of
/// it. `mailcraft-cli mcp` then starts the window, which takes over and asks. What only reads is
/// answered as the window answers it (a proposal read there is one MailCraft has no record of).
pub(super) fn needs_the_window(method: &str) -> bool {
    may_ask(method) || proposes(method) || mailcraft_engine::agents::TASK_HOLDS.contains(&method) || matches!(method, "ui.inspect" | "ui.screenshot")
}

/// A proposal made or taken back: it changes what waits in the window, answered at once (never
/// waiting on the person, so never taken back when its client goes).
pub(super) fn proposes(method: &str) -> bool {
    matches!(method, "engine.propose" | "engine.withdraw")
}

/// The requests that change the agents' store, run there once the person allowed them.
pub(super) fn store_write(method: &str) -> bool {
    matches!(
        method,
        "agents.scratchWrite"
            | "agents.sessionCreate"
            | "agents.sessionEnd"
            | "agents.conversationCreate"
            | "agents.messageSend"
            | "agents.messageAcknowledge"
            | "agents.memberSet"
            | "agents.channelCreate"
            | "agents.channelSubscribe"
            | "agents.channelUnsubscribe"
            | "agents.channelPublish"
            | "agents.channelAcknowledge"
            | "agents.scriptWrite"
            | "agents.scriptShare"
            | "agents.scriptReview"
            | "agents.sqlExecute"
            | "agents.sqlShare"
            | "agents.sqlUnshare"
    ) || mailcraft_engine::agents::TASK_CHANGES.contains(&method)
        || mailcraft_engine::agents::DEAL_CHANGES.contains(&method)
}

/// The requests that only read the agents' store, sent there at once.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(super) fn store_read(method: &str) -> bool {
    matches!(
        method,
        "agents.scratchRead"
            | "agents.sessions"
            | "agents.events"
            | "agents.memorySearch"
            | "agents.conversations"
            | "agents.messages"
            | "agents.channelRead"
            | "agents.scripts"
            | "agents.script"
            | "agents.sqlQuery"
    ) || mailcraft_engine::agents::TASK_READS.contains(&method)
        || mailcraft_engine::agents::DEAL_READS.contains(&method)
}

/// The requests that need their draft from the agents' store before the window can ask about it.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(super) const SCRIPT_DRAFT_ASKS: [&str; 2] = ["agents.scriptPropose", "agents.scriptRun"];

impl Protocol for Mail {
    fn summary(&self, method: &str, params: &Value) -> Summary {
        let command = params.get("command").and_then(Value::as_str).unwrap_or_default();
        let what = if matches!(method, "engine.execute" | "engine.propose") { format!("`{method}` ({command})") } else { format!("`{method}`") };
        let needs_approval = may_ask(method);
        let changes = needs_approval || proposes(method) || mailcraft_engine::agents::TASK_HOLDS.contains(&method);
        let effect = if changes { Effect::Changes } else { Effect::ReadsOnly };
        Summary { what, effect, command: None, steps: None, long: needs_approval }
    }
    /// A request the person may be asked about is its client's own: when the client goes, by
    /// closing or by being killed, the question is taken back at once instead of staying on
    /// screen, where an Allow would run a command nobody is waiting for.
    fn cancel_on_disconnect(&self, method: &str) -> bool {
        may_ask(method)
    }
    fn document(&self) -> &'static str {
        "mailbox"
    }
    fn change_event(&self) -> &'static str {
        "mailbox.changed"
    }
    fn revision_method(&self) -> &'static str {
        "mailbox.revision"
    }
    fn docs(&self) -> &'static str {
        "docs/mcp.md"
    }
    fn capabilities(&self) -> Value {
        let methods = [
            "agents.read",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.tasks",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.task",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskOffer",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskClaim",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskRenew",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskRelease",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskFinish",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskReply",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskWithdraw",
            "engine.commands",
            "engine.execute",
            "engine.propose",
            "engine.proposal",
            "engine.proposals",
            "engine.withdraw",
            "ui.inspect",
            "ui.screenshot",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.memberSet",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messageAcknowledge",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messageSend",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.conversationCreate",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.sessionCreate",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.sessionEnd",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.conversations",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messages",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.sessions",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.events",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scratchRead",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scratchWrite",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.memorySearch",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelCreate",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelSubscribe",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelUnsubscribe",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelPublish",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelRead",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelAcknowledge",
            "agents.scriptWrite",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptShare",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scripts",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.script",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptReview",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptPropose",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptRun",
            // Scratch tables need the multi-process store, which Windows doesn't have.
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlQuery",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlExecute",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlShare",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlUnshare",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.deals",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.dealSave",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.dealLink",
        ];
        #[cfg(all(windows, target_arch = "x86_64"))]
        if store::installed_helper().is_none() {
            return json!({"methods":methods.into_iter().filter(|m|!m.starts_with("agents.") || *m=="agents.read").collect::<Vec<_>>()});
        }
        json!({"methods": methods.as_slice()})
    }
}
