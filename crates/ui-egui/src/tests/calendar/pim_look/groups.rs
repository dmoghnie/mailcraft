//! Gap 25: a contact group in People: made from the toolbar, its members listed with Remove
//! beside each, people added from the address book as their name is typed, and deleted with
//! Undo; drawn light, dark and in German.

use super::*;

/// The sample's People with a group of Zoe and an address typed in it, picked: its UID.
fn with_group(a: &mut MailApp, ctx: &egui::Context) -> String {
    let made = a.session.run(
        "contactGroup.create",
        &json!({"name": "Film crew", "account": "sample", "contacts": ["zoe@sample.mailcraft"], "addresses": "dee@studio.example"}),
    );
    let uid = made.unwrap()["uid"].as_str().unwrap().to_string();
    a.ui.person = Some(uid.clone());
    frame(ctx, a, vec![]);
    uid
}

fn members(a: &MailApp, uid: &str) -> Vec<String> {
    a.session.contact_group_members(uid).unwrap().into_iter().map(|m| if m.name.is_empty() { m.email } else { m.name }).collect()
}

#[test]
fn a_contact_group_shows_its_members_and_changes_them() {
    let (mut a, ctx) = settled("people-group", "people");
    let uid = with_group(&mut a, &ctx);
    let texts = drawn_strings(&ctx, &mut a, SIZE);
    for said in ["Film crew", "Contact group · 2 members", "Members", "Zoe Park", "dee@studio.example", "Add members"] {
        assert!(texts.iter().any(|t| t == said), "{said}: {texts:?}");
    }
    // Light and dark, and in German.
    for dark in [Some(false), Some(true)] {
        a.ui.dark = dark;
        frame(&ctx, &mut a, vec![]);
    }
    a.ui.dark = None;
    let english = a.ui.language.clone();
    a.ui.language = "de".into();
    let _ = drawn_text(&ctx, &mut a, SIZE);
    let german = drawn_strings(&ctx, &mut a, SIZE);
    a.ui.language = english;
    crate::i18n::set_current(crate::i18n::Lang::EN);
    frame(&ctx, &mut a, vec![]);
    assert!(german.iter().any(|t| t == "Kontaktgruppe · 2 Mitglieder"), "{german:?}");

    // Remove, beside each member.
    click_named(&ctx, &mut a, "Remove Zoe Park from the group");
    assert_eq!(members(&a, &uid), ["dee@studio.example"]);
    // A name typed suggests people of the address book; a click adds one.
    a.ui.group_adding = (uid.clone(), "zoe".into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Add Zoe Park <zoe@studio.example> to the group");
    assert_eq!(members(&a, &uid), ["dee@studio.example", "Zoe Park"]);
    assert!(a.ui.group_adding.1.is_empty(), "the box emptied");

    // Deleted from the toolbar, with nothing asked; Undo puts it back.
    click_named(&ctx, &mut a, "Delete");
    assert!(a.ui.dialog.is_none(), "nothing asked");
    assert!(a.session.contact_group_members(&uid).is_none());
    // Said, with Undo in the notice (docs/interface.md, "Ask or undo").
    let said = a.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    assert_eq!(said, "“Film crew” deleted.");
    assert!(a.ui.toast_undo.is_some(), "Undo in the notice");
    a.run("edit.undo", json!({}));
    assert_eq!(members(&a, &uid), ["dee@studio.example", "Zoe Park"]);
}

#[test]
fn a_contact_group_is_made_from_the_toolbar_and_picked() {
    let (mut a, ctx) = settled("people-group-new", "people");
    click_named(&ctx, &mut a, "New contact group");
    let Some(Dialog::ContactGroupName { rename: None, name, .. }) = a.ui.dialog.as_mut() else { panic!("its dialog") };
    *name = "Neighbours".into();
    a.act(crate::Action::Submit("contactGroup.create", json!({"name": "Neighbours"})));
    assert!(a.ui.dialog.is_none());
    let uid = a.ui.person.clone().expect("the group made is picked");
    assert!(a.session.find_person(&uid).is_some_and(|p| p.card.is_group() && p.card.name == "Neighbours"));
    let texts = drawn_strings(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t == "No one is in this group yet."), "{texts:?}");
    // Rename, from the group's own button.
    click_named(&ctx, &mut a, "Rename");
    assert!(matches!(a.ui.dialog, Some(Dialog::ContactGroupName { rename: Some(_), .. })));
}

/// What's typed in the box stays when it can't be added (an address mistyped among several),
/// to be put right; what's added leaves the box empty.
#[test]
fn what_cant_be_added_stays_in_the_box() {
    let (mut a, ctx) = settled("people-group-typed", "people");
    let uid = with_group(&mut a, &ctx);
    let typed = "Ana <ana@studio.example>; ben at studio";
    a.ui.group_adding = (uid.clone(), typed.into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Add");
    assert_eq!(a.ui.group_adding.1, typed, "kept, to be put right");
    assert_eq!(members(&a, &uid), ["Zoe Park", "dee@studio.example"]);
    a.ui.group_adding.1 = "Ana <ana@studio.example>; ben@studio.example".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Add");
    assert!(a.ui.group_adding.1.is_empty(), "the box emptied");
    assert_eq!(members(&a, &uid), ["Zoe Park", "dee@studio.example", "ana@studio.example", "ben@studio.example"]);
}

/// A group of more members than one changed here holds says why one isn't taken out, rather
/// than nothing happening.
#[test]
fn a_group_too_large_to_change_says_so() {
    let (mut a, ctx) = settled("people-group-large", "people");
    let uid = with_group(&mut a, &ctx);
    let many = (0..=mailcraft_engine::model::vcard::MEMBERS_MAX).map(|i| format!("MEMBER:mailto:p{i}@studio.example"));
    for p in a.session.pim.values_mut() {
        p.cards.iter_mut().filter(|c| c.card.uid == uid).for_each(|c| c.card.extra.extend(many.clone()));
    }
    a.act(crate::Action::Run("contactGroup.remove", json!({"uid": uid, "addresses": ["dee@studio.example"]})));
    let said = a.session.notices.last().filter(|n| n.error).map(|n| n.text.clone()).unwrap_or_default();
    assert!(said.contains("more than"), "{said:?}");
}
