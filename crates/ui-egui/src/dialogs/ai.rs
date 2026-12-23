//! AI settings's dialogs: a model added or changed, a script or a skill MailCraft's AI
//! keeps, an MCP server, an automation, the suggestions it made for arriving mail, a memory
//! it keeps, a form an MCP server asks the person to fill in, a secret its scripts use, and an
//! agent made or changed.

use super::*;

mod agent;
mod automation;
mod model;
mod script;

pub use agent::AgentForm;
pub(crate) use agent::proposed_runs_said;
pub(super) use agent::{draw as draw_agent, draw_delete as draw_delete_agent};

pub use automation::AutomationForm;
#[cfg(any(test, feature = "screens"))]
pub(crate) use automation::WhenKind;
pub(super) use automation::draw as draw_automation;
pub(crate) use automation::{A_MONDAY, time_shown};

pub use model::AiModelForm;
pub(super) use model::draw as draw_model;
pub use script::ScriptForm;
pub(super) use script::draw as draw_script;
mod server;
pub use server::ServerForm;
mod skill;
pub(super) use server::draw as draw_server;
pub use skill::SkillForm;
pub(super) use skill::draw as draw_skill;
pub(crate) use skill::skill_said;
mod suggestions;
pub use suggestions::SuggestionsForm;
pub(super) use suggestions::draw as draw_suggestions;

mod spam_found;
pub use spam_found::SpamFoundForm;
pub(super) use spam_found::draw as draw_spam_found;

mod spam_start;
pub use spam_start::SpamCheckForm;
pub(super) use spam_start::draw as draw_spam_start;

mod replies;
pub(super) use replies::draw as draw_replies;
pub(crate) use replies::{listed as replies_listed, with_helpers as reply_with_helpers};

mod memory;
pub use memory::MemoryForm;
pub(crate) use memory::{account_said as memory_account_said, kind_said as memory_kind_said};
pub(super) use memory::{draw as draw_memory, draw_clear as draw_clear_memory};

mod elicit;
pub use elicit::ElicitForm;
#[cfg(test)]
pub(crate) use elicit::Typed as ElicitTyped;
pub(super) use elicit::draw as draw_elicit;
pub(crate) use elicit::{closed as elicit_closed, follow as follow_forms};

mod revoke_browser;
pub(super) use revoke_browser::draw as draw_revoke_browser;

mod secret;
pub(crate) use secret::kind_said as secret_kind_said;
pub use secret::{SecretFor, SecretForm};
pub(super) use secret::{draw as draw_secret, draw_remove as draw_remove_secret};
pub(crate) use suggestions::suggestion_said;
