//! UI tests: what outside agents did is one record, upstream's (`agents-record.json`, File › Info,
//! issue #553). The fork's older activity history beside it is retired: File › Info has no fold
//! for it, and nothing keeps its file any more.

use super::*;

#[test]
fn what_agents_did_is_one_list_with_no_activity_history_beside_it() {
    let (mut a, dir) = app("agents-one-record");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("options.agents", json!({"on": true}));
    let _ = a.agent_request("agents.read", &json!({"tool": "find_people", "args": {"query": "zo"}}));
    let _ = a.agent_request("ui.inspect", &json!({}));
    for what in ["find_people", "inspect"] {
        assert!(a.agents_log().any(|l| l.what == what), "{what} is in the one record");
    }
    // The engine writes what it keeps as the jobs are taken: the retired history isn't of it.
    a.session.take_jobs();
    assert!(!dir.join("agent-activity.json").exists(), "nothing writes the retired history");
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 4000.0));
    for want in ["What AI agents did", "find_people", "inspect"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    assert!(!texts.iter().any(|t| t == "Activity history" || t.starts_with("Keeps the latest ")), "one list alone: {texts:?}");
}
