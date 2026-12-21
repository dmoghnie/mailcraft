//! What Chrome gave a call, as the model is told it: tabs listed, a page map's items one to a
//! line with their refs, what an action changed (the address and title on approved sites only,
//! new tabs, a download started, the map's items added, changed and removed), several matches
//! by ref, what covers an element (with its close button's ref), a stale ref found again by its
//! role and name, how a wait went. Every part of a page is cut to its size here too: the
//! extension cuts it first, but nothing from a page is taken on trust.

use super::*;

/// The most tabs listed for the model.
const TABS_SAID: usize = 100;
/// The longest name, value or address said of an item, in characters.
const NAME_SAID: usize = 120;
/// The most characters of a page map's lines.
const MAP_SAID: usize = 24_000;
/// The most items a delta or a list of matches says.
const ITEMS_SAID: usize = 60;

fn short(value: &Value, most: usize) -> Option<String> {
    let s = value.as_str()?.chars().filter(|c| !c.is_control()).take(most).collect::<String>();
    (!s.trim().is_empty()).then_some(s)
}

/// One item of a page map: `e5 button "Archive" disabled`.
fn item_line(item: &Value) -> String {
    let mut line = String::new();
    if let Some(r) = item["ref"].as_str().filter(|r| mailcraft_model::job::chrome_ref_ok(r)) {
        line.push_str(r);
        line.push(' ');
    }
    line.push_str(&short(&item["role"], 24).unwrap_or_else(|| "item".into()));
    if let Some(name) = short(&item["name"], NAME_SAID) {
        line.push_str(&format!(" \"{name}\""));
    }
    if let Some(level) = item["level"].as_u64() {
        line.push_str(&format!(" (level {})", level.min(6)));
    }
    if let Some(t) = short(&item["type"], 16).filter(|t| !matches!(t.as_str(), "text" | "checkbox" | "radio" | "search")) {
        line.push_str(&format!(" type={t}"));
    }
    if item["value_hidden"] == true {
        line.push_str(" (a password: its value isn't shown)");
    } else if let Some(v) = short(&item["value"], NAME_SAID) {
        line.push_str(&format!(" value \"{v}\""));
    }
    let states = [
        (item["checked"] == true, " checked"),
        (item["checked"] == false, " not checked"),
        (item["checked"] == "mixed", " partly checked"),
        (item["selected"] == true, " selected"),
        (item["disabled"] == true, " disabled"),
        (item["expanded"] == true, " expanded"),
        (item["expanded"] == false, " collapsed"),
        (item["pressed"] == true, " pressed"),
        (item["focused"] == true, " focused"),
    ];
    for (on, word) in states {
        if on {
            line.push_str(word);
        }
    }
    if let Some(href) = short(&item["href"], NAME_SAID) {
        line.push_str(&format!(" → {href}"));
    }
    line
}

/// Items, one to a line, within `most` characters: the lines and how many didn't fit.
fn item_lines(items: &[Value], most: usize) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut chars = 0usize;
    for (i, item) in items.iter().enumerate() {
        let line = item_line(item);
        chars = chars.saturating_add(line.len() + 1);
        if chars > most {
            return (lines, items.len() - i);
        }
        lines.push(line);
    }
    (lines, 0)
}

/// A ref of the page map, as the extension gave it: nothing else is said as one.
fn ref_of(value: &Value) -> Option<&str> {
    value.as_str().filter(|r| mailcraft_model::job::chrome_ref_ok(r))
}

/// A stale ref the extension found again, by the role and name it was given with (exactly one
/// element had them): which ref it was, and the one it has now, to use from here on.
fn refound_said(value: &Value) -> Option<String> {
    let (from, to) = (ref_of(&value["refound"]["from"])?, ref_of(&value["refound"]["to"])?);
    Some(format!("{from} was re-found as {to}: the page made it anew, and one element has its role and name. Use {to} from here on."))
}

fn map_said(tab: u32, host: &str, value: &Value) -> String {
    let items = value["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    let title = short(&value["title"], 300).map(|t| format!(": “{t}”")).unwrap_or_default();
    let mut out = vec![format!("The page map of tab {tab} ({host}){title}. Act on an item by its ref.")];
    out.extend(refound_said(value));
    if items.is_empty() {
        out.push("Nothing a person can act on is visible: the page may still be loading (chrome_wait), or try mode text.".into());
    }
    let (lines, left) = item_lines(items, MAP_SAID);
    out.extend(lines);
    let more = value["more"].as_u64().unwrap_or(0).saturating_add(left as u64);
    if more > 0 || value["cut"] == true {
        out.push(format!("… {more} more not listed: take one part with `within`, or raise `max`."));
    }
    if let Some(n) = value["frames_skipped"].as_u64().filter(|n| *n > 0) {
        out.push(format!("{n} frames from other sites aren't listed."));
    }
    out.join("\n")
}

/// What an action did, and what changed after it, as the extension found once the page settled.
fn effects_said(op: &ChromeOp, value: &Value, approved: &dyn Fn(&str) -> bool) -> String {
    let at = ref_of(&value["ref"]).map(|r| format!(" {r}")).unwrap_or_default();
    let mut out = vec![match op {
        ChromeOp::Click { .. } => format!("Clicked{at}."),
        ChromeOp::Type { .. } => format!("Typed into{at}. Nothing was submitted."),
        ChromeOp::Select { .. } => format!("Chose the option in{at}."),
        ChromeOp::Key { key, .. } => format!("Pressed {key}{}.", if at.is_empty() { String::new() } else { format!(" on{at}") }),
        _ => match (value["tab"].as_u64(), value["host"].as_str()) {
            (Some(tab), Some(site)) => format!("Tab {tab} is on {site} now. Take chrome_snapshot to see what's on it."),
            (Some(tab), None) => format!("Tab {tab} is on a page MailCraft can't use (not HTTPS)."),
            _ => "Done.".into(),
        },
    }];
    out.extend(refound_said(value));
    let host = value["host"].as_str();
    let mine = host.is_some_and(approved);
    if value["closed"] == true {
        out.push("The tab closed.".into());
    } else if op.acts() && !matches!(op, ChromeOp::OpenTab { .. } | ChromeOp::Navigate { .. }) && value.get("url").is_some() {
        out.push(match host {
            Some(_) if mine => format!("The address is now {}.", short(&value["url"], 2048).unwrap_or_default()),
            Some(site) => format!("The tab went to {site}, not approved in this chat yet: the person approves it when it's used."),
            None => "The tab went to a page MailCraft can't use (not HTTPS).".into(),
        });
    }
    if let Some(title) = short(&value["title"], 300).filter(|_| mine) {
        out.push(format!("The title is now “{title}”."));
    }
    let opened: Vec<String> = value["tabs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .take(10)
        .filter_map(|t| {
            let tab = t["tab"].as_u64()?;
            Some(match t["host"].as_str() {
                Some(site) => format!("tab {tab} ({site})"),
                None => format!("tab {tab} (not one MailCraft can use)"),
            })
        })
        .collect();
    if !opened.is_empty() {
        out.push(format!("New tabs opened: {}.", opened.join(", ")));
    }
    if value["download"] == true {
        out.push("A download started in Chrome: it stays in Chrome's downloads (chrome_download brings a file into this chat).".into());
    }
    if !matches!(op, ChromeOp::OpenTab { .. } | ChromeOp::Navigate { .. }) {
        out.extend(map_changes(&value["map"]));
    }
    out.join("\n")
}

/// What the page map's delta says: nothing when the page is on another site now.
fn map_changes(map: &Value) -> Vec<String> {
    if map.is_null() {
        return Vec::new();
    }
    if map["fresh"] == true {
        return vec!["It's a new page: take chrome_snapshot to see it.".into()];
    }
    if map["same"] == true {
        return vec!["The page map didn't change.".into()];
    }
    let mut out = Vec::new();
    let list = |key: &str| map[key].as_array().map(Vec::as_slice).unwrap_or_default();
    for (key, head) in [("added", "Added to the page map:"), ("changed", "Changed:")] {
        if !list(key).is_empty() {
            out.push(head.to_string());
            out.extend(list(key).iter().take(ITEMS_SAID).map(item_line));
        }
    }
    let removed: Vec<&str> =
        list("removed").iter().filter_map(Value::as_str).filter(|r| mailcraft_model::job::chrome_ref_ok(r)).take(ITEMS_SAID * 2).collect();
    if !removed.is_empty() {
        out.push(format!("Gone from the page (their refs are stale now): {}.", removed.join(", ")));
    }
    if let Some(n) = map["more"].as_u64().filter(|n| *n > 0) {
        out.push(format!("… and {n} more changes: take chrome_snapshot to see the page."));
    }
    out
}

/// What covers an element, as the extension named it: its role in a word (a dialog, else an
/// overlay) with its name, its own ref, and its close button's when it has one.
fn cover_of(value: &Value) -> (String, Option<&str>, Option<&str>) {
    let by = &value["by"];
    let role = short(&by["role"], 24).filter(|r| r.chars().all(|c| c.is_ascii_lowercase())).unwrap_or_else(|| "overlay".into());
    let what = match short(&by["name"], NAME_SAID) {
        Some(name) => format!("{role} \"{name}\""),
        None => role,
    };
    (what, ref_of(&by["ref"]), ref_of(&by["close"]))
}

/// A click something covers, not made: what covers the element, and how to get past it (its
/// close button's ref, else waiting, or a map of it to see what it offers).
fn covered_said(value: &Value) -> String {
    let (what, own, close) = cover_of(value);
    let next = match (close, own) {
        (Some(close), _) => format!("Its close button is {close}: click it, or wait for it to go with chrome_wait, then click again."),
        (None, Some(own)) => {
            format!(
                "No close button was found in it: wait for it to go with chrome_wait, or take chrome_snapshot with `within` {own} to see what it offers."
            )
        }
        (None, None) => "Wait for it to go with chrome_wait, or close it first.".into(),
    };
    format!("Nothing was clicked: the {what} covers the element. {next}")
}

/// What a kept script is told of a click something covers: an error, as it was before the
/// extension named what covers it, with the close button's ref to click and never the page's
/// words. None for any other answer.
pub(super) fn covered_error(value: &Value) -> Option<String> {
    (value["refused"] == "covered").then(|| match cover_of(value).2 {
        Some(close) => format!("Something covers the element (an overlay or a dialog): click its close button, {close}, or wait for it to go."),
        None => "Something covers the element (an overlay or a dialog): wait for it to go, or close it first.".into(),
    })
}

/// Nothing was done: several elements, or options, matched what the call named; something
/// covers the element; or a form wasn't submitted (the person is asked about it, `forms.rs`).
fn refused_said(op: &ChromeOp, value: &Value) -> String {
    if value["refused"] == "form" {
        return "Nothing was submitted: the form is the person's to approve first.".into();
    }
    if value["refused"] == "covered" {
        return covered_said(value);
    }
    if value["refused"] == "several" {
        let matches = value["matches"].as_array().map(Vec::as_slice).unwrap_or_default();
        let count = value["count"].as_u64().unwrap_or(matches.len() as u64);
        let (lines, _) = item_lines(&matches[..matches.len().min(ITEMS_SAID)], MAP_SAID);
        let what = if matches!(op, ChromeOp::Wait { .. }) { "waited for" } else { "done" };
        return format!("Nothing was {what}: {count} elements matched. Give `ref` with one of these:\n{}", lines.join("\n"));
    }
    let options: Vec<String> = value["options"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .take(ITEMS_SAID)
        .filter_map(|o| short(o, NAME_SAID))
        .map(|o| format!("\"{o}\""))
        .collect();
    let why = if value["refused"] == "several_options" { "more than one option matched" } else { "no option matched" };
    format!("Nothing was chosen: {why}. Its options: {}.", options.join(", "))
}

/// What Chrome gave a call, for the model.
pub(super) fn said(op: &ChromeOp, value: &Value, approved: &dyn Fn(&str) -> bool) -> String {
    if value.get("refused").is_some() {
        return refused_said(op, value);
    }
    match op {
        ChromeOp::ListTabs {} => {
            let tabs = value.as_array().map(Vec::as_slice).unwrap_or_default();
            if tabs.is_empty() {
                return "No HTTPS tab is open in the person's Chrome.".into();
            }
            let mut lines = vec!["The HTTPS tabs in the person's Chrome:".to_string()];
            for t in tabs.iter().take(TABS_SAID) {
                let (Some(tab), Some(site)) = (t["tab"].as_u64(), t["host"].as_str()) else { continue };
                let front = if t["active"] == true { " (in front)" } else { "" };
                let title = match t["title"].as_str() {
                    Some(title) if approved(site) => format!(": {}", title.chars().take(300).collect::<String>()),
                    _ => " (its title is shown once the site is approved)".to_string(),
                };
                lines.push(format!("- tab {tab}{front}, {site}{title}"));
            }
            lines.join("\n")
        }
        ChromeOp::Snapshot { tab, host, .. } => map_said(*tab, host, value),
        ChromeOp::Wait { .. } => {
            let seconds = value["waited_ms"].as_u64().unwrap_or(0) as f64 / 1000.0;
            let mut out =
                if value["met"] == true { format!("It came after {seconds:.1} s.") } else { format!("It didn't come within {seconds:.1} s.") };
            match value["host"].as_str() {
                Some(site) if approved(site) => {
                    if let Some(url) = short(&value["url"], 2048) {
                        out.push_str(&format!(" The address is {url}."));
                    }
                }
                Some(site) => out.push_str(&format!(" The tab is on {site} now, not approved in this chat yet.")),
                None => {}
            }
            out
        }
        op if op.acts() => effects_said(op, value, approved),
        ChromeOp::Upload { name, drop, .. } => {
            let into = if *drop { "dropped on the element" } else { "put into the file field" };
            format!("{name} was {into}. Nothing was submitted: click the site's own button to send it, if the person wants that.")
        }
        // Kept in the chat as it came (`files.rs`): never said here.
        ChromeOp::Download { .. } => String::new(),
        _ => value.as_str().unwrap_or_default().to_string(),
    }
}
