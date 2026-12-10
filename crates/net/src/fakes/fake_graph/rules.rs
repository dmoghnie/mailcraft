//! The fake's Inbox rules (gap 26): `/me/mailFolders/inbox/messageRules`, listed, made, changed
//! (each section sent replaces the one kept, as Graph's `PATCH` does) and deleted; and a rule
//! saved again in Outlook, with what it does changed.

use super::*;

/// The parts Graph's `messageRulePredicates` and `messageRuleActions` have: anything else the
/// client sends is refused, as Graph refuses a property it doesn't know.
const PREDICATES: [&str; 30] = [
    "bodyContains",
    "bodyOrSubjectContains",
    "categories",
    "fromAddresses",
    "hasAttachments",
    "headerContains",
    "importance",
    "isApprovalRequest",
    "isAutomaticForward",
    "isAutomaticReply",
    "isEncrypted",
    "isMeetingRequest",
    "isMeetingResponse",
    "isNonDeliveryReport",
    "isPermissionControlled",
    "isReadReceipt",
    "isSigned",
    "isVoicemail",
    "messageActionFlag",
    "notSentToMe",
    "recipientContains",
    "senderContains",
    "sensitivity",
    "sentCcMe",
    "sentOnlyToMe",
    "sentToAddresses",
    "sentToMe",
    "sentToOrCcMe",
    "subjectContains",
    "withinSizeRange",
];
const ACTIONS: [&str; 11] = [
    "assignCategories",
    "copyToFolder",
    "delete",
    "forwardAsAttachmentTo",
    "forwardTo",
    "markAsRead",
    "markImportance",
    "moveToFolder",
    "permanentDelete",
    "redirectTo",
    "stopProcessingRules",
];

impl Data {
    /// A rule as another program made it (as Graph gives it, without its id): its id.
    pub fn add_rule(&mut self, mut rule: Value) -> String {
        let id = self.id("RULE");
        rule["id"] = json!(id);
        self.rules.push(rule);
        id
    }

    /// The rule called `name` as the fake keeps it.
    pub fn rule(&self, name: &str) -> Option<&Value> {
        self.rules.iter().find(|r| r["displayName"] == name)
    }

    /// What's wrong with a rule's sections as the client sent them, if anything.
    fn rule_wrong(input: &Value) -> Option<String> {
        for (section, known) in [("conditions", &PREDICATES[..]), ("exceptions", &PREDICATES[..]), ("actions", &ACTIONS[..])] {
            let Some(v) = input.get(section) else { continue };
            let Some(m) = v.as_object() else { return Some(format!("{section} isn't an object")) };
            if let Some(k) = m.keys().find(|k| !known.contains(&k.as_str())) {
                return Some(format!("{section} has no property {k}"));
            }
        }
        input
            .as_object()
            .and_then(|m| m.keys().find(|k| !["displayName", "sequence", "isEnabled", "conditions", "exceptions", "actions"].contains(&k.as_str())))
            .map(|k| format!("a rule has no writable property {k}"))
    }

    pub(super) fn on_rules(&mut self, method: &str, parts: &[&str], input: &Value, path: &str, query: &str, base: &str) -> Answer {
        match (method, parts) {
            ("GET", [_, _, _, _]) => self.page(self.rules.clone(), path, query, base),
            ("POST", [_, _, _, _]) => {
                if let Some(why) = Self::rule_wrong(input) {
                    return self.refuse(why);
                }
                let id = self.add_rule(input.clone());
                self.rule_updates += 1;
                answer(201, self.rules.iter().find(|r| r["id"] == id.as_str()).unwrap_or(&Value::Null))
            }
            ("PATCH", [_, _, _, _, id]) => {
                if let Some(why) = Self::rule_wrong(input) {
                    return self.refuse(why);
                }
                let Some(at) = self.rules.iter().position(|r| r["id"] == *id) else {
                    return error(404, "ErrorItemNotFound", "The rule wasn't found.");
                };
                if let (Some(rule), Some(changes)) = (self.rules[at].as_object_mut(), input.as_object()) {
                    // Each property sent replaces the one kept, a section whole.
                    rule.extend(changes.clone());
                }
                self.rule_updates += 1;
                ok(self.rules[at].clone())
            }
            ("DELETE", [_, _, _, _, id]) => {
                let before = self.rules.len();
                self.rules.retain(|r| r["id"] != *id);
                if self.rules.len() == before {
                    return error(404, "ErrorItemNotFound", "The rule wasn't found.");
                }
                self.rule_updates += 1;
                (204, Vec::new(), "text/plain")
            }
            _ => not_found(),
        }
    }
}
