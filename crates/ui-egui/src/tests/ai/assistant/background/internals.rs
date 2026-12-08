//! A page a script drives: its tab's mark, the connection mark, the driving strip, and the
//! internals panel under the page in the narrow pane and beside it in the expanded assistant,
//! in light, dark and German.
use super::*;
use egui::accesskit::Role;
use mailcraft_engine::model::{
    AiWork, Job,
    job::{BrowserAction, BrowserPaneAction, BrowserResult},
};

const PAGE: &str = "https://proofs.example/list";

/// What the browser watched once the panel opened.
fn watched() -> serde_json::Value {
    json!({"on":true,
        "network":[{"seq":1,"method":"GET","host":"proofs.example","path":"/list","status":200,"size":2048},
                   {"seq":2,"method":"GET","host":"tracker.example","path":"/pixel","failed":true,"blocked":true}],
        "console":[{"level":"error","text":"Proof widget failed to load"}]})
}

/// Answer the pane's own browser jobs with a frame of `url`; give back the script's and the
/// pane's inputs seen.
fn settle(app: &mut MailApp, ctx: &egui::Context, jobs: &Jobs, url: &str) -> (Vec<(u64, BrowserAction)>, Vec<BrowserPaneAction>) {
    let (mut script, mut pane) = (Vec::new(), Vec::new());
    // A request the window makes while another is out waits its turn: answer a few rounds.
    for _ in 0..4 {
        frame(ctx, app, vec![]);
        for job in jobs.take() {
            match job {
                Job::Ai { work: AiWork::Browser { id, action: BrowserAction::Pane { input }, .. } } => {
                    let mut shown = json!({"image":"","url":url,"title":"Proofs","width":1024,"height":640});
                    if matches!(input, BrowserPaneAction::Inspect { on: true }) {
                        shown["inspect"] = watched();
                    }
                    app.session.apply(MailEvent::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(shown)) } });
                    pane.push(input);
                }
                Job::Ai { work: AiWork::Browser { id, action, .. } } => script.push((id, action)),
                _ => {}
            }
        }
    }
    frame(ctx, app, vec![]);
    (script, pane)
}

/// Ask, as a screen reader does, for `action` on the button it names `label`, wherever it
/// is scrolled to.
fn ask(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2, label: &str, action: egui::accesskit::Action) {
    use egui::accesskit::{ActionRequest, TreeId};
    let tree = sized_frame(ctx, app, size, vec![]).platform_output.accesskit_update.unwrap();
    let id = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(label)).map(|(id, _)| *id).unwrap();
    frame(ctx, app, vec![egui::Event::AccessKitActionRequest(ActionRequest { action, target_node: id, target_tree: TreeId::ROOT, data: None })]);
    frame(ctx, app, vec![]);
}

fn press_for_screen_reader(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2, label: &str) {
    ask(ctx, app, size, label, egui::accesskit::Action::Click);
}

fn focus(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2, label: &str) {
    ask(ctx, app, size, label, egui::accesskit::Action::Focus);
}

fn node<'a>(nodes: &'a [Named], role: Role, name: &str) -> Option<&'a Named> {
    nodes.iter().find(|n| n.role == role && n.name() == Some(name))
}

#[test]
fn a_driven_page_shows_who_drives_it_and_its_internals_narrow_and_wide() {
    for (language, dark) in [("en", false), ("en", true), ("de", false)] {
        for wide in [false, true] {
            let size = if wide { egui::vec2(1800., 900.) } else { egui::vec2(1280., 1000.) };
            let _dressed = windows::layout::Dressed::new(size, language);
            let (mut app, ctx) = ready(&format!("browser-internals-{language}-{dark}-{wide}"));
            app.ui.dark = Some(dark);
            let id = app.session.prefs.ai.profiles[0].id.clone();
            app.run(
                "ai.saveProfile",
                json!({"id":id,"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small","scripts":true}),
            );
            app.run("ai.allow", json!({"account":"sample","reach":"off"}));
            let code = r#"browser(#{action:"navigate",url:"https://proofs.example/list?token=private"});
browser(#{action:"click_role",role:"button",name:"Approve proof"});"#;
            app.run("script.save", json!({"name":"check_proof","about":"Approve the proof","code":code}));
            app.run("ai.scriptWeb", json!({"on":true}));
            app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
            app.run("assistant.pane", json!({"on":true,"width":300}));
            app.ui.assistant.expanded = wide;
            let jobs = Jobs::default();
            app.backend = Box::new(jobs.clone());
            app.run("assistant.send", json!({"text":"Approve the proof"}));
            let chat = app.ui.assistant.chat.clone().unwrap();
            frame(&ctx, &mut app, vec![]);
            answers(&mut app, &chat, "", &[("check_proof", json!({}))]);
            let (script, _) = settle(&mut app, &ctx, &jobs, PAGE);
            let navigate = script.iter().find(|(_, a)| a.name() == "navigate").map(|(id, _)| *id).expect("the script navigates");
            app.session.apply(MailEvent::Ai { done: AiDone::Browser { id: navigate, result: BrowserResult(Ok(json!(false))) } });
            let (script, _) = settle(&mut app, &ctx, &jobs, PAGE);
            assert!(script.iter().any(|(_, a)| a.name() == "click_role"), "the script waits on its button");

            // The tab, the address bar and the strip say a script drives the page.
            let nodes = named(&ctx, &mut app, size);
            let tab = format!("Proofs · {}", tl!("Driven by a script"));
            assert!(
                node(&nodes, Role::Tab, &tab).is_some(),
                "the driven tab is marked: {:?}",
                nodes.iter().filter_map(Named::name).collect::<Vec<_>>()
            );
            assert!(node(&nodes, Role::Image, tl!("Secure connection")).is_some());
            assert!(node(&nodes, Role::Button, tl!("Take control")).is_some());
            let shown = texts(&ctx, &mut app);
            assert!(has(&shown, &tf!("Kept script {name} is driving this tab", name = "check_proof")));
            assert!(has(&shown, &tf!("Step {n}", n = "2")));
            assert!(has(&shown, &tf!("Waiting for {target} to be clickable", target = "button 'Approve proof'")));

            // The panel opens from the toolbar and starts watching the page.
            let toggle = node(&nodes, Role::Button, tl!("Internals")).cloned().expect("the panel's switch");
            assert!(!toggle.selected);
            click_named(&ctx, &mut app, tl!("Internals"));
            let (_, inputs) = settle(&mut app, &ctx, &jobs, PAGE);
            assert!(inputs.contains(&BrowserPaneAction::Inspect { on: true }), "{}", inputs.len());
            let nodes = named(&ctx, &mut app, size);
            assert!(node(&nodes, Role::Button, tl!("Internals")).is_some_and(|n| n.selected));
            for view in [tl!("Script steps"), tl!("Network"), tl!("Console")] {
                assert!(node(&nodes, Role::Tab, view).is_some(), "missing view {view}");
            }
            let shown = texts(&ctx, &mut app);
            // The newest step shows: the list keeps to its end.
            assert!(has(&shown, "click_role button 'Approve proof'"), "{shown:?}");
            // Under the page the overview is a view of its own; beside it, it stands over them.
            assert_eq!(node(&nodes, Role::Tab, tl!("Overview")).is_some(), !wide);
            if !wide {
                click_named(&ctx, &mut app, tl!("Overview"));
            }
            let nodes = named(&ctx, &mut app, size);
            assert!(node(&nodes, Role::Button, tl!("Revoke")).is_some());
            // Read as a screen reader has them: under the page the overview scrolls.
            let shown = if wide { texts(&ctx, &mut app) } else { nodes.iter().filter_map(Named::name).map(str::to_owned).collect() };
            for said in [tl!("Temporary"), tl!("Private and temporary"), tl!("Any site not blocked in AI settings"), "check_proof"] {
                assert!(has(&shown, said), "{language} {wide}: missing {said} in {shown:?}");
            }
            // Under the page in the narrow pane, beside it in the expanded assistant.
            let steps = node(&nodes, Role::Tab, tl!("Script steps")).and_then(|n| n.rect).unwrap();
            let address = nodes.iter().find(|n| n.name() == Some(tl!("Address"))).and_then(|n| n.rect).unwrap();
            if wide {
                assert!(steps.left() > address.center().x, "beside the page: {steps:?} {address:?}");
            } else {
                assert!(steps.top() > address.bottom() + 150.0, "under the page: {steps:?} {address:?}");
            }

            // The lists keep to their newest entries and scroll: read them as a screen reader does.
            let read = |app: &mut MailApp| -> Vec<String> { named(&ctx, app, size).iter().filter_map(Named::name).map(str::to_owned).collect() };
            click_named(&ctx, &mut app, tl!("Network"));
            let shown = read(&mut app);
            assert!(has(&shown, "GET 200 proofs.example") && has(&shown, tl!("Blocked")), "{language} {wide}: {shown:?}");
            assert!(has(&shown, tl!("Requests and console messages stay on this computer: never sent to a model, logged or saved.")));
            click_named(&ctx, &mut app, tl!("Console"));
            assert!(has(&read(&mut app), "Proof widget failed to load"));

            // Closing the panel stops the watching; Revoke asks first, then ends the script's page.
            click_named(&ctx, &mut app, tl!("Internals"));
            let (_, inputs) = settle(&mut app, &ctx, &jobs, PAGE);
            assert!(inputs.contains(&BrowserPaneAction::Inspect { on: false }));
            assert_eq!(app.session.assistant_browser_pane(&chat).unwrap().internals().network().len(), 0);
            click_named(&ctx, &mut app, tl!("Internals"));
            settle(&mut app, &ctx, &jobs, PAGE);
            if !wide {
                click_named(&ctx, &mut app, tl!("Overview"));
            }
            press_for_screen_reader(&ctx, &mut app, size, tl!("Revoke"));
            assert!(app.session.assistant_browser_pane(&chat).is_some(), "Revoke can't be undone: it asks first");
            assert!(matches!(&app.ui.dialog, Some(Dialog::RevokeBrowser { script, .. }) if script == "check_proof"));
            let shown = texts(&ctx, &mut app);
            assert!(has(&shown, &tf!("Revoke browser access for {name}?", name = "check_proof")), "{shown:?}");
            press_for_screen_reader(&ctx, &mut app, size, tl!("Cancel"));
            assert!(app.ui.dialog.is_none() && app.session.assistant_browser_pane(&chat).is_some(), "Cancel leaves the page");
            press_for_screen_reader(&ctx, &mut app, size, tl!("Revoke"));
            press_for_screen_reader(&ctx, &mut app, size, tl!("Revoke access"));
            assert!(app.session.assistant_browser_pane(&chat).is_none());
        }
    }
}

#[test]
fn a_page_over_plain_http_says_it_is_not_secure_and_its_owner_drives_it() {
    let size = egui::vec2(1280., 900.);
    let _dressed = windows::layout::Dressed::new(size, "en");
    let (mut app, ctx) = ready("browser-internals-not-secure");
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"agent-browser"}));
    app.run("assistant.pane", json!({"on":true,"width":420}));
    let jobs = Jobs::default();
    app.backend = Box::new(jobs.clone());
    app.run("assistant.send", json!({"text":"Browse"}));
    let chat = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &chat, "Ready", &[]);
    let browser = named(&ctx, &mut app, size).into_iter().find(|n| n.role == Role::Tab && n.name() == Some("Browser")).unwrap();
    click(&ctx, &mut app, browser.centre().unwrap());
    settle(&mut app, &ctx, &jobs, "http://plain.example/");
    let nodes = named(&ctx, &mut app, size);
    assert!(node(&nodes, Role::Tab, "Proofs").is_some(), "a page the person drives has no mark");
    assert!(node(&nodes, Role::Button, "Take control").is_none());
    assert!(has(&texts(&ctx, &mut app), "Not secure"));
    // The panel opens from the keyboard: focus its switch, press Enter.
    focus(&ctx, &mut app, size, "Internals");
    let mut up = key(egui::Key::Enter, egui::Modifiers::NONE);
    if let egui::Event::Key { pressed, .. } = &mut up {
        *pressed = false;
    }
    frame(&ctx, &mut app, vec![key(egui::Key::Enter, egui::Modifiers::NONE), up]);
    settle(&mut app, &ctx, &jobs, "http://plain.example/");
    assert!(node(&named(&ctx, &mut app, size), Role::Button, "Internals").is_some_and(|n| n.selected));
    assert!(has(&texts(&ctx, &mut app), "No browser actions yet"));
    click_named(&ctx, &mut app, "Overview");
    let shown = texts(&ctx, &mut app);
    assert!(has(&shown, "agent-browser") && has(&shown, "You"), "{shown:?}");
    assert!(node(&named(&ctx, &mut app, size), Role::Button, "Revoke").is_none());
}
