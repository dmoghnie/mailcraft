//! The commitments' commands, by id: what each does is the session's
//! (`loops/commitments/commands.rs`).

use super::*;

const WHERE: &str = "Mail › Open loops";
const OPTIONS: &str = "AI settings";

pub(in crate::cmd) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("commitment.list", "List commitments", WHERE, |s, v| s.commitments_listed(v))
            .params(r#"{"state"?: "open" (default) | "done" | "dismissed" | "all", "who"?: "me" | "them" (who owes it; none: both), "account"?: string}"#),
        CommandSpec::new("commitment.confirm", "Confirm a commitment", WHERE, |s, v| s.commitment_confirm(v)).params(r#"{"commitment": string}"#),
        CommandSpec::new("commitment.done", "Mark a commitment done", WHERE, |s, v| s.commitment_done(v)).params(r#"{"commitment": string}"#),
        CommandSpec::new("commitment.reopen", "Open a commitment again", WHERE, |s, v| s.commitment_reopen(v))
            .params(r#"{"commitment": string} (also undoes MailCraft's AI marking it done)"#),
        CommandSpec::new("commitment.dismiss", "Dismiss a commitment", WHERE, |s, v| s.commitment_dismiss(v)).params(r#"{"commitment": string}"#),
        CommandSpec::new("commitment.chase", "Chase a commitment", WHERE, |s, v| s.commitment_chase(v))
            .params(r#"{"commitment": string (one someone else owes)} (an open loop waits for their reply, until its due day ends)"#),
        CommandSpec::new("options.commitments", "Find commitments in an account's mail", OPTIONS, |s, v| s.commitments_option(v)).params(
            r#"{"account": string, "on"?: bool (none: switch)} (its new mail is read by the model for quick decisions, where the account's mail may go to it, for who promised what to whom)"#,
        ),
    ]
}
