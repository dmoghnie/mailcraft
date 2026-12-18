//! An answer keeps its sources: what it links that the chat had seen, and the web pages it
//! links, each once; never a link to what the chat didn't see, nor one to anything else. The
//! model is told to cite. Asked about the sample mailbox, the message it came from is cited.

use super::*;

mod web;

#[test]
fn an_answer_about_the_sample_mailbox_keeps_the_message_it_cites() {
    let mut s = ready("assistant-sources");
    let story = id_of(&s, STORYBOARD);
    let name = name_of(&story);
    let c = send(&mut s, None, "When did Zoe send the storyboard?");
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("Say as fact only what the tools showed"), "told to cite: {}", asked.system);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "from:zoe storyboard"}))]);
    let (q, _) = question(&mut s);
    // The message it found (twice), one made up, a web page, and a link to a file.
    let text = format!(
        "Zoe sent [**{STORYBOARD}**](mailcraft:{name}) on Monday; see also [Elsewhere](mailcraft:m0123456789), [the same](mailcraft:{name}), [Zoe's studio](https://studio.example/about) and [a file](file:///etc/passwd)."
    );
    answer(&mut s, q, &text);
    let cited = json!([
        {"label": STORYBOARD, "link": format!("mailcraft:{name}")},
        {"label": "Zoe's studio", "link": "https://studio.example/about"},
    ]);
    let last = |v: &Value| v["chat"]["turns"].as_array().and_then(|t| t.last()).map(|t| t["sources"].clone());
    assert_eq!(last(&chat(&mut s, &c)), Some(cited.clone()));
    // Kept with the chat.
    s.take_jobs();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    assert_eq!(last(&chat(&mut again, &c)), Some(cited));
}

/// What the person pointed at counts as seen; an answer with no links has no sources.
#[test]
fn what_was_pointed_at_is_a_source_and_an_answer_without_links_has_none() {
    let mut s = ready("assistant-sources-pointed");
    let story = id_of(&s, STORYBOARD);
    let name = name_of(&story);
    let c = s.run("assistant.send", &json!({"text": "Sum this up", "context": [{"kind": "message", "id": story}]})).unwrap()["chat"]
        .as_str()
        .unwrap()
        .to_string();
    let (q, _) = question(&mut s);
    answer(&mut s, q, &format!("[The review](mailcraft:{name}) moves to Thursday."));
    let sources = |s: &mut Session| chat(s, &c)["chat"]["turns"].as_array().and_then(|t| t.last()).map(|t| t["sources"].clone());
    assert_eq!(sources(&mut s), Some(json!([{"label": "The review", "link": format!("mailcraft:{name}")}])));
    send(&mut s, Some(&c), "Thanks");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "You're welcome.");
    assert_eq!(sources(&mut s), Some(Value::Null), "none kept");
}
