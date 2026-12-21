//! What saving never does: write outside the folder granted (a full path, `..`, through a link),
//! save with no folder granted, in a run arriving mail started, by a helper or under a skill
//! that only reads; nor may an agent grant a folder. And what it costs a question: told only
//! where a folder is granted, loaded when wanted, small.

use super::*;
use crate::HelperOf;

/// The model's call to save `f1` at `path` in folder `id`, and what it was told.
fn save_at(s: &mut Session, q: u64, id: &str, path: &str) -> (u64, AiToolResult) {
    calls(s, q, &[("save_to_folder", json!({"folder": id, "files": [{"file": "f1", "path": path}]}))]);
    told(s)
}

/// Every file in `dir` and below it.
fn everything_in(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() && !e.file_type().unwrap().is_symlink() {
            found.extend(everything_in(&p));
        }
        found.push(p);
    }
    found
}

/// A full path, `..` and a drive are refused before anything is written.
#[test]
fn nothing_is_saved_outside_the_folder_by_its_path() {
    let mut s = ready("saving-outside");
    let dir = folder("outside");
    let inner = dir.join("granted");
    std::fs::create_dir(&inner).unwrap();
    let id = grant(&mut s, &inner, "allowed");
    let (_, mut q) = with_files(&mut s, &["Letter"]);
    let full = dir.join("escaped.csv").to_string_lossy().to_string();
    for path in [full.as_str(), "../escaped.csv", "a/../../escaped.csv", "C:/escaped.csv"] {
        let (next, result) = save_at(&mut s, q, &id, path);
        assert!(result.error, "{path}: {}", result.content);
        q = next;
    }
    assert_eq!(everything_in(&dir), [inner], "nothing written anywhere");
}

/// A link inside the folder, to a folder outside it, is never followed: not as a subfolder,
/// and a link with the file's name keeps its name (the file gets a number), what it points at
/// left alone.
#[cfg(unix)]
#[test]
fn nothing_is_saved_through_a_link() {
    let mut s = ready("saving-links");
    let dir = folder("links");
    let (inner, outside) = (dir.join("granted"), dir.join("elsewhere"));
    std::fs::create_dir(&inner).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, inner.join("out")).unwrap();
    std::os::unix::fs::symlink(outside.join("planted.csv"), inner.join("letter.csv")).unwrap();
    let id = grant(&mut s, &inner, "allowed");
    let (_, q) = with_files(&mut s, &["Letter"]);
    let (q, result) = save_at(&mut s, q, &id, "out/letter.csv");
    assert!(result.error && result.content.contains("is a link"), "{}", result.content);
    let (_, result) = save_at(&mut s, q, &id, "letter.csv");
    assert!(!result.error && result.content.contains("letter (2).csv"), "{}", result.content);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing written outside");
    // A folder granted that became a link is saved into no more.
    let moved = dir.join("moved");
    std::fs::rename(&inner, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &inner).unwrap();
    let placed = disk::place(&inner, &["x.csv".to_string()], b"x", &[]);
    assert!(placed.is_err_and(|why| why.contains("as it was granted")));
}

/// With no folder granted the tool isn't offered, and a call made anyway saves nothing.
#[test]
fn with_no_folder_granted_nothing_is_saved() {
    let mut s = ready("saving-none");
    let (c, q) = with_files(&mut s, &["Letter"]);
    assert!(s.assistant_tool(&c, SAVE_TO_FOLDER).is_none(), "not offered");
    let (_, result) = save_at(&mut s, q, "a1b2c3d4", "letter.csv");
    assert!(result.error && result.content.contains("no folder is granted"), "{}", result.content);
}

/// A run arriving mail started, a helper and a chat under a skill that only reads are never
/// offered it, and a call made anyway saves nothing, even approved from a card.
#[test]
fn never_in_a_mail_started_run_a_helper_or_a_skill_that_only_reads() {
    let mut s = ready("saving-refused");
    let dir = folder("refused");
    let id = grant(&mut s, &dir, "allowed");
    let skill = json!({"name": "Look only", "about": "Reads", "instructions": "Only read.", "tools": "reads"});
    s.run("skill.save", &skill).unwrap();
    let cases: [(&str, fn(&mut Chat)); 3] = [
        ("arriving mail", |c| c.started_by_mail = true),
        ("helper", |c| {
            c.helper = Some(HelperOf { parent: "p".into(), call: "call_0".into(), tools: vec![SAVE_TO_FOLDER.into()], ..HelperOf::default() })
        }),
        ("only reads", |c| c.skill = Some("Look only".into())),
    ];
    for (said, made_so) in cases {
        let (c, q) = with_files(&mut s, &["Letter"]);
        made_so(s.ai.assistant.chats.get_mut(&c).unwrap());
        assert!(s.assistant_tool(&c, SAVE_TO_FOLDER).is_none(), "{said}: not offered");
        let chat = s.ai.assistant.chats.get(&c).unwrap().clone();
        let call =
            AiToolCall { id: "call_9".into(), name: SAVE_TO_FOLDER.into(), input: json!({"folder": id, "files": [{"file": "f1", "path": "x.csv"}]}) };
        let profile = s.prefs.ai.profiles.first().unwrap().clone();
        assert!(matches!(s.tool_call(&mut chat.clone(), &profile, &call), Outcome::Failed { .. }), "{said}");
        assert_eq!(s.save_approved(&chat, &call).0, RunState::Failed, "{said}: not on a card either");
        let _ = q;
        s.take_jobs();
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    assert!(!mail_started_offered(SAVE_TO_FOLDER) && !s.helper_may_have(SAVE_TO_FOLDER));
}

fn mail_started_offered(tool: &str) -> bool {
    crate::session::ai::assistant::exchange::mail_started::offered(tool)
}

/// A kept script calls it as the model does, with the folders granted.
#[test]
fn a_script_saves_as_the_model_does() {
    let mut s = ready("saving-script");
    let p = s.prefs.ai.profiles.first().unwrap().clone();
    let v = json!({"id": p.id, "name": p.name, "api": "openAi", "url": p.endpoint.url, "model": p.endpoint.model, "scripts": true});
    s.run("ai.saveProfile", &v).unwrap();
    let dir = folder("script");
    let id = grant(&mut s, &dir, "allowed");
    let (_, q) = with_files(&mut s, &["Letter"]);
    let script =
        format!("let r = save_to_folder(#{{folder: \"{id}\", files: [#{{file: \"f1\", path: \"by script/letter.csv\"}}]}}); r.saved[0].path");
    calls(&mut s, q, &[("run_script", json!({"script": script}))]);
    let (_, result) = told(&mut s);
    assert!(!result.error && result.content.contains("by script/letter.csv"), "{}", result.content);
    assert!(dir.join("by script/letter.csv").is_file());
}

/// Granting a folder, or letting one save without asking, is the person's alone; an agent may
/// ask to remove one, which only narrows what's written. The settings take only a folder there.
#[test]
fn only_the_person_grants_a_folder() {
    let mut s = ready("saving-grants");
    for id in ["ai.saveFolderAdd", "ai.saveFolderMode"] {
        assert!(s.agent_command(id).unwrap_err().contains("Only the person"), "{id}");
    }
    assert!(s.agent_command("ai.saveFolderRemove").is_ok());
    let dir = folder("grants");
    let id = grant(&mut s, &dir, "allowed");
    assert!(s.run("ai.saveFolderAdd", &json!({"path": dir.to_string_lossy()})).is_err(), "granted once");
    std::fs::write(dir.join("a file"), b"x").unwrap();
    for junk in [json!({}), json!({"path": "relative"}), json!({"path": dir.join("a file").to_string_lossy()}), json!({"path": "/"})] {
        assert!(s.run("ai.saveFolderAdd", &junk).is_err(), "{junk}");
    }
    assert!(s.run("ai.saveFolderMode", &json!({"folder": id, "mode": "always"})).is_err());
    let shown = s.run("ai.saveFolderMode", &json!({"folder": id, "mode": "ask"})).unwrap();
    assert_eq!(shown["folders"][0]["mode"], "ask");
    let shown = s.run("ai.saveFolderRemove", &json!({"folder": id})).unwrap();
    assert_eq!(shown["folders"], json!([]));
    assert!(dir.join("a file").is_file(), "nothing in it touched");
    assert!(s.run("ai.saveFolderRemove", &json!({"folder": id})).is_err());
}

/// Told only where a folder is granted, the tool is loaded when wanted (listed by `load_tools`,
/// not carried by every question), and small; the model is told how files reach the disk.
#[test]
fn the_tool_is_loaded_when_wanted_and_small() {
    let mut s = ready("saving-told");
    let dir = folder("told");
    grant(&mut s, &dir, "ask");
    s.run("assistant.send", &json!({"text": "File my letters"})).unwrap();
    let (_, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name == SAVE_TO_FOLDER), "not in the core");
    let load = asked.tools.iter().find(|t| t.name == "load_tools").unwrap();
    assert!(load.description.contains("- save_to_folder: Save this chat's files into a folder the person granted"), "{}", load.description);
    assert!(asked.system.contains("save_to_folder saves them into the folders the person granted"));
    let t = tool(&s.prefs.ai.save_folders);
    let bytes = t.name.len() + t.description.len() + t.schema.to_string().len();
    assert!(bytes < 1_500, "save_to_folder takes {bytes} bytes");
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    assert!(t.description.contains(&name) && !t.description.contains(&*dir.to_string_lossy()), "the folder's own name, never its path");
}
