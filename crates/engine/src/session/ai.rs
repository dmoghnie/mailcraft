//! MailCraft's own AI: the language models the person sets up, local or a cloud provider's, and
//! the questions the engine asks them. Off until the person adds a model and lets an account's
//! mail go to it; a test sends no mail; what went where is recorded (sizes, never content). The
//! engine words each question and queues it as a [`mailcraft_model::Job::Ai`]; `net` asks.

mod about;
mod asking;
mod assistant;
mod budget;
mod commands;
mod digest;
mod drafting;
mod meaning;
pub mod memory;
mod rewriting;
mod rule_questions;
mod rule_words;
mod scheduling;
mod servers;
mod settings;
mod triage;

use memory::style;

pub(crate) use about::commands as about_commands;
pub use about::{AboutKind, AboutMessage, FactAmount, FactEvent, FactTask, FactTracking, Facts, ai_reads_file, facts_from};
pub(crate) use about::{AttachmentContents, PICTURE_MOST, attachment_contents, picture_type};
pub use asking::{AI_LOG_KEPT, AiLogEntry, AiState, AiTest, server_of as ai_server};
pub(crate) use assistant::assistant_commands;
#[cfg(test)]
pub(crate) use assistant::shape_of;
pub use assistant::{
    ASSISTANT_LINK, ASSISTANT_WIDTH, Assistant, AssistantPane, Automation, AutomationOrigin, AutomationReport, AutomationRun, AutomationWhen,
    Automations, BROWSER_STEPS_MOST, BrowserPane, CHAT_FILES_BYTES_MOST, CHAT_FILES_MOST, COMPACT_AT_FIRST, COMPACT_AT_LEAST, COMPACT_AT_MOST,
    COMPACT_FALL, CONTEXT_AT_FIRST, CONTEXT_AUTO_MOST, CONTEXT_ITEMS_MOST, CONTEXT_QUOTE_MOST, Chat, ChatHead, ChatStanding, ChatSummary, ChatTurn,
    ContextItem, FieldFrom, FieldWhy, Fork, HeldKey, HelperOf, INSTRUCTIONS_MOST, KeptScript, MadeFile, NOTICE_APPROVE_MOST, NextModel,
    PLAN_ITEM_CHARS, PLAN_ITEMS_MOST, Pending, Plan, PlanItem, PlanState, REPLY_SECONDS_LOCAL, REPLY_SECONDS_MOST, REPLY_TOKENS_MOST, Recover,
    ReplyDid, ReplyEnd, ReplyLimit, ReplyProgress, ReplyTrace, ReportProposal, ReportSaid, ReviewItem, ReviewOrigin, RunEnd, RunSkip, RunState,
    RunsIn, SKILLS_MOST, STEPS_MOST, ScriptAgent, ScriptAuthorship, ScriptCreator, ScriptParam, ScriptReview, ScriptStoreCall, Skill, SkillTools,
    TRACE_DAYS, TRACES_MOST, Tail, ToolRun, TraceEnd, TraceTool, assistant_message_link, browser_internals, chrome_step,
};
pub use assistant::{AgentBox, AgentInstance, AgentProposal, AgentRun, AgentState, AgentTrigger, InstanceStanding, RunSaid};
pub use assistant::{ArgShape, StepOutcome, TraceStep};
pub use assistant::{CapStatus, FallbackCause, ModelFallback, RunUsage};
pub use assistant::{
    DOC_FOLDER_FILES_MOST, DOC_TEXT_BYTES_MOST, DOC_WRITES_MOST, DOCUMENTS_MOST, DocFolderStatus, DocKind, DocWrite, DocsNotKept, IndexedDocument,
};
pub use assistant::{DecidedAlone, DecidedTogether, DecisionSkipped};
pub use assistant::{McpFieldError, McpForm, mcp_field_checked, mcp_form_checked};
#[doc(hidden)]
pub use assistant::{run_script_against, script_answer_against};
pub use budget::{
    AI_PURPOSES, AiFeature, AiPrices, AiTokens, BudgetUsed, HISTORY_MONTHS, MONEY_MOST, UsageDay, UsageRange, UsageReport, Used, money_of_text,
    money_said,
};
pub(crate) use commands::commands as ai_commands;
pub(crate) use digest::commands as digest_commands;
pub use digest::{Digest, DigestWhen};
pub(crate) use drafting::commands as drafting_commands;
pub use meaning::MeaningProgress;
#[cfg(test)]
pub(crate) use meaning::{NearestFound, QueryVector};
pub(crate) use memory::commands as memory_commands;
pub(crate) use rewriting::commands as rewriting_commands;
pub use rewriting::{Rewrite, RewriteHow};
pub use rule_words::RuleProposal;
pub(crate) use rule_words::commands as rule_words_commands;
pub(crate) use servers::commands as mcp_server_commands;
pub use servers::{McpSampling, McpServer, ServerTools};
#[doc(hidden)]
pub use settings::credentials_against;
pub use settings::{
    AiPrefs, AiProfile, AiReach, AiSection, AiTask, ChromeFiles, NamedSecret, REPLY_MINUTES_MOST, SAVE_FOLDERS_MOST, SECRET_HOSTS_MOST, SECRETS_MOST,
    STANDING_MOST, SaveFolder, SaveMode, StandingInstructions, local_url as ai_url_is_local, secret_name_ok,
};
pub(crate) use settings::{always_commands, chrome_commands, folder_commands, secret_commands, standing_commands, web_commands};
pub use style::STYLE_MOST;
pub(crate) use style::commands as style_commands;
pub use triage::{SPAM_FOUND_MOST, SpamCheck, SpamCheckState, SpamFound, TriageSuggestion};
pub(crate) use triage::{needs_me_commands, spam_check_commands, triage_commands};
