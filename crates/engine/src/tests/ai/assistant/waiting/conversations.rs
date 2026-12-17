//! Reading more than a message: a whole conversation in order (`read_thread`), and everything
//! with one person (`everything_with`), as plain text, from the mail the chat's model may read
//! alone.

use super::*;

/// The storyboard conversation is read whole, oldest first: Zoe's message, then Sam's answer,
/// each named for the chat to link, its mail in the chat then.
#[test]
fn read_thread_gives_the_conversation_in_order() {
    let mut s = ready("assistant-read-thread");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "What was said about the storyboard review?");
    let (q, asked) = question(&mut s);
    let names: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"read_thread") && names.contains(&"everything_with"), "{names:?}");
    calls(&mut s, q, "", &[("read_thread", json!({"id": story}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(!r.error, "{}", r.content);
    assert!(unfenced(&r.content).starts_with("2 messages in this conversation, oldest first:"), "{}", r.content);
    let zoe = r.content.find("revised frames for scenes 4 to 7").unwrap();
    let sam = r.content.find("small screening room").unwrap();
    assert!(zoe < sam, "oldest first: {}", r.content);
    assert!(r.content.contains(&format!("<message id=\"{}\">", name_of(&story))));
    let v = chat(&mut s, &c);
    assert_eq!(v["chat"]["accounts"], json!(["sample"]));
    assert_eq!(v["chat"]["runs"][0]["what"], format!("Read the conversation “{STORYBOARD}”"));
}

/// A message's conversation can't be read for a model its account's mail may not go to.
#[test]
fn read_thread_reads_only_mail_the_model_may_read() {
    let mut s = ready("assistant-read-thread-refused");
    let story = id_of(&s, STORYBOARD);
    send(&mut s, None, "Read the storyboard conversation");
    let (q, _) = question(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    calls(&mut s, q, "", &[("read_thread", json!({"id": story}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("may not go to"), "{}", r.content);
}

/// Everything with Zoe: her conversations, her file, the meeting she organises and Sam beside
/// her; narrowed by a word; an address that isn't one refused.
#[test]
fn everything_with_gathers_what_was_exchanged_with_someone() {
    let mut s = ready("assistant-everything-with");
    let c = send(&mut s, None, "What have I got going on with Zoe?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("everything_with", json!({"email": "Zoe@Studio.example"})), ("everything_with", json!({"email": "zoe"}))]);
    let (q, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    let r = &results[0].content;
    assert!(!results[0].error, "{r}");
    assert!(unfenced(r).starts_with("Everything with Zoe Park <zoe@studio.example>"), "{r}");
    for part in ["Conversation “Storyboard review on Thursday”", "Kick-off notes", "colour-key.png", "Storyboard review,", "sam@studio.example"] {
        assert!(r.contains(part), "{part}: {r}");
    }
    assert!(results[1].error && results[1].content.contains("must be their address"), "{}", results[1].content);
    // What it listed may be linked.
    let story = id_of(&s, STORYBOARD);
    assert!(chat(&mut s, &c)["chat"]["runs"][0]["messages"].as_array().unwrap().iter().any(|m| m == &json!(story)));
    calls(&mut s, q, "", &[("everything_with", json!({"email": "zoe@studio.example", "query": "kick-off"}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0].content;
    assert!(r.contains("narrowed to “kick-off”") && r.contains("Kick-off notes") && !r.contains("Conversation “Storyboard"), "{r}");
}

/// A contact in an account whose mail the model may not read says nothing of the person:
/// everything with Zoe names her as the mail it may read does, never as that address book has
/// her.
#[test]
fn everything_with_names_no_one_from_an_account_the_model_may_not_read() {
    use mailcraft_model::pim::{LOCAL, StoredCard};
    let mut s = ready("assistant-everything-with-private");
    let home = s.run("account.add", &json!({"email": "riley@home.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("ai.allow", &json!({"account": home, "reach": "off"})).unwrap();
    let zoe = s.people("zoe@studio.example").first().map(|p| p.card.clone()).unwrap();
    let card = mailcraft_model::vcard::Card { uid: "home-zoe".into(), name: "Aunt Zed".into(), ..zoe };
    s.pim_mut(&home).cards.push(StoredCard { book: LOCAL.into(), card, ..Default::default() });
    s.take_jobs();
    send(&mut s, None, "What have I got going on with Zoe?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("everything_with", json!({"email": "zoe@studio.example"}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0].content;
    assert!(unfenced(r).starts_with("Everything with Zoe Park <zoe@studio.example>") && !r.contains("Aunt Zed"), "{r}");
}
