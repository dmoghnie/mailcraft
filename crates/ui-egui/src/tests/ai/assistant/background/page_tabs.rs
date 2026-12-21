//! Several pages in one chat (fork issue 121): a link opened in a new tab leaves its page as it
//! was, the tabs are reached from the keyboard, the selected tab stays in sight in a narrow
//! pane, a chat's pages and approval come back with it, and Take control acts on its own page.
use super::*;
use egui::accesskit::Role;
use mailcraft_engine::model::{
    AiWork, Job,
    job::{BrowserAction, BrowserPaneAction, BrowserResult},
};
use std::collections::{HashMap, VecDeque};

/// The address a link on a page leads to.
const LINKED: &str = "https://fixture.example/linked";

/// The test's browser: what each page shows, by run, the titles and addresses new pages get,
/// the pages a link was asked of, and the script's own requests.
struct Fixture {
    jobs: Jobs,
    shown: HashMap<u64, (String, String)>,
    fresh: VecDeque<(String, String)>,
    links: Vec<u64>,
    script: Vec<(u64, BrowserAction)>,
    image: String,
}

impl Fixture {
    fn new(app: &mut MailApp, fresh: &[(&str, &str)]) -> Self {
        let jobs = Jobs::default();
        app.backend = Box::new(jobs.clone());
        Self {
            jobs,
            shown: HashMap::new(),
            fresh: fresh.iter().map(|(t, u)| ((*t).to_owned(), (*u).to_owned())).collect(),
            links: Vec::new(),
            script: Vec::new(),
            image: picture(),
        }
    }

    fn frame_of(&self, run: u64) -> serde_json::Value {
        let (title, url) = self.shown.get(&run).cloned().unwrap_or_default();
        json!({"title":title,"url":url,"image":self.image,"width":1024,"height":640})
    }

    /// Answer the pane's browser jobs for a few rounds: a frame of the page each asks of, and a
    /// link's address for Open in new tab.
    fn serve(&mut self, ctx: &egui::Context, app: &mut MailApp) {
        for _ in 0..6 {
            frame(ctx, app, vec![]);
            for job in self.jobs.take() {
                let Job::Ai { work: AiWork::Browser { id, run, action, .. } } = job else { continue };
                let BrowserAction::Pane { input } = action else {
                    self.script.push((id, action));
                    continue;
                };
                let result = match input {
                    BrowserPaneAction::LinkAt { url, .. } => {
                        self.links.push(run);
                        json!({"source":url,"href":LINKED})
                    }
                    BrowserPaneAction::Navigate { url } => {
                        let title = if url == LINKED { "Linked page".to_owned() } else { url.clone() };
                        self.shown.insert(run, (title, url));
                        self.frame_of(run)
                    }
                    _ => {
                        if !self.shown.contains_key(&run) {
                            let page = self.fresh.pop_front().unwrap_or_else(|| (format!("Page {run}"), format!("https://fixture.example/{run}")));
                            self.shown.insert(run, page);
                        }
                        self.frame_of(run)
                    }
                };
                app.session.apply(MailEvent::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(result)) } });
            }
        }
        frame(ctx, app, vec![]);
    }
}

/// A page's picture: a small JPEG, as the browser sends it, in base64.
fn picture() -> String {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(64, 40, image::Rgb([90, 120, 200])).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    let bytes = out.into_inner();
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            text.push(if i <= chunk.len() { char::from(LETTERS[(n >> (18 - 6 * i) & 63) as usize]) } else { '=' });
        }
    }
    text
}

/// The app with pages allowed in chats and the assistant `pane` wide.
fn browsing(name: &str, pane: u32) -> (MailApp, egui::Context) {
    let (mut app, ctx) = ready(name);
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true,"width":pane}));
    (app, ctx)
}

/// What a page's tab says: its title's first 32 characters.
fn tab_name(title: &str) -> String {
    title.chars().take(32).collect()
}

fn node(nodes: &[Named], role: Role, name: &str) -> Option<Named> {
    nodes.iter().find(|n| n.role == role && n.name() == Some(name)).cloned()
}

fn page<'a>(app: &'a MailApp, chat: &str, run: u64) -> &'a mailcraft_engine::BrowserPane {
    app.session.browser_pages(chat).find(|p| p.run_id() == run).unwrap_or_else(|| panic!("page {run} is closed"))
}

fn selected(app: &MailApp, chat: &str) -> u64 {
    app.session.assistant_browser_pane(chat).expect("the chat has a page").run_id()
}

/// The control the keyboard is on: its role and label.
fn focused(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2) -> Option<(Role, String)> {
    let tree = sized_frame(ctx, app, size, vec![]).platform_output.accesskit_update?;
    tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| (n.role(), n.label().unwrap_or_default().to_owned()))
}

/// A key pressed and let go in one frame.
fn press(ctx: &egui::Context, app: &mut MailApp, k: egui::Key, modifiers: egui::Modifiers) {
    let mut up = key(k, modifiers);
    if let egui::Event::Key { pressed, .. } = &mut up {
        *pressed = false;
    }
    frame(ctx, app, vec![key(k, modifiers), up]);
}

/// Tab until the keyboard is on the `role` named `label` (from nowhere, the window's first
/// control: a few dozen presses).
fn tab_to(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2, role: Role, label: &str) {
    let mut seen = Vec::new();
    for _ in 0..120 {
        let on = focused(ctx, app, size);
        if on.as_ref().is_some_and(|(r, l)| *r == role && l == label) {
            return;
        }
        seen.push(on);
        press(ctx, app, egui::Key::Tab, egui::Modifiers::NONE);
    }
    panic!("the keyboard never reached {label}: {seen:?}");
}

fn assert_focus(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2, role: Role, label: &str, when: &str) {
    let on = focused(ctx, app, size);
    assert!(on.as_ref().is_some_and(|(r, l)| *r == role && l == label), "{when}: the keyboard should be on {label}, is on {on:?}");
}

/// A click on the part of the tab named `name` that shows: a page's tab may be cut by the
/// end of its strip.
fn click_tab(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2, name: &str) {
    let tab = node(&named(ctx, app, size), Role::Tab, name).and_then(|n| n.rect).unwrap_or_else(|| panic!("no tab {name}"));
    let room = drawn_text(ctx, app, size).into_iter().find(|d| d.text == name && tab.contains_rect(d.rect)).map_or(tab, |d| d.clip);
    let shown = tab.intersect(room);
    assert!(shown.width() > 8.0, "{name} shows too little to click: {tab:?} in {room:?}");
    click(ctx, app, shown.center());
}

/// How much of the tab named `name` shows, and how much of it could: all of it, or the
/// strip's width when it's wider.
fn tab_shown(drawn: &[Drawn], name: &str) -> Option<(f32, f32)> {
    let d = drawn.iter().find(|d| d.text == name)?;
    Some((d.rect.intersect(d.clip).width().max(0.0), d.rect.width().min(d.clip.width())))
}

/// Open the chat's Browser view and its first page.
fn open_browser(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2, fixture: &mut Fixture) {
    click_tab(ctx, app, size, "Browser");
    fixture.serve(ctx, app);
}

#[test]
fn a_link_opened_in_a_new_tab_leaves_its_page_as_it_was() {
    for (window, pane) in [(1280., 300), (1800., 720)] {
        let size = egui::vec2(window, 900.);
        let _dressed = windows::layout::Dressed::new(size, "en");
        let (mut app, ctx) = browsing(&format!("assistant-page-link-{pane}"), pane);
        let mut fixture = Fixture::new(&mut app, &[("Orchard fruit inventory", "https://fixture.example/inventory")]);
        app.run("assistant.send", json!({"text":"Check the orchard"}));
        let chat = app.ui.assistant.chat.clone().unwrap();
        answers(&mut app, &chat, "Ready", &[]);
        app.ui.assistant.draft = "Remember pears".into();
        open_browser(&ctx, &mut app, size, &mut fixture);
        let first = selected(&app, &chat);

        // An address typed and not opened stays with its page.
        let address = node(&named(&ctx, &mut app, size), Role::TextInput, "Address").expect("the address field");
        click(&ctx, &mut app, address.centre().unwrap());
        press(&ctx, &mut app, egui::Key::A, egui::Modifiers::COMMAND);
        frame(&ctx, &mut app, vec![egui::Event::Text("orchard.example/notes".into())]);
        let was = page(&app, &chat, first).frame.clone();
        let address_of = |app: &mut MailApp| node(&named(&ctx, app, size), Role::TextInput, "Address").and_then(|n| n.value);
        assert_eq!(address_of(&mut app).as_deref(), Some("orchard.example/notes"));

        // Right-click the page's picture, Open in new tab: the link opens beside it.
        let picture = named(&ctx, &mut app, size)
            .into_iter()
            .find(|n| n.label.as_deref() == Some("Browser") && n.role != Role::Tab)
            .expect("the page's picture");
        click_at(&ctx, &mut app, picture.centre().unwrap(), egui::PointerButton::Secondary, egui::Modifiers::NONE);
        click_named(&ctx, &mut app, "Open in new tab");
        fixture.serve(&ctx, &mut app);
        assert_eq!(fixture.links, [first], "the link is asked of the page right-clicked");
        let linked = selected(&app, &chat);
        assert_ne!(linked, first, "the link opens in a page of its own");
        assert_eq!(app.session.browser_pages(&chat).count(), 2);
        assert_eq!(page(&app, &chat, linked).frame.as_ref().and_then(|f| f["url"].as_str()), Some(LINKED));
        assert!(node(&named(&ctx, &mut app, size), Role::Tab, "Linked page").is_some_and(|n| n.selected));

        let unchanged = |app: &mut MailApp, how: &str| {
            assert_eq!(selected(app, &chat), first, "{how}");
            let shown = page(app, &chat, first);
            assert_eq!(shown.frame, was, "{how}: the page's frame");
            assert_eq!(shown.page_title(), Some("Orchard fruit inventory"), "{how}");
            assert_eq!(shown.frame.as_ref().and_then(|f| f["url"].as_str()), Some("https://fixture.example/inventory"), "{how}");
            assert_eq!(address_of(app).as_deref(), Some("orchard.example/notes"), "{how}: the address typed");
            assert_eq!(app.ui.assistant.draft, "Remember pears", "{how}: the composer's draft");
        };
        // Back with Ctrl+Tab.
        frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL)]);
        fixture.serve(&ctx, &mut app);
        unchanged(&mut app, "after Ctrl+Tab");
        // And with a click on its tab, from the linked page.
        click_tab(&ctx, &mut app, size, "Linked page");
        fixture.serve(&ctx, &mut app);
        assert_eq!(selected(&app, &chat), linked, "{pane}");
        click_tab(&ctx, &mut app, size, "Orchard fruit inventory");
        fixture.serve(&ctx, &mut app);
        unchanged(&mut app, "after a click on its tab");
    }
}

#[test]
fn the_tabs_are_reached_and_closed_from_the_keyboard() {
    for (window, pane) in [(1280., 300), (1800., 720)] {
        let size = egui::vec2(window, 900.);
        let _dressed = windows::layout::Dressed::new(size, "en");
        let (mut app, ctx) = browsing(&format!("assistant-page-keys-{pane}"), pane);
        let (one, two) = ("Orchard fruit inventory", "Orchard delivery schedule");
        let mut fixture = Fixture::new(&mut app, &[(one, "https://fixture.example/one"), (two, "https://fixture.example/two")]);
        app.run("assistant.send", json!({"text":"Check the orchard"}));
        let chat = app.ui.assistant.chat.clone().unwrap();
        answers(&mut app, &chat, "Ready", &[]);

        // Browser, tabbed to from the window's start, Enter.
        tab_to(&ctx, &mut app, size, Role::Tab, "Browser");
        press(&ctx, &mut app, egui::Key::Enter, egui::Modifiers::NONE);
        fixture.serve(&ctx, &mut app);
        let first = selected(&app, &chat);
        // New tab, on from there.
        tab_to(&ctx, &mut app, size, Role::Button, "New tab");
        press(&ctx, &mut app, egui::Key::Enter, egui::Modifiers::NONE);
        fixture.serve(&ctx, &mut app);
        let second = selected(&app, &chat);
        assert_ne!(first, second);
        assert_focus(&ctx, &mut app, size, Role::Tab, two, "after New tab");
        // The other page's tab with Ctrl+Tab.
        press(&ctx, &mut app, egui::Key::Tab, egui::Modifiers::CTRL);
        fixture.serve(&ctx, &mut app);
        assert_eq!(selected(&app, &chat), first);
        assert_focus(&ctx, &mut app, size, Role::Tab, one, "after Ctrl+Tab");
        // Close tab: the keyboard goes to the page left, then to the Chat tab.
        tab_to(&ctx, &mut app, size, Role::Button, "Close tab");
        press(&ctx, &mut app, egui::Key::Enter, egui::Modifiers::NONE);
        fixture.serve(&ctx, &mut app);
        assert_eq!(selected(&app, &chat), second);
        assert_focus(&ctx, &mut app, size, Role::Tab, two, "after closing the first page");
        tab_to(&ctx, &mut app, size, Role::Button, "Close tab");
        press(&ctx, &mut app, egui::Key::Enter, egui::Modifiers::NONE);
        fixture.serve(&ctx, &mut app);
        assert!(app.session.assistant_browser_pane(&chat).is_none());
        assert_focus(&ctx, &mut app, size, Role::Tab, "Chat", "after closing the last page");
    }
}

#[test]
fn the_selected_tab_stays_in_sight_among_many_long_ones() {
    let size = egui::vec2(1280., 900.);
    let _dressed = windows::layout::Dressed::new(size, "en");
    let (mut app, ctx) = browsing("assistant-page-overflow", 300);
    let titles = [
        "Orchard fruit inventory for the Monday market",
        "Orchard delivery schedule for the northern route",
        "Invoices for the recent shipment of apples",
        "Payment receipts from the cooperative this month",
    ];
    assert_eq!(titles.len(), mailcraft_engine::model::job::BROWSER_RUNS_MOST, "as many pages as may be open");
    let fresh: Vec<_> = titles.iter().enumerate().map(|(i, t)| (*t, format!("https://fixture.example/{i}"))).collect();
    let fresh: Vec<_> = fresh.iter().map(|(t, u)| (*t, u.as_str())).collect();
    let mut fixture = Fixture::new(&mut app, &fresh);
    app.run("assistant.send", json!({"text":"Check the orchard"}));
    let chat = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &chat, "Ready", &[]);
    open_browser(&ctx, &mut app, size, &mut fixture);
    for _ in 1..titles.len() {
        click_named(&ctx, &mut app, "New tab");
        fixture.serve(&ctx, &mut app);
    }
    // One more is turned down: pages are capped (BROWSER_RUNS_MOST).
    click_named(&ctx, &mut app, "New tab");
    fixture.serve(&ctx, &mut app);
    let runs: Vec<u64> = app.session.browser_pages(&chat).map(|p| p.run_id()).collect();
    assert_eq!(runs.len(), titles.len());
    let title_of = |run: u64| titles[runs.iter().position(|r| *r == run).unwrap()];

    // The selected tab shows as much as the strip has room for; the others don't all fit.
    let check = |app: &mut MailApp, fixture: &mut Fixture, when: &str| {
        fixture.serve(&ctx, app);
        // The strip scrolls to the tab smoothly: let it get there.
        for _ in 0..30 {
            frame(&ctx, app, vec![]);
        }
        let name = tab_name(title_of(selected(app, &chat)));
        let drawn: Vec<Drawn> = drawn_text(&ctx, app, size).into_iter().filter(|d| titles.iter().any(|t| tab_name(t) == d.text)).collect();
        let shown = tab_shown(&drawn, &name);
        assert!(shown.is_some_and(|(seen, room)| seen >= room - 1.0), "{when}: {name} should be in sight: {shown:?} {drawn:?}");
        let whole = drawn.iter().filter(|d| d.clip.contains_rect(d.rect)).count();
        let pages = app.session.browser_pages(&chat).count();
        assert!(whole < pages, "{when}: the {pages} tabs overflow the narrow pane: {drawn:?}");
    };
    check(&mut app, &mut fixture, "the newest page");
    for step in 0..3 {
        frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL)]);
        check(&mut app, &mut fixture, &format!("Ctrl+Tab {step}"));
    }
    frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL | egui::Modifiers::SHIFT)]);
    check(&mut app, &mut fixture, "Ctrl+Shift+Tab");
    click_named(&ctx, &mut app, "Close tab");
    check(&mut app, &mut fixture, "after closing a page in the middle");
    frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL | egui::Modifiers::SHIFT)]);
    check(&mut app, &mut fixture, "Ctrl+Shift+Tab to the last page");
    assert_eq!(selected(&app, &chat), *runs.last().unwrap());
    click_named(&ctx, &mut app, "Close tab");
    check(&mut app, &mut fixture, "after closing the last page");
}

#[test]
fn a_chats_pages_and_approval_come_back_with_it() {
    let size = egui::vec2(1280., 900.);
    let _dressed = windows::layout::Dressed::new(size, "en");
    let (mut app, ctx) = browsing("assistant-page-approval", 300);
    let (one, two) = ("Orchard fruit inventory", "Orchard delivery schedule");
    let mut fixture = Fixture::new(&mut app, &[(one, "https://fixture.example/one"), (two, "https://fixture.example/two")]);
    app.run("assistant.send", json!({"text":"Plan the review"}));
    let a = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &a, "Ready", &[]);
    open_browser(&ctx, &mut app, size, &mut fixture);
    let first = selected(&app, &a);
    click_named(&ctx, &mut app, "New tab");
    fixture.serve(&ctx, &mut app);
    // The first page, not the newest, is the one selected.
    frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL)]);
    fixture.serve(&ctx, &mut app);
    assert_eq!(selected(&app, &a), first);
    app.run("assistant.send", json!({"chat":a,"text":"Add the review"}));
    answers(&mut app, &a, "", &[("add_task", json!({"title":"Review the orchard"}))]);
    app.ui.assistant.draft = "Remember pears".into();
    fixture.serve(&ctx, &mut app);
    let notice = format!("Open in Chat · {}", "Needs your approval");
    assert!(node(&named(&ctx, &mut app, size), Role::Link, &notice).is_some(), "the Browser view says what waits");

    // Chat B, and back.
    app.run("assistant.send", json!({"text":"Read the agenda"}));
    let b = app.ui.assistant.chat.clone().unwrap();
    assert_ne!(a, b);
    answers(&mut app, &b, "Agenda read", &[]);
    fixture.serve(&ctx, &mut app);
    assert_eq!(app.ui.assistant.draft, "");
    app.act(crate::Action::OpenChat(a.clone()));
    fixture.serve(&ctx, &mut app);
    assert_eq!(app.ui.assistant.draft, "Remember pears");
    assert_eq!(selected(&app, &a), first);
    let nodes = named(&ctx, &mut app, size);
    assert!(node(&nodes, Role::Tab, "Browser").is_some_and(|n| n.selected), "the chat's Browser view comes back");
    assert!(node(&nodes, Role::Tab, one).is_some_and(|n| n.selected), "its selected page comes back");
    assert!(node(&nodes, Role::Tab, two).is_some_and(|n| !n.selected));

    // Its approval, from the notice, and approved: the selected page stays.
    click_named(&ctx, &mut app, &notice);
    assert!(has(&texts(&ctx, &mut app), "Needs your approval"));
    click_named(&ctx, &mut app, "Approve");
    assert_eq!(app.session.tasks("Review the orchard").len(), 1);
    assert_eq!(selected(&app, &a), first);
    assert_eq!(app.ui.assistant.draft, "Remember pears");
    open_browser(&ctx, &mut app, size, &mut fixture);
    assert_eq!(selected(&app, &a), first);
    assert!(node(&named(&ctx, &mut app, size), Role::Tab, one).is_some_and(|n| n.selected));
}

#[test]
fn take_control_and_resume_act_on_their_own_page_and_the_box_stays_reachable() {
    let size = egui::vec2(1280., 900.);
    let _dressed = windows::layout::Dressed::new(size, "en");
    let (mut app, ctx) = ready("assistant-page-control");
    let id = app.session.prefs.ai.profiles[0].id.clone();
    app.run("ai.saveProfile", json!({"id":id,"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small","scripts":true}));
    app.run("ai.allow", json!({"account":"sample","reach":"off"}));
    let code = r#"browser(#{action:"navigate",url:"https://proofs.example/list"});
browser(#{action:"click_role",role:"button",name:"Approve proof"});"#;
    app.run("script.save", json!({"name":"check_proof","about":"Approve the proof","code":code}));
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true,"width":300}));
    let mut fixture = Fixture::new(&mut app, &[("Proofs", "https://proofs.example/list"), ("Orchard notes", "https://fixture.example/notes")]);
    app.run("assistant.send", json!({"text":"Approve the proof"}));
    let chat = app.ui.assistant.chat.clone().unwrap();
    frame(&ctx, &mut app, vec![]);
    answers(&mut app, &chat, "", &[("check_proof", json!({}))]);
    fixture.serve(&ctx, &mut app);
    let (navigate, _) = fixture.script.drain(..).find(|(_, a)| a.name() == "navigate").expect("the script navigates");
    app.session.apply(MailEvent::Ai { done: AiDone::Browser { id: navigate, result: BrowserResult(Ok(json!(false))) } });
    fixture.serve(&ctx, &mut app);
    let click_role = fixture.script.iter().find(|(_, a)| a.name() == "click_role").map(|(id, _)| *id).expect("the script waits on its button");
    let driven = selected(&app, &chat);
    assert!(page(&app, &chat, driven).script_active());

    // A page of the person's own beside it has neither control.
    click_named(&ctx, &mut app, "New tab");
    fixture.serve(&ctx, &mut app);
    let own = selected(&app, &chat);
    assert_ne!(own, driven);
    let controls = |app: &mut MailApp| {
        let nodes = named(&ctx, app, size);
        (node(&nodes, Role::Button, "Take control").is_some(), node(&nodes, Role::Button, "Resume script").is_some())
    };
    assert_eq!(controls(&mut app), (false, false), "the person's own page");

    // Take control on the script's page takes only that page.
    frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL)]);
    fixture.serve(&ctx, &mut app);
    assert_eq!(selected(&app, &chat), driven);
    assert_eq!(controls(&mut app), (true, false), "the script's page");
    click_named(&ctx, &mut app, "Take control");
    fixture.serve(&ctx, &mut app);
    assert!(page(&app, &chat, driven).manual);
    assert!(!page(&app, &chat, own).manual);
    assert_eq!(controls(&mut app), (false, true));
    let own_frame = page(&app, &chat, own).frame.clone();
    frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL)]);
    fixture.serve(&ctx, &mut app);
    assert_eq!(selected(&app, &chat), own);
    assert_eq!(controls(&mut app), (false, false), "Resume belongs to the script's page");

    // Model and Send are there under the page.
    let nodes = named(&ctx, &mut app, size);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    // While the chat waits on its script, Send gives way to Steer and Queue.
    for labels in [&["Model"][..], &["Send", "Queue"]] {
        let at = nodes.iter().find(|n| n.role == Role::Button && n.name().is_some_and(|l| labels.contains(&l))).and_then(|n| n.rect);
        assert!(at.is_some_and(|r| window.contains_rect(r)), "{labels:?} is on screen in the Browser view: {at:?}");
    }

    // Back on the script's page, Resume hands it back, there alone.
    frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL)]);
    fixture.serve(&ctx, &mut app);
    assert_eq!(selected(&app, &chat), driven);
    app.session.apply(MailEvent::Ai { done: AiDone::Browser { id: click_role, result: BrowserResult(Ok(json!(true))) } });
    fixture.serve(&ctx, &mut app);
    click_named(&ctx, &mut app, "Resume script");
    fixture.serve(&ctx, &mut app);
    assert!(!page(&app, &chat, driven).manual);
    assert!(!page(&app, &chat, own).manual);
    assert_eq!(page(&app, &chat, own).frame, own_frame);
    assert_eq!(selected(&app, &chat), driven);
}

#[test]
fn model_and_send_stay_reachable_from_the_browser_view() {
    for (window, pane) in [(1280., 300), (1800., 720)] {
        let size = egui::vec2(window, 900.);
        let _dressed = windows::layout::Dressed::new(size, "en");
        let (mut app, ctx) = browsing(&format!("assistant-page-box-{pane}"), pane);
        let mut fixture = Fixture::new(&mut app, &[("Orchard fruit inventory", "https://fixture.example/one")]);
        app.run("assistant.send", json!({"text":"Check the orchard"}));
        let chat = app.ui.assistant.chat.clone().unwrap();
        answers(&mut app, &chat, "Ready", &[]);
        open_browser(&ctx, &mut app, size, &mut fixture);
        click_named(&ctx, &mut app, "New tab");
        fixture.serve(&ctx, &mut app);
        let shown = selected(&app, &chat);
        // Typed in the box under the page, and sent from there: the page stays.
        app.ui.assistant.draft = "What does the page say?".into();
        let nodes = named(&ctx, &mut app, size);
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        for label in ["Model", "Send"] {
            let at = node(&nodes, Role::Button, label).and_then(|n| n.rect);
            assert!(at.is_some_and(|r| window.contains_rect(r)), "{pane}: {label} is on screen in the Browser view: {at:?}");
        }
        click_named(&ctx, &mut app, "Send");
        fixture.serve(&ctx, &mut app);
        let turns = &app.session.ai.assistant.chat(&chat).unwrap().turns;
        assert!(turns.iter().any(|t| t.turn.text == "What does the page say?"), "{pane}: sent from the Browser view");
        assert!(node(&named(&ctx, &mut app, size), Role::Tab, "Browser").is_some_and(|n| n.selected), "{pane}: the Browser view stays");
        assert_eq!(selected(&app, &chat), shown);
    }
}
