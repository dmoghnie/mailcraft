//! What the desktop app alone does, answered in the browser with why: MailCraft's own AI and
//! MCP servers. Kept apart from the backend (which runs only in a browser) so it's tested here.

use mailcraft_engine::model::{AiDone, AiWork, McpDone, McpWork};

/// What MailCraft's own AI says in the browser, where it doesn't ask models yet.
pub(crate) const BROWSER_AI: &str = "MailCraft's own AI works in the desktop app, not yet in the browser";

/// MailCraft's own AI isn't in the browser yet: each question, and each key to keep, is answered
/// with why.
pub(crate) fn browser_ai(work: AiWork) -> Option<AiDone> {
    match work {
        AiWork::Ask { id, .. } => Some(AiDone::Answered { id, answer: None, error: Some(BROWSER_AI.into()) }),
        AiWork::SaveKey { name, .. } => Some(AiDone::KeySaved { name, error: Some(BROWSER_AI.into()) }),
        AiWork::Embed { id, .. } => Some(AiDone::Embedded { id, vectors: Vec::new(), error: Some(BROWSER_AI.into()) }),
        AiWork::Meaning { id, account, .. } => {
            Some(AiDone::Meaning { id, account, embedded: 0, total: 0, sent: 0, finished: true, error: Some(BROWSER_AI.into()) })
        }
        AiWork::MeaningNearest { id, .. } => {
            Some(AiDone::MeaningNearest { id, hits: Vec::new(), counts: Vec::new(), error: Some(BROWSER_AI.into()) })
        }
        AiWork::Limits { profile, endpoint, .. } => Some(AiDone::Limits { profile, endpoint, limits: None, error: Some(BROWSER_AI.into()) }),
        AiWork::ScriptHttp { id, .. } => Some(AiDone::ScriptHttp { id, result: Err("script HTTP requests require the desktop app".into()) }),
        AiWork::WebSearch { id, .. } => Some(AiDone::WebSearched { id, result: Err(BROWSER_AI.into()) }),
        AiWork::WebFetch { id, .. } => Some(AiDone::WebFetched { id, result: Err(BROWSER_AI.into()) }),
        AiWork::ChromeAccept { binding, .. } => Some(AiDone::ChromeConnection { binding, connected: false }),
        AiWork::ChromeAction { id, .. } | AiWork::Browser { id, .. } => {
            Some(AiDone::Browser { id, result: mailcraft_engine::model::job::BrowserResult(Err(BROWSER_AI.into())) })
        }
        // The browser runs no local browser: none to say is ready.
        AiWork::CheckBrowsers { id, .. } => Some(AiDone::BrowsersChecked { id, states: Vec::new() }),
        AiWork::ChromeRefuse { .. }
        | AiWork::ChromeDisconnect { .. }
        | AiWork::ChromeLabel { .. }
        | AiWork::CloseBrowser { .. }
        | AiWork::Cancel { .. } => None,
    }
}

/// MCP servers are reached by the desktop app alone.
pub(crate) fn browser_mcp(work: McpWork) -> Option<McpDone> {
    match work {
        McpWork::List { server, .. } => Some(McpDone::Listed { server, tools: Vec::new(), error: Some(BROWSER_AI.into()) }),
        McpWork::Call { id, .. } => Some(McpDone::Called { id, result: None, error: Some(BROWSER_AI.into()) }),
        McpWork::SignIn { server, .. } => Some(McpDone::SignedIn { server, oauth: None, error: Some(BROWSER_AI.into()) }),
        McpWork::Close { .. } | McpWork::Answer { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Work that waits for an answer gets one saying why, and work that waits for none gets none.
    #[test]
    fn the_desktop_apps_work_is_answered_with_why() {
        let asked = browser_ai(AiWork::Embed { id: 4, endpoint: Default::default(), key: None, texts: vec!["a".into()] });
        assert_eq!(asked, Some(AiDone::Embedded { id: 4, vectors: Vec::new(), error: Some(BROWSER_AI.into()) }));
        assert_eq!(browser_ai(AiWork::Cancel { id: 4 }), None);
        let search = AiWork::MeaningNearest { id: 5, model: "m".into(), vector: vec![1], most: 10, least: 0, accounts: Vec::new() };
        let found = Some(AiDone::MeaningNearest { id: 5, hits: Vec::new(), counts: Vec::new(), error: Some(BROWSER_AI.into()) });
        assert_eq!(browser_ai(search), found, "the browser keeps no vectors to search");
        let signed = browser_mcp(McpWork::SignIn { server: "s".into(), url: "https://s.example".into(), key: "k".into() });
        assert_eq!(signed, Some(McpDone::SignedIn { server: "s".into(), oauth: None, error: Some(BROWSER_AI.into()) }));
        assert_eq!(browser_mcp(McpWork::Close { server: "s".into() }), None);
    }
}
