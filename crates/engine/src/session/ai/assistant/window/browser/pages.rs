//! Worker run IDs identify pages. Only the foreground selection changes when the person switches tabs.
use super::BrowserPane;
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub(in crate::session::ai::assistant) struct BrowserPages {
    entries: BTreeMap<u64, (String, BrowserPane)>,
    selected: HashMap<String, u64>,
}

impl BrowserPages {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn active(&self, chat: &str) -> Option<u64> {
        self.selected.get(chat).copied()
    }

    pub(super) fn get(&self, chat: &str) -> Option<&BrowserPane> {
        self.by_id(chat, self.active(chat)?)
    }

    pub(super) fn get_mut(&mut self, chat: &str) -> Option<&mut BrowserPane> {
        self.by_id_mut(chat, self.active(chat)?)
    }

    pub(super) fn by_id(&self, chat: &str, run: u64) -> Option<&BrowserPane> {
        self.entries.get(&run).filter(|(owner, _)| owner == chat).map(|(_, page)| page)
    }

    pub(super) fn by_id_mut(&mut self, chat: &str, run: u64) -> Option<&mut BrowserPane> {
        self.entries.get_mut(&run).filter(|(owner, _)| owner == chat).map(|(_, page)| page)
    }

    pub(super) fn select(&mut self, chat: &str, run: u64) -> bool {
        if self.by_id(chat, run).is_none() {
            return false;
        }
        self.selected.insert(chat.to_owned(), run);
        true
    }

    pub(super) fn insert(&mut self, chat: &str, mut page: BrowserPane, focus: bool) {
        if let Some(active) = self.get(chat) {
            page.group = active.group;
        }
        if focus || !self.selected.contains_key(chat) {
            self.selected.insert(chat.to_owned(), page.run);
        }
        self.entries.insert(page.run, (chat.to_owned(), page));
    }

    pub(super) fn remove(&mut self, chat: &str, run: u64) -> Option<BrowserPane> {
        self.by_id(chat, run)?;
        let (_, page) = self.entries.remove(&run)?;
        if self.active(chat) == Some(run) {
            self.selected.remove(chat);
            if let Some(next) = self.entries.iter().find(|(_, (owner, _))| owner == chat).map(|(id, _)| *id) {
                self.selected.insert(chat.to_owned(), next);
            }
        }
        Some(page)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&String, &BrowserPane)> {
        self.entries.values().map(|(chat, page)| (chat, page))
    }
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut BrowserPane)> {
        self.entries.values_mut().map(|(chat, page)| (&*chat, page))
    }
    pub(in crate::session::ai::assistant) fn values(&self) -> impl Iterator<Item = &BrowserPane> {
        self.entries.values().map(|(_, p)| p)
    }
    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut BrowserPane> {
        self.entries.values_mut().map(|(_, p)| p)
    }
}
