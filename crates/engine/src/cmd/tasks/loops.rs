//! The open loops' commands, by id: what each does is the session's (`loops/commands.rs`).

use super::*;

const WHERE: &str = "Mail › Open loops";
const OPTIONS: &str = "AI settings";

pub(in crate::cmd) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("loops.open", "Open loops", WHERE, |s, _| Ok(s.loops_opened())),
        // The window's view of them, in place of the message list.
        CommandSpec::new("folder.loops", "Open loops", "Folder pane", |s, _| {
            set_module(s, crate::Module::Mail)?;
            s.open_view(View::Loops);
            let open = s.loop_items().iter().filter(|l| !l.state.closed()).count();
            Ok(json!({"open": open, "needsYou": s.loops_need_you()}))
        }),
        // One loop in that view, its card brought into sight (from where its mail is read).
        CommandSpec::new("loop.show", "Show a loop in Open loops", WHERE, |s, v| {
            let id = s.loop_show(v)?;
            set_module(s, crate::Module::Mail)?;
            s.open_view(View::Loops);
            Ok(json!({"loop": id}))
        })
        .params(r#"{"loop": string}"#),
        CommandSpec::new("loop.list", "List open loops", WHERE, |s, v| s.loops_listed(v))
            .params(r#"{"state"?: "open" (default) | "closed" | "needsYou" | "all"}"#),
        CommandSpec::new("loop.get", "Show a loop", WHERE, |s, v| s.loop_shown(v)).params(r#"{"loop": string}"#),
        CommandSpec::new("loop.track", "Track as an open loop", WHERE, |s, v| s.loop_track(v))
            .params(r#"{"key": string (a message in the list), "deadline"?: "YYYY-MM-DD" | "YYYY-MM-DDTHH:MM" (when it stops waiting for a reply and asks you), "goal"?: string (its subject unless given)}"#),
        CommandSpec::new("loop.done", "Mark a loop done", WHERE, |s, v| s.loop_done(v)).params(r#"{"loop": string, "summary"?: string}"#),
        CommandSpec::new("loop.reopen", "Reopen a loop", WHERE, |s, v| s.loop_reopen(v)).params(r#"{"loop": string}"#),
        CommandSpec::new("loop.pause", "Pause a loop", WHERE, |s, v| s.loop_pause(v, true)).params(r#"{"loop": string}"#),
        CommandSpec::new("loop.resume", "Resume a loop", WHERE, |s, v| s.loop_pause(v, false)).params(r#"{"loop": string}"#),
        CommandSpec::new("loop.revokeApproval", "Take back a loop's approval to send", WHERE, |s, v| s.loop_revoke(v)).params(r#"{"loop": string}"#),
        CommandSpec::new("loop.reportToInbox", "Show a loop's report in the Inbox", WHERE, |s, v| s.loop_report_to_inbox(v))
            .params(r#"{"loop": string, "message": string (the Message-ID of a delivery or read report attached to it)}"#),
        CommandSpec::new("loop.approve", "Approve and send a loop's message", WHERE, |s, v| s.loop_approve(v)).params(
            r#"{"loop": string (waiting for approval), "to"?: [string] | "a, b" (whom it goes to, changed), "cc"?: [string] | "a, b" (who's copied, changed), "subject"?: string (its subject, revised), "body"?: string (its text, revised: checked again, and not queued if the checks find something new in it: gives {"queued": false, "checks", "revision"}), "revision"?: string (the message you read, as loop.list gives it: refused if it changed since), "followUps"?: 0-10 (3 unless given: how many more it may send in the conversation without asking), "days"?: 1-90 (30 unless given), "receipts"?: bool (ask for read receipts; false unless given)}"#,
        ),
        CommandSpec::new("loop.approveStart", "Approve an open loop MailCraft's AI proposed", WHERE, |s, v| s.loop_approve_start(v)).params(
            r#"{"chat": string, "call": string (its start_loop waiting for approval), "followUps"?: 0-10 (how many it may send after its first message without asking; as proposed unless given), "days"?: 1-90 (for how long; as proposed unless given), "track"?: bool (true: its first message is dropped and nothing is sent; the loop waits for a reply in the conversation that message answered)}"#,
        ),
        CommandSpec::new("loop.decline", "Decline a loop's message", WHERE, |s, v| s.loop_decline(v)).params(r#"{"loop": string (waiting for approval)}"#),
        CommandSpec::new("loop.cancelSend", "Cancel a loop's held message", WHERE, |s, v| s.loop_cancel_send(v))
            .params(r#"{"loop": string (its message still held in the Outbox)}"#),
        CommandSpec::new("loop.checkSend", "Check a loop's sending status", WHERE, |s, v| s.loop_check_send(v)).params(
            r#"{"loop": string (it isn't known whether its message went), "went"?: bool (your word where no copy is in Sent: true, it went and the loop waits for a reply; false, it didn't and the loop goes back to work)} (gives {"went": true | false | null, "found": bool (its copy is in Sent)})"#,
        ),
        CommandSpec::new("options.agentSendHold", "Hold the AI's messages before they go", OPTIONS, |s, v| s.agent_send_hold_set(v))
            .params(r#"{"minutes"?: 1-60 (5 unless chosen; none: as it is)}"#),
        CommandSpec::new("options.agentSendingPaused", "Pause sending by MailCraft's AI", OPTIONS, |s, v| s.agent_sending_pause(v))
            .params(r#"{"on"?: bool (true: every message it writes is asked; none: switch)}"#),
        // Deleting for good: agents are asked first.
        CommandSpec::new("loop.delete", "Delete a loop", WHERE, |s, v| s.loop_delete(v)).params(r#"{"loop": string (done or failed)}"#).asks().ai_asks(),
    ]
}
