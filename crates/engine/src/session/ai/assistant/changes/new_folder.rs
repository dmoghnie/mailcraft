//! `create_folder`: a mail folder the assistant proposes, made only once the person approves
//! it; and the moves into it proposed with it (in the same reply, or by the same script). Such a
//! move is checked against the folder as it's proposed, made after it once approved, and
//! refused, nothing moved, when the folder isn't there by then (declined, or it failed). A rule
//! moving mail to it (`new_rule.rs`) names it as a move does.

use mailcraft_model::{AiToolCall, Folder, FolderRole};

use super::*;

/// The tool's name.
pub(in crate::session::ai::assistant) const CREATE_FOLDER: &str = "create_folder";
/// The longest name a folder is given, in characters: as long as `child_path` takes.
const NAME_MOST: usize = 200;

/// When a change is checked, beside the folders proposed with it that wait for the person: as
/// it's proposed, when those count as there; or approved, to be made, when only the folders
/// that are there count, and those proposed only say which folder a name means.
pub(super) struct Checked {
    planned: Vec<NewFolder>,
    making: bool,
}

impl Checked {
    pub(super) fn proposing(planned: Vec<NewFolder>) -> Self {
        Checked { planned, making: false }
    }

    pub(super) fn making(planned: Vec<NewFolder>) -> Self {
        Checked { planned, making: true }
    }

    /// Whether the change is checked approved, to be made, when only what's there counts.
    pub(super) fn to_make(&self) -> bool {
        self.making
    }

    /// Whether folder `path` of `account` is proposed beside the change, as it's proposed.
    fn proposed(&self, account: &str, path: &str) -> bool {
        !self.making && self.planned.iter().any(|f| f.account == account && f.path == path)
    }

    /// The paths of the folders proposed in `account` called `name`, wherever they go.
    fn called<'a>(&'a self, account: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.planned.iter().filter(move |f| f.account == account && f.name == name).map(|f| f.path.as_str())
    }
}

/// A folder to make, checked: its account, the folder it goes in (`None`: at the top), its name
/// and the path it will have.
#[derive(Clone)]
pub(in crate::session::ai::assistant) struct NewFolder {
    account: String,
    parent: Option<String>,
    name: String,
    path: String,
}

impl NewFolder {
    /// What it does, in a line for its card.
    pub(super) fn what(&self, s: &Session) -> Phrase {
        match &self.parent {
            Some(p) => {
                let within = folder_part(s, &self.account, p);
                phrase!("New folder “{name}” in {folder}", name = self.name.as_str(), folder = within)
            }
            None => phrase!("New folder “{name}” in account {account}", name = self.name.as_str(), account = self.account.as_str()),
        }
    }
}

/// How folder `path` of `account` reads on a card: its name, as the folder pane shows it, also
/// while it's only proposed (`Café` of `INBOX.Caf&AOk-`, never the server's path).
pub(super) fn folder_shown(s: &Session, account: &str, path: &str) -> String {
    s.folder(account, path)
        .map_or_else(|| Folder { path: path.to_string(), delimiter: s.delimiter(account), ..Folder::default() }.display_name(), Folder::display_name)
}

/// Folder `path` of `account` in a card's line, for the window to name it as its folders pane
/// does: a special folder's name its server gives, as it is (data); any other by the name
/// `folder_shown` gives, which the window says in its language where it's MailCraft's own
/// ("Inbox", "Sent Items"). Passed as data, "New folder … in Inbox" stayed English.
pub(super) fn folder_part(s: &Session, account: &str, path: &str) -> Part {
    match s.folder(account, path).and_then(Folder::server_name) {
        Some(server) => Part::Text(server.to_string()),
        None => Part::Folder(folder_shown(s, account, path)),
    }
}

/// How folder `path` of `account` reads on a rule's card, as Home › Rules shows it: with the
/// folders it's in (`Clients › Receipts`), so a rule moving mail to one of two folders of one
/// name, or changed from one to the other, says which.
/// (Home › Rules names the account's root folder too: `Inbox › Receipts` of `INBOX.Receipts`.)
pub(super) fn folder_path_shown(s: &Session, account: &str, path: &str) -> String {
    let Some(d) = s.folder(account, path).map_or_else(|| s.delimiter(account), |f| f.delimiter) else {
        return folder_shown(s, account, path);
    };
    let mut at = String::new();
    let mut shown = Vec::new();
    for (i, part) in path.split(d).enumerate() {
        if i > 0 {
            at.push(d);
        }
        at.push_str(part);
        shown.push(folder_shown(s, account, &at));
    }
    shown.join(" › ")
}

/// The order changes approved together are made in: new folders first, so a move into one, or
/// a rule moving mail to one, finds it there; then rules added and changed, then the other
/// changes; moves and deletes last, as the window's own changes (a message's id says its
/// folder, so a change after its move would find it gone).
pub(in crate::session::ai::assistant) fn made_order(tool: &str) -> u8 {
    match tool {
        CREATE_FOLDER => 0,
        ADD_RULE | CHANGE_RULE => 1,
        "move_messages" | "delete_messages" => 3,
        _ => 2,
    }
}

/// `calls`, each with its place among them, in the order they're made as they come: new folders
/// first, so a move proposed beside one, even before it, is checked against it.
pub(in crate::session::ai::assistant) fn folders_first(calls: &[AiToolCall]) -> Vec<(usize, &AiToolCall)> {
    let mut order: Vec<(usize, &AiToolCall)> = calls.iter().enumerate().collect();
    order.sort_by_key(|(_, c)| c.name != CREATE_FOLDER);
    order
}

impl Session {
    /// The folders proposed in `chat` that wait for the person.
    pub(in crate::session::ai::assistant) fn folders_proposed(&self, chat: &Chat) -> Vec<NewFolder> {
        let calls = chat.proposals();
        calls.iter().filter(|c| c.name == CREATE_FOLDER).filter_map(|c| self.folder_planned(&c.input).ok()).collect()
    }

    /// The folder `create_folder` asks for with `input`, checked; why not, for the model.
    pub(super) fn new_folder_of(&mut self, chat: &Chat, input: &Value, checked: &Checked) -> Result<Change, String> {
        // Before anything of the account is looked at: whether it may be is the account's to say.
        if let Some(a) = input.get("account").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty()) {
            self.readable_by(chat, a)?;
        }
        let f = self.folder_planned(input)?;
        self.readable_by(chat, &f.account)?;
        self.import_holds(&f.account).map_err(|e| said(&e))?;
        if let Some(there) = self.folder(&f.account, &f.path) {
            return Err(format!(
                "account {} has a folder “{}” already (its path: {}): move_messages moves mail into it as it is",
                f.account,
                there.display_name(),
                f.path
            ));
        }
        if checked.proposed(&f.account, &f.path) {
            return Err(format!("the folder “{}” is proposed already, beside this", f.name));
        }
        if let Some(p) = &f.parent
            && self.folder(&f.account, p).is_none()
            && !checked.proposed(&f.account, p)
        {
            return Err(format!("account {} has no folder `{}` to make it in: list_folders names them", f.account, short(p)));
        }
        Ok(Change::Folder(f))
    }

    /// Where the folder `input` asks for would be: its account (the one there is, when it
    /// doesn't say), its name, checked, and its path, as `folder.create` would make it.
    fn folder_planned(&self, input: &Value) -> Result<NewFolder, String> {
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let account = self.account_said(input, "the folder is in")?;
        let name = s("name").ok_or("`name` is required: the new folder's name")?;
        if name.chars().count() > NAME_MOST {
            return Err(format!("a folder's name is at most {NAME_MOST} characters"));
        }
        let delimiter = self.delimiter(&account);
        if let Some(c) = name.chars().find(|c| matches!(c, '/' | '\\') || Some(*c) == delimiter) {
            return Err(format!("a folder's name can't hold `{c}`: give the folder it goes in as `parent`"));
        }
        let parent = s("parent").map(|p| self.parent_path(&account, p));
        let within = parent.clone().or_else(|| self.top_parent(&account));
        let path = mailcraft_model::child_path(within.as_deref(), delimiter, name)?;
        Ok(NewFolder { account, parent, name: name.to_string(), path })
    }

    /// The account `input` names, there (the one there is, when it doesn't say): the one `what`
    /// (the folder is in, the rule is for).
    pub(super) fn account_said(&self, input: &Value, what: &str) -> Result<String, String> {
        let said = input.get("account").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let account = match (said, self.accounts.as_slice()) {
            (Some(a), _) => a.to_string(),
            (None, [one]) => one.config.id.clone(),
            (None, []) => return Err("there's no account".into()),
            (None, _) => return Err(format!("`account` is required: the id of the account {what} (list_folders names them)")),
        };
        if self.account(&account).is_none() {
            return Err(format!("there's no account {}", short(&account)));
        }
        Ok(account)
    }

    /// The folder `parent` names in `account`: its path, or its role (inbox, archive…).
    fn parent_path(&self, account: &str, parent: &str) -> String {
        if self.folder(account, parent).is_some() {
            return parent.to_string();
        }
        let role = FolderRole::from_code(parent).filter(|r| *r != FolderRole::Other);
        role.and_then(|r| self.account(account)?.folder(r)).map_or_else(|| parent.to_string(), |f| f.path.clone())
    }

    /// Make folder `f`, approved: what was made.
    pub(super) fn make_folder(&mut self, f: NewFolder) -> Result<String, String> {
        let made = self.create_folder(&f.account, f.parent.as_deref(), &f.name).map_err(|e| said(&e))?;
        let path = made["created"].as_str().unwrap_or(&f.path);
        Ok(format!("Done: folder “{}” made in account {} (its path: {path}).", f.name, f.account))
    }

    /// The path of the folder `folder` names for a move of `keys`, the same in each of their
    /// accounts: one there, or one proposed beside the move while it's proposed (`checked`). A
    /// name alone names, too, the folder `create_folder` makes of it at the top, wherever the
    /// server puts that (`INBOX.Name`), and one proposed beside the move in the folder it goes in.
    pub(super) fn move_folder_of(&self, keys: &[MessageKey], folder: &str, checked: &Checked) -> Result<String, String> {
        let mut to: Option<String> = None;
        for k in keys {
            let path = self.folder_named(&k.account, folder, checked)?.ok_or_else(|| no_folder(&k.account, folder, checked))?;
            match &to {
                Some(t) if *t != path => {
                    return Err(format!("`{}` is another folder in each account: move each account's mail on its own", short(folder)));
                }
                Some(_) => {}
                None => to = Some(path),
            }
        }
        to.ok_or_else(|| "name the messages to move".into())
    }

    /// The folder `folder` names in `account`, if one: one there (or proposed, as `checked`
    /// says), by its path, or by its name alone at the top; or one proposed beside the change,
    /// by its name, wherever it goes, which, approved, must be there by then. Never one of two
    /// it names (the folder `Alerts` outside the account's root folder, and `Mail/Alerts` made
    /// in it), which the person can't tell apart on the card: the mail would go where they
    /// didn't mean it to.
    pub(super) fn folder_named(&self, account: &str, folder: &str, checked: &Checked) -> Result<Option<String>, String> {
        let there = |p: &str| self.folder(account, p).is_some_and(|f| f.selectable) || checked.proposed(account, p);
        let top = mailcraft_model::child_path(self.top_parent(account).as_deref(), self.delimiter(account), folder).ok();
        let mut named: Vec<String> = Vec::new();
        let by_path = [Some(folder.to_string()), top].into_iter().flatten().filter(|p| there(p));
        for p in by_path.chain(checked.called(account, folder).map(str::to_string)) {
            if !named.contains(&p) {
                named.push(p);
            }
        }
        match named.as_slice() {
            [] => Ok(None),
            [one] if there(one) => Ok(Some(one.clone())),
            [_] => Ok(None),
            [one, other, ..] => Err(format!(
                "`{}` names two folders of account {account}: `{}` and `{}`. Give the one meant by its path",
                short(folder),
                short(one),
                short(other)
            )),
        }
    }
}

/// Why a move finds no folder `folder` in `account`.
fn no_folder(account: &str, folder: &str, checked: &Checked) -> String {
    let folder = short(folder);
    if !checked.making {
        return format!(
            "account {account} has no folder `{folder}`: list_folders names them, and create_folder proposes a new one (propose the move beside it)"
        );
    }
    format!(
        "account {account} has no folder `{folder}` (yet): nothing moved. A folder proposed with create_folder is made only once the person approves it"
    )
}

/// How many characters of what the model gave are said back.
pub(super) const SHOWN: usize = 80;

/// What the model gave, at most [`SHOWN`] characters of it, to say back.
pub(super) fn short(text: &str) -> String {
    text.chars().take(SHOWN).collect()
}
