//! Gap 26 against the fake EWS server: a rule made in Outlook that forwards, redirects, replies
//! with a saved message, has exceptions and looks at the body, importance and size opens as
//! MailCraft's own; an edit goes back with every part MailCraft doesn't show as it came, and one
//! that can't leave those parts so is refused.

use mailcraft_model::organize::{Importance, KEPT_REPLY, ServerExtras};

use super::*;

/// A rule as Outlook makes it: words in the body, high importance, a size, a condition MailCraft
/// doesn't show (sent only to me); an exception on the subject, one it doesn't show (on the
/// categories); forwarding to a person named in the directory and to an outside address,
/// redirecting, a reply with a saved message, a copy to a folder, stopping there.
const OUTLOOKS: &str = "<t:Rule xmlns:t=\"t\"><t:DisplayName>Big ones</t:DisplayName><t:Priority>3</t:Priority><t:IsEnabled>true</t:IsEnabled>\
     <t:Conditions><t:ContainsBodyStrings><t:String>contract</t:String></t:ContainsBodyStrings><t:Importance>High</t:Importance>\
     <t:SentOnlyToMe>true</t:SentOnlyToMe><t:WithinSizeRange><t:MinimumSize>100</t:MinimumSize></t:WithinSizeRange></t:Conditions>\
     <t:Exceptions><t:Categories><t:String>Personal</t:String></t:Categories><t:ContainsSubjectStrings><t:String>draft</t:String></t:ContainsSubjectStrings></t:Exceptions>\
     <t:Actions><t:CopyToFolder><t:DistinguishedFolderId Id=\"drafts\"/></t:CopyToFolder>\
     <t:ForwardToRecipients><t:Address><t:Name>Legal Team</t:Name><t:EmailAddress>/o=Contoso/ou=Exchange/cn=Recipients/cn=legal</t:EmailAddress><t:RoutingType>EX</t:RoutingType><t:MailboxType>PublicDL</t:MailboxType></t:Address>\
     <t:Address><t:Name>Me at home</t:Name><t:EmailAddress>me@home.example</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Address></t:ForwardToRecipients>\
     <t:RedirectToRecipients><t:Address><t:EmailAddress>assistant@contoso.example</t:EmailAddress></t:Address></t:RedirectToRecipients>\
     <t:ServerReplyWithMessage><t:ItemId Id=\"TEMPLATE\" ChangeKey=\"CK\"/></t:ServerReplyWithMessage>\
     <t:StopProcessingRules>true</t:StopProcessingRules></t:Actions></t:Rule>";

/// The rule called `name` as the server has it now, and as it's read here.
fn both(m: &mut Mailbox, name: &str) -> (crate::ews::El, ServerRule) {
    let rules = read(m);
    (kept(m, name), rules.rules.iter().find(|r| r.name == name).cloned().expect(name))
}

/// A part of the rule on the server, as it wrote it: `section`'s element `name`.
fn part(rule: &crate::ews::El, section: &str, name: &str) -> String {
    rule.child(section).and_then(|s| s.child(name)).map(|e| e.write("t")).expect(name)
}

/// Read, it's MailCraft's own with what's beside: the body, importance and size among its
/// conditions; its exception, forwards and redirect beside; the parts MailCraft doesn't show
/// named.
#[test]
fn a_rule_that_forwards_and_has_exceptions_opens_with_all_of_it_said() {
    let mut m = mailbox("gap26-read", false);
    m.data.lock().unwrap().add_rule(OUTLOOKS);
    let (_, r) = both(&mut m, "Big ones");
    let rule = r.rule.clone().expect("MailCraft's own");
    assert_eq!(
        rule.filter,
        Condition::all(vec![
            Condition::Preview { value: "contract".into(), op: TextOp::Contains },
            Condition::Importance { value: Importance::High },
            Condition::Larger { kb: 100 },
        ])
    );
    assert!(rule.actions.is_empty() && rule.stop);
    assert_eq!(r.extras.except, [Condition::subject("draft")]);
    assert_eq!(r.extras.forward_to, ["Legal Team", "me@home.example"], "a directory's person by name, another by address");
    assert_eq!(r.extras.redirect_to, ["assistant@contoso.example"]);
    assert_eq!(r.extras.kept, ["SentOnlyToMe", "Categories", "CopyToFolder", KEPT_REPLY]);
}

/// Changed here (its body's word, an exception added, an outside forward dropped and another
/// typed): each part MailCraft doesn't show goes back as the server wrote it, the person it
/// still forwards to as they came, in the schema's order; read again, it's as changed.
#[test]
fn a_rule_changed_here_keeps_what_mailcraft_does_not_show() {
    let mut m = mailbox("gap26-change", false);
    m.data.lock().unwrap().add_rule(OUTLOOKS);
    let (before, was) = both(&mut m, "Big ones");
    let mut rule = was.rule.clone().unwrap();
    rule.filter = Condition::all(vec![
        Condition::Preview { value: "agreement".into(), op: TextOp::Contains },
        Condition::Importance { value: Importance::High },
        Condition::Larger { kb: 100 },
    ]);
    let extras = ServerExtras {
        except: vec![Condition::subject("draft"), Condition::from("newsletter")],
        forward_to: vec!["Legal Team".into(), "me@phone.example".into()],
        ..was.extras.clone()
    };
    let now = ServerRule { rule: Some(rule.clone()), extras: extras.clone(), ..was.clone() };
    let (after, error) = set(&mut m, vec![ServerRuleOp::Set { was, now }], false);
    assert_eq!(error, None);
    let on_server = kept(&m, "Big ones");
    for (section, name) in [
        ("Conditions", "SentOnlyToMe"),
        ("Conditions", "WithinSizeRange"),
        ("Exceptions", "Categories"),
        ("Actions", "CopyToFolder"),
        ("Actions", "RedirectToRecipients"),
        ("Actions", "ServerReplyWithMessage"),
    ] {
        assert_eq!(part(&on_server, section, name), part(&before, section, name), "{name} as it was");
    }
    let forward = part(&on_server, "Actions", "ForwardToRecipients");
    assert!(
        forward.contains("<t:MailboxType>PublicDL</t:MailboxType>") && forward.contains("me@phone.example") && !forward.contains("home"),
        "{forward}"
    );
    let order: Vec<&str> = on_server.child("Actions").unwrap().kids.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(order, ["CopyToFolder", "ForwardToRecipients", "RedirectToRecipients", "ServerReplyWithMessage", "StopProcessingRules"]);
    let order: Vec<&str> = on_server.child("Exceptions").unwrap().kids.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(order, ["Categories", "ContainsSenderStrings", "ContainsSubjectStrings"]);
    let back = after.unwrap().rules.into_iter().find(|r| r.name == "Big ones").unwrap();
    assert_eq!(back.rule.map(|r| r.filter), Some(rule.filter));
    assert_eq!((back.extras.except, back.extras.forward_to), (vec![Condition::from("newsletter"), Condition::subject("draft")], extras.forward_to));
}

/// A rule whose importance MailCraft doesn't show (normal), and a word of the subject.
const NORMAL: &str = "<t:Rule xmlns:t=\"t\"><t:DisplayName>Plain</t:DisplayName><t:Priority>4</t:Priority><t:IsEnabled>true</t:IsEnabled>\
     <t:Conditions><t:ContainsSubjectStrings><t:String>report</t:String></t:ContainsSubjectStrings><t:Importance>Normal</t:Importance></t:Conditions>\
     <t:Actions><t:MarkAsRead>true</t:MarkAsRead></t:Actions></t:Rule>";

/// Changes that can't leave what MailCraft doesn't show as it was are refused, and the rule on
/// the server stays as it was: a condition of a kind it keeps as it is (an importance), a
/// forward to what isn't an address, a person no longer named as the server names them.
#[test]
fn a_change_that_would_change_what_is_kept_is_refused() {
    let mut m = mailbox("gap26-refused", false);
    {
        let mut d = m.data.lock().unwrap();
        d.add_rule(OUTLOOKS);
        d.add_rule(NORMAL);
    }
    let (before, was) = both(&mut m, "Big ones");
    let (plain_before, plain) = both(&mut m, "Plain");
    assert_eq!(plain.extras.kept, ["Importance"]);
    let updates = m.data.lock().unwrap().rule_updates;
    // Unchanged, it's written as it came.
    let written = crate::ews::rule_written_over(&was, was.rule.as_ref().unwrap(), &was.extras).unwrap();
    let sections =
        |r: &crate::ews::El| ["Conditions", "Exceptions", "Actions"].iter().filter_map(|n| r.child(n)).map(|s| s.write("t")).collect::<String>();
    assert_eq!(written, sections(&before));

    let mut high = plain.rule.clone().unwrap();
    high.filter = Condition::all(vec![Condition::subject("report"), Condition::Importance { value: Importance::High }]);
    let now = ServerRule { rule: Some(high), ..plain.clone() };
    let (_, error) = set(&mut m, vec![ServerRuleOp::Set { was: plain, now }], false);
    assert!(error.is_some_and(|e| e.contains("doesn't show")), "an importance beside the one kept");

    let typo = ServerExtras { forward_to: vec!["Legal Team".into(), "me at home".into()], ..was.extras.clone() };
    let now = ServerRule { extras: typo, ..was.clone() };
    let (_, error) = set(&mut m, vec![ServerRuleOp::Set { was: was.clone(), now }], false);
    assert!(error.as_deref().is_some_and(|e| e.contains("“me at home”")), "not an address: {error:?}");

    let renamed = ServerExtras { forward_to: vec!["Legal".into()], ..was.extras.clone() };
    let e = crate::ews::rule_written_over(&was, was.rule.as_ref().unwrap(), &renamed).unwrap_err().to_string();
    assert!(e.contains("“Legal”"), "{e}");

    assert_eq!(m.data.lock().unwrap().rule_updates, updates, "nothing sent");
    assert_eq!(kept(&m, "Big ones").write("t"), before.write("t"));
    assert_eq!(kept(&m, "Plain").write("t"), plain_before.write("t"));
}
