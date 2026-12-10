//! Who takes part in an event: its organizer and guests (`ORGANIZER`, `ATTENDEE`), read from
//! their lines and written back.

use serde::{Deserialize, Serialize};

use super::Line;

/// Someone taking part in an event.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attendee {
    pub email: String,
    #[serde(default)]
    pub name: String,
    /// `NEEDS-ACTION`, `ACCEPTED`, `DECLINED`, `TENTATIVE`…
    #[serde(default)]
    pub partstat: String,
    /// Asked to reply.
    #[serde(default)]
    pub rsvp: bool,
    /// Whom they handed their place to (`DELEGATED-TO`, RFC 5545 §3.2.5; their answer is then
    /// `DELEGATED`, issue #254): the first one named.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub delegated_to: String,
    /// Who handed them their place (`DELEGATED-FROM`, §3.2.4): the first one named.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub delegated_from: String,
    /// What kind of guest (`CUTYPE`, RFC 5545 §3.2.3, issue #293): `ROOM` or `RESOURCE` for a
    /// meeting room or equipment, which its server answers for; empty for a person (`INDIVIDUAL`,
    /// the default).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cutype: String,
    /// Their part in it (`ROLE`, RFC 5545 §3.2.16): [`OPTIONAL`] for a guest whose time needn't
    /// be free, `CHAIR` or `NON-PARTICIPANT` as other apps write them; empty for a required
    /// guest (`REQ-PARTICIPANT`, the default).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
}

/// An optional guest's role (`ROLE=OPT-PARTICIPANT`, RFC 5545 §3.2.16), as Outlook's optional
/// attendees are written.
pub const OPTIONAL: &str = "OPT-PARTICIPANT";

impl Attendee {
    /// A meeting room or equipment (issue #293), not a person.
    pub fn is_room(&self) -> bool {
        is_room_type(&self.cutype)
    }

    /// A guest whose time needn't be free for the meeting (optional, or there for their
    /// information alone): their busy times don't block a time found for it.
    pub fn is_optional(&self) -> bool {
        matches!(self.role.as_str(), OPTIONAL | "NON-PARTICIPANT")
    }
}

/// Whether a calendar user type (`CUTYPE`) is a room's or equipment's.
pub fn is_room_type(cutype: &str) -> bool {
    matches!(cutype, "ROOM" | "RESOURCE")
}

/// A calendar user type as kept: in capitals, letters, digits and `-` alone, at most 30 of them
/// (it's written back into a line); a person's (`INDIVIDUAL`, the default) as none.
pub fn cutype_kept(v: &str) -> String {
    let t: String = v.trim().trim_matches('"').chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(30).collect();
    let t = t.to_ascii_uppercase();
    if t == "INDIVIDUAL" { String::new() } else { t }
}

/// A role as kept: in capitals, letters, digits and `-` alone, at most 30 of them (it's written
/// back into a line); a required guest's (`REQ-PARTICIPANT`, the default) as none.
pub fn role_kept(v: &str) -> String {
    let t: String = v.trim().trim_matches('"').chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(30).collect();
    let t = t.to_ascii_uppercase();
    if t == "REQ-PARTICIPANT" { String::new() } else { t }
}

/// Read a mailbox (`mailto:a@b`) and its name.
pub(super) fn person(l: &Line) -> Attendee {
    let v = l.value.trim();
    let email = v.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map_or(v, |_| v.get(7..).unwrap_or("")).trim().to_string();
    Attendee {
        email,
        name: l.param("CN").map(|n| n.trim_matches('"').to_string()).unwrap_or_default(),
        partstat: l.param("PARTSTAT").map(str::to_ascii_uppercase).unwrap_or_default(),
        rsvp: l.param("RSVP").is_some_and(|r| r.eq_ignore_ascii_case("TRUE")),
        delegated_to: l.param("DELEGATED-TO").map(first_address).unwrap_or_default(),
        delegated_from: l.param("DELEGATED-FROM").map(first_address).unwrap_or_default(),
        cutype: l.param("CUTYPE").map(cutype_kept).unwrap_or_default(),
        role: l.param("ROLE").map(role_kept).unwrap_or_default(),
    }
}

/// The first address of a list of them (`"mailto:a@b","mailto:c@d"`), without its quotes and
/// its `mailto:`.
fn first_address(v: &str) -> String {
    let first = v.split(',').next().unwrap_or_default().trim().trim_matches('"').trim();
    first.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map_or(first, |_| first.get(7..).unwrap_or("")).trim().to_string()
}

pub(super) fn mailbox(prop: &str, a: &Attendee, client: bool) -> String {
    let mut s = prop.to_string();
    if !a.name.is_empty() {
        s.push_str(&format!(";CN=\"{}\"", a.name.replace(['"', '\r', '\n'], "")));
    }
    if !a.partstat.is_empty() {
        s.push_str(&format!(";PARTSTAT={}", a.partstat.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "")));
    }
    if a.rsvp {
        s.push_str(";RSVP=TRUE");
    }
    // A room or equipment (issue #293): its server answers for it.
    let cutype = cutype_kept(&a.cutype);
    if !cutype.is_empty() {
        s.push_str(&format!(";CUTYPE={cutype}"));
    }
    // An optional guest's (or a chair's) part in it.
    let role = role_kept(&a.role);
    if !role.is_empty() {
        s.push_str(&format!(";ROLE={role}"));
    }
    // An address in quotes: what would end the quotes, the line or the value, out.
    let address = |v: &str| v.replace(['"', '\r', '\n', ',', ';', ':'], "");
    if !a.delegated_to.is_empty() {
        s.push_str(&format!(";DELEGATED-TO=\"mailto:{}\"", address(&a.delegated_to)));
    }
    if !a.delegated_from.is_empty() {
        s.push_str(&format!(";DELEGATED-FROM=\"mailto:{}\"", address(&a.delegated_from)));
    }
    if client {
        s.push_str(";SCHEDULE-AGENT=CLIENT");
    }
    s.push_str(&format!(":mailto:{}", a.email.replace(['\r', '\n'], "")));
    s
}
