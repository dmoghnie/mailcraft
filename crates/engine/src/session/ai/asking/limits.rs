//! What a model's server says its model takes in at once (fork issue 146): asked when a profile
//! is saved or tested, and once a run with its first question (a server started again with
//! another setting is followed); kept with the profile ([`AiProfile::limits`]) for the address
//! and model it has, and what MailCraft fits a chat into follows it ([`AiProfile::takes_in`]).

use mailcraft_model::{AiApi, AiEndpoint, ModelLimits};

use super::*;

impl Session {
    /// Ask `profile`'s server what its model takes in: `again`, even when it was asked this run.
    /// Anthropic's API says nothing, and a model MailCraft's AI may not use now isn't asked.
    pub(in crate::session::ai) fn ask_limits(&mut self, profile: &AiProfile, again: bool) {
        if profile.endpoint.api == AiApi::Anthropic || !self.prefs.ai.allows(profile, None) {
            return;
        }
        if !self.ai.limits_asked.insert(profile.id.clone()) && !again {
            return;
        }
        let key = profile.has_key.then(|| profile.id.clone());
        self.jobs.push(Job::Ai { work: AiWork::Limits { profile: profile.id.clone(), endpoint: profile.endpoint.clone(), key } });
    }

    /// What profile `id`'s server said at `endpoint`: kept with the profile while it still has
    /// that address and model, why not said in AI settings.
    pub(super) fn limits_came(&mut self, id: &str, endpoint: &AiEndpoint, limits: Option<ModelLimits>, error: Option<String>) {
        let Some(p) = self.prefs.ai.profiles.iter_mut().find(|p| p.id == id && &p.endpoint == endpoint) else { return };
        match (limits, error) {
            (Some(l), _) => {
                p.limits = Some(l);
                self.ai.limits_errors.remove(id);
            }
            (None, Some(e)) => {
                self.ai.limits_errors.insert(id.to_string(), e);
            }
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests;
