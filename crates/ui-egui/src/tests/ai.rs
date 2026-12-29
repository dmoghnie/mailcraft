//! UI tests: MailCraft's AI in the window: its assistant, and the agents let in.

use super::*;

mod agent_proposals;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod agent_scripts;
mod agent_store;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod agent_tables;
mod agent_tasks;
pub(super) mod agents;
mod ai_models;
mod allowed;
mod assistant;
mod browser_readiness;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod channels;
mod deals;
mod loops;
mod memory;
mod moved_in;
mod secrets;
