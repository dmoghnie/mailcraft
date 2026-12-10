//! Calendars' colours chosen here (gap 27), written to the server before its collections are
//! read: each to a calendar the server lists in the calendars' home as one of the user's own that
//! they may change.

use super::*;

/// Most colours written in one sync; the rest wait for the next.
const COLORS_MAX: usize = 20;

impl Run<'_> {
    /// Write the colours asked for. A calendar someone else owns, one the user may only read, or
    /// one that isn't listed keeps its colour on this computer, and that's said; so does one whose
    /// server refused it. Each is tried once.
    pub(super) fn change_calendar_colors(&self, out: &mut DavSync) -> Result<()> {
        let asked: Vec<&(String, String)> = self.pim.colored_calendars.iter().take(COLORS_MAX).collect();
        if asked.is_empty() {
            return Ok(());
        }
        let Some(home) = out.caldav_home.clone().filter(|h| !h.is_empty()) else { return Ok(()) };
        let listed = self.dav.all_collections(Kind::Calendars, &home)?;
        for (id, hex) in asked {
            out.colored_calendars.push((id.clone(), hex.clone()));
            let found = listed.iter().find(|c| &c.href == id);
            // The server's words: on one line, and not too long to say.
            let said: String =
                found.and_then(|c| c.props.get("displayname")).map(|n| n.chars().filter(|c| !c.is_control()).take(100).collect()).unwrap_or_default();
            let name = if said.trim().is_empty() { "A calendar" } else { said.trim() };
            let own = found.is_some_and(|c| holds_events(c) && !c.foreign && c.writable != Some(false) && self.ours(id));
            let done = match (own, mailcraft_model::pim::server_color(hex)) {
                (true, Some(_)) => self
                    .dav
                    .set_calendar_color(id, hex)?
                    .map_err(|s| format!("the server didn't take its colour (HTTP {s}), so it's kept on this computer")),
                _ => Err("it isn't a calendar of yours on the server, so its colour is kept on this computer".to_string()),
            };
            match done {
                Ok(()) => out.colors_written.push(id.clone()),
                Err(why) => out.errors.push(format!("{name}: {why}")),
            }
        }
        Ok(())
    }
}
