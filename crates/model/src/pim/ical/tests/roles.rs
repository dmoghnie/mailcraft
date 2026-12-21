//! An optional guest (`ROLE=OPT-PARTICIPANT`, RFC 5545 §3.2.16), read and written back as it
//! came, so a time can be found that only the required guests need to be free for.

use super::*;

/// An optional guest, one there for their information and a chair keep their part through a
/// read and a write; a required guest's (`REQ-PARTICIPANT`, the default) isn't written, and a
/// value can't add to the line.
#[test]
fn a_guests_role_reads_and_writes_back() {
    let invite = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:o1\r\nDTSTART:20261016T140000Z\r\nDTEND:20261016T150000Z\r\n\
ORGANIZER;ROLE=CHAIR:mailto:zoe@studio.example\r\n\
ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED:mailto:sam@studio.example\r\n\
ATTENDEE;CN=Ana;ROLE=opt-participant;RSVP=TRUE:mailto:ana@studio.example\r\n\
ATTENDEE;ROLE=NON-PARTICIPANT:mailto:kai@studio.example\r\n\
ATTENDEE:mailto:lee@studio.example\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";
    let e = &parse(invite, 0).events[0];
    let roles: Vec<(&str, bool)> = e.attendees.iter().map(|a| (a.role.as_str(), a.is_optional())).collect();
    assert_eq!(roles, [("", false), (OPTIONAL, true), ("NON-PARTICIPANT", true), ("", false)]);
    assert_eq!(e.organizer.as_ref().map(|o| o.role.as_str()), Some("CHAIR"));
    assert!(e.extra.iter().all(|l| !l.contains("ROLE")), "read, not kept as written: {:?}", e.extra);
    let out = write(std::slice::from_ref(e), Some("REQUEST"), 0).replace("\r\n ", "");
    assert!(out.contains("ATTENDEE;PARTSTAT=ACCEPTED:mailto:sam@studio.example"), "{out}");
    assert!(out.contains("ATTENDEE;CN=\"Ana\";RSVP=TRUE;ROLE=OPT-PARTICIPANT:mailto:ana@studio.example"), "{out}");
    assert!(out.contains("ATTENDEE;ROLE=NON-PARTICIPANT:mailto:kai@studio.example"), "{out}");
    assert!(out.contains("ORGANIZER;ROLE=CHAIR:mailto:zoe@studio.example"), "{out}");
    assert_eq!(parse(&out, 0).events[0].attendees, e.attendees);
    let mut odd = e.clone();
    // Not optional, so that the role written is the one kept (an optional guest's is written as
    // one, issue #429).
    odd.attendees[1].optional = false;
    odd.attendees[1].role = "OPT\r\nATTENDEE:mailto:evil@z;X=\"".into();
    let out = write(std::slice::from_ref(&odd), None, 0).replace("\r\n ", "");
    assert_eq!(out.lines().filter(|l| l.starts_with("ATTENDEE")).count(), 4, "{out}");
    assert!(out.contains("ROLE=OPTATTENDEEMAILTOEVILZX:mailto:ana"), "{out}");
}

/// A meeting kept as JSON (the cache) keeps its optional guests; one kept before roles were
/// read has none.
#[test]
fn a_guests_role_is_kept_in_the_cache() {
    let a = Attendee { email: "ana@studio.example".into(), optional: true, role: OPTIONAL.into(), ..Default::default() };
    let json = serde_json::to_string(&a).unwrap();
    assert_eq!(serde_json::from_str::<Attendee>(&json).unwrap(), a);
    let old: Attendee = serde_json::from_str(r#"{"email":"sam@studio.example"}"#).unwrap();
    assert!(!old.is_optional());
    // Kept with its role alone (before `optional` was kept): optional as its role says.
    let before: Attendee = serde_json::from_str(r#"{"email":"ana@studio.example","role":"OPT-PARTICIPANT"}"#).unwrap();
    assert!(before.is_optional());
    // Made required here, it stays required, its role as read kept.
    let required = Attendee { optional: false, ..before };
    let json = serde_json::to_string(&required).unwrap();
    assert_eq!(serde_json::from_str::<Attendee>(&json).unwrap(), required, "{json}");
    assert!(!serde_json::to_string(&old).unwrap().contains("role"));
}
