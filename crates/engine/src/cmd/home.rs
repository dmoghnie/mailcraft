//! Commands: the Home tab (new, delete, junk, respond, move, tags, categories, rules).

use super::*;

/// What Reply, Reply all and Forward take: nothing but a name for what they act on anyway.
const ANSWERED: &str = r#"{"key"?: string (the message open)}"#;

/// `mail.editSubject`: message `key` (else the one open) given `subject`.
fn edit_subject(s: &mut Session, v: &Value) -> CmdResult {
    let subject = p::req_str(v, "subject")?;
    let key = match v.get("key") {
        Some(_) => parse_key(v).ok_or_else(|| CmdError::Params("`key` is not a message (account:validity:uid:folder)".into()))?,
        None => s.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("no message open".into()))?,
    };
    s.edit_subject(key, subject)
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        // Home › New
        CommandSpec::new("mail.new", "New mail", "Home › New", new_mail).agents_begin(Begins::Given)
            .key("Mod+N")
            .params(r#"{"account"?: string, "to"?: string (who it's to, "Name <address>")}"#)
            .when(has_mail_account),
        // Home › Delete
        CommandSpec::new("mail.delete", "Delete", "Home › Delete", delete).key("Delete / Shift+Delete").params(r#"{"permanent"?: bool}"#).on_selection(has_selection)
            .asks().asks_when(|s, v| s.deletes_for_good(v))
            .undoable(),
        CommandSpec::new("list.rowAction", "A message's own button in the list", "Message list › row", row_action)
            .params(r#"{"key": string, "action": "delete"|"archive"|"flag"|"read"|"pin", "permanent"?: bool (with delete: for good)} (that message alone, what's selected and open kept)"#)
            .asks().asks_when(row_deletes_for_good),
        // A new-mail notification's buttons, on the messages it told of wherever they are.
        CommandSpec::new("notice.act", "Mark read, archive or delete what a notification told of", "Notification", notice_act)
            .params(r#"{"action": "read"|"archive"|"delete", "keys": [string] (the messages' keys)}"#)
        .undoable(),
        CommandSpec::new("notice.open", "Open what a notification told of, to answer it", "Notification", |s, v| {
            let key = parse_key(v).ok_or_else(|| CmdError::Params("`key` is required (account:validity:uid:folder)".into()))?;
            s.open_noticed(&key)
        })
        .params(r#"{"key": string}"#),
        CommandSpec::new("mail.archive", "Archive", "Home › Delete", |s, _| s.move_selection(MoveTarget::Role(FolderRole::Archive)))
            .key("Backspace")
            .on_selection(has_selection)
            .undoable(),
        CommandSpec::new("mail.ignore", "Ignore conversation", "Home › Delete", |s, _| s.ignore_selection()).on_selection(has_selection),
        CommandSpec::new("mail.cleanUp", "Clean up conversation", "Home › Delete › Clean Up", |s, _| {
            let sel = s.selected_shared();
            let keys: Vec<mailcraft_model::MessageKey> = sel.iter().map(|m| m.key.clone()).collect();
            let mut folders: Vec<(String, String)> = sel.iter().map(|m| (m.key.account.clone(), m.key.folder.clone())).collect();
            folders.sort();
            folders.dedup();
            s.clean_up(&folders, Some(&keys))
        })
        .on_selection(has_selection),
        CommandSpec::new("folder.cleanUp", "Clean up folder", "Home › Delete › Clean Up", |s, v| {
            let folders = match p::str(v, "folder") {
                Some(f) => {
                    let account = shown_param(s, v)?;
                    if s.folder(&account, f).is_none() {
                        return Err(CmdError::Params(format!("no folder `{f}`")));
                    }
                    vec![(account, f.to_string())]
                }
                None => match &s.view {
                    View::Folder { account, folder } => vec![(account.clone(), folder.clone())],
                    View::Unified { role } => s.accounts.iter().filter_map(|a| a.folder(*role).map(|f| (a.config.id.clone(), f.path.clone()))).collect(),
                    _ => return Err(CmdError::Disabled("open a folder first".into())),
                },
            };
            s.clean_up(&folders, None)
        })
        .on_shown_account()
        // An agent's, with no folder, cleans up the one shown as it's asked (found in the ninth
        // review: the one shown by the time it was allowed).
        .on_shown_folder()
        .params(r#"{"account"?: string, "folder"?: string (none: the folder on screen)}"#),
        // VIPs: the people whose mail always matters (Focused, the VIP folder, notices).
        CommandSpec::new("people.vip", "Mark as VIP", "Reading pane › Sender", |s, v| s.set_vip(p::str(v, "address"), true))
            .params(r#"{"address"?: string (default: the sender of the first message selected)}"#),
        CommandSpec::new("people.unvip", "Remove from VIPs", "Reading pane › Sender", |s, v| s.set_vip(p::str(v, "address"), false))
            .params(r#"{"address"?: string (default: the sender of the first message selected)}"#),
        CommandSpec::new("people.vips", "VIPs", "Folder pane › Favorites", |s, _| Ok(json!({"vips": s.vips()}))).reads(),
        CommandSpec::new("folder.vip", "VIP", "Folder pane › Favorites", |s, _| s.open_vip_folder())
            .when(|s| s.prefs.vips.is_empty().then_some("no VIPs yet")),
        // Sent mail nobody answered: the Inbox's No answer yet, and a search folder of it.
        CommandSpec::new("mail.noAnswer", "List sent mail nobody answered", "Inbox › No answer yet", |s, _| {
            let found = s.no_answer_now();
            let messages: Vec<Value> = found
                .iter()
                .map(|m| {
                    let to: Vec<String> = m.to.iter().chain(&m.cc).map(ToString::to_string).collect();
                    json!({"key": m.key.to_id(), "subject": m.subject, "to": to, "date": m.date})
                })
                .collect();
            Ok(json!({"messages": messages}))
        })
        .when(|s| (!s.prefs.no_answer).then_some("turned off in File › Options › Mail")),
        CommandSpec::new("mail.noAnswerFollowUp", "Write a follow-up", "Inbox › No answer yet", |s, v| {
            let mut began = s.follow_up_no_answer(&parse_key(v).ok_or_else(|| CmdError::Params("key: a message you sent".into()))?)?;
            // Its text written by MailCraft's AI, as a proposal, where the account's mail may go.
            if p::bool(v, "write") == Some(true) {
                let writing = s.write_follow_up();
                if let Some(o) = began.as_object_mut() {
                    o.insert("writing".into(), json!(writing));
                }
            }
            Ok(began)
        })
        .params(r#"{"key": string (a message you sent), "write"?: bool (MailCraft's AI writes its text too, to put in with compose.useRewrite, where the account's mail may go to a model)} (shows it and begins a reply to all of its recipients)"#),
        CommandSpec::new("mail.noAnswerDismiss", "Dismiss", "Inbox › No answer yet", |s, v| {
            s.dismiss_no_answer(&parse_key(v).ok_or_else(|| CmdError::Params("key: a message you sent".into()))?)
        })
        .params(r#"{"key": string (a message you sent)} (no longer listed under No answer yet, nor found by is:awaiting)"#),
        CommandSpec::new("folder.noAnswer", "No answer yet", "Inbox › No answer yet", |s, _| s.open_no_answer_folder()),
        toggle!("options.noAnswer", "Bring back sent mail nobody answered", "File › Options › Mail", no_answer),
        CommandSpec::new("options.noAnswerDays", "Days before sent mail nobody answered comes back", "File › Options › Mail", |s, v| {
            s.set_no_answer_days(p::u64(v, "days").ok_or_else(|| CmdError::Params("days: a number".into()))?)
        })
        .params(r#"{"days": 1 to 14}"#),
        // A sender's mail in a folder, cleared out in one step (one Undo).
        CommandSpec::new("mail.sweep", "Sweep", "Home › Delete", |s, v| {
            let choice = p::str(v, "choice")
                .and_then(crate::SweepChoice::parse)
                .ok_or_else(|| CmdError::Params("choice: all, allAndLater, keepNewest or olderThan".into()))?;
            s.sweep(parse_key(v), choice)
        })
        .params(r#"{"choice": "all"|"allAndLater"|"keepNewest"|"olderThan", "key"?: string (default: the first message selected)} (its sender's mail in its folder to Deleted Items: all of it; all of it and a rule for what they send later; all but their newest; or what's older than 10 days, now and each day)"#)
        .when(has_selection),
        CommandSpec::new("mail.stopSweep", "Stop sweeping", "Home › Delete › Sweep", |s, v| {
            s.stop_sweep(p::req_str(v, "account")?, p::req_str(v, "folder")?, p::req_str(v, "sender")?)
        })
        .params(r#"{"account": string, "folder": string, "sender": string (an address)} (its mail there is no longer swept each day)"#),
        // What could leave the Inboxes, worked out here: nothing is done until the person chooses.
        CommandSpec::new("mail.cleanupSuggestions", "Clean-up suggestions", "Home › Delete", |s, _| Ok(json!(s.cleanup_read()))).reads(),
        // Sweep's keep-the-newest from a suggestion, whatever is selected (Sweep itself goes by
        // the selection, as the ribbon's button does).
        CommandSpec::new("mail.sweepPile", "Sweep all but the newest", "Home › Delete › Clean-up suggestions", |s, v| {
            let key = parse_key(v).ok_or_else(|| CmdError::Params("`key`: a message of the sender".into()))?;
            s.sweep(Some(key), crate::SweepChoice::KeepNewest)
        })
        .params(r#"{"key": string} (its sender's mail in its folder to Deleted Items, all but their newest, as one Undo)"#)
        .undoable(),
        CommandSpec::new("mail.archiveOld", "Archive old read mail", "Home › Delete", |s, v| s.cleanup_archive(p::req_str(v, "account")?))
            .params(r#"{"account": string} (its Inbox's mail older than 30 days that's been read, isn't flagged or pinned and doesn't need you, to Archive, as one Undo)"#)
            .undoable(),
        CommandSpec::new("mail.junk", "Report junk", "Home › Delete", |s, _| s.move_selection(MoveTarget::Role(FolderRole::Junk)))
            .on_selection(has_selection)
            .undoable(),
        CommandSpec::new("mail.notJunk", "Not junk", "Home › Delete", |s, v| {
            // "Always trust mail from this sender", as Outlook asks.
            if p::bool(v, "always").unwrap_or(false) {
                s.junk_list_selection(JunkList::Safe, false)?;
                return Ok(json!({"trusted": true}));
            }
            s.move_selection(MoveTarget::Role(FolderRole::Inbox))
        })
        .params(r#"{"always"?: bool}"#)
        .on_selection(has_selection)
        // A safe sender's pictures load and their mail stays out of Junk: asked about (found in
        // the seventeenth review: an agent made anyone's, the user's own address among them, safe).
        .asks(),
        // Home › Delete › Junk
        CommandSpec::new("junk.blockSender", "Block sender", "Home › Delete › Junk", |s, _| s.junk_list_selection(JunkList::Blocked, false))
            .on_selection(has_selection)
            // Mail from them goes to Junk in every account (found in the twenty-fifth review:
            // unasked).
            .asks(),
        CommandSpec::new("junk.neverBlockSender", "Never block sender", "Home › Delete › Junk", |s, _| s.junk_list_selection(JunkList::Safe, false))
            .on_selection(has_selection)
            // As `mail.notJunk`'s "always".
            .asks(),
        CommandSpec::new("junk.neverBlockDomain", "Never block sender's domain", "Home › Delete › Junk", |s, _| {
            s.junk_list_selection(JunkList::Safe, true)
        })
        .on_selection(has_selection)
        // As `mail.notJunk`'s "always".
        .asks(),
        CommandSpec::new("junk.lists", "Junk Email options", "Home › Delete › Junk", |s, _| {
            Ok(json!({"blocked": s.prefs.blocked_senders, "safe": s.prefs.safe_senders}))
        })
        .agents_free(READS)
        .reads(),
        CommandSpec::new("junk.edit", "Edit a junk list", "Home › Delete › Junk › Junk Email options", |s, v| {
            let which = match p::req_str(v, "list")? {
                "blocked" => JunkList::Blocked,
                "safe" => JunkList::Safe,
                other => return Err(CmdError::Params(format!("no list `{other}` (blocked or safe)"))),
            };
            let entry = s.set_junk_entry(which, p::req_str(v, "entry")?, p::bool(v, "on").unwrap_or(true))?;
            Ok(json!({"entry": entry, "blocked": s.prefs.blocked_senders, "safe": s.prefs.safe_senders}))
        })
        .params(r#"{"list": "blocked"|"safe", "entry": string (an address or @domain), "on"?: bool}"#)
        // A safe sender's pictures load and their mail stays out of Junk: asked about (found in
        // the seventeenth review: an agent made anyone's, the user's own address among them, safe).
        // So is a blocked one: mail from it goes to Junk in every account (found in the
        // twenty-fifth review: unasked).
        .asks(),
        // Home › Respond
        CommandSpec::new("mail.reply", "Reply", "Home › Respond", |s, _| s.reply_compose(ReplyMode::Reply)).agents_begin(Begins::Answer).on_open_message().params(ANSWERED).key("Mod+R").when(has_reading),
        CommandSpec::new("mail.replyAll", "Reply all", "Home › Respond", |s, _| s.reply_compose(ReplyMode::ReplyAll)).agents_begin(Begins::Answer).on_open_message().params(ANSWERED).key("Mod+Shift+R").when(has_reading),
        CommandSpec::new("mail.forward", "Forward", "Home › Respond", |s, _| s.reply_compose(ReplyMode::Forward)).agents_begin(Begins::Answer).on_open_message().params(ANSWERED).key("Mod+F").when(has_reading),
        CommandSpec::new("mail.forwardAsAttachment", "Forward as attachment", "Reading pane › More", |s, _| s.forward_as_attachment()).agents_begin(Begins::Answer).on_open_message().params(ANSWERED).when(has_reading),
        // Leaving the mailing list a message came from (RFC 2369): never from Junk Email.
        CommandSpec::new("mail.unsubscribe", "Unsubscribe", "Reading pane", |s, v| s.unsubscribe(parse_key(v)))
            .on_open_message_or_named()
            .params(r#"{"key"?: string (a message from a mailing list; default: the one shown)} (sends the message the list asks for from the account, or opens the list's page in the browser)"#)
            .when(has_reading),
        // A message the user sent, as a new one to change or send again as it is.
        CommandSpec::new("mail.sendAgain", "Send again", "Reading pane › More", |s, v| s.send_again(parse_key(v)))
            .on_open_message_or_named()
            .params(r#"{"key"?: string (a message you sent; default: the one shown)}"#)
            .when(has_reading),
        // A reaction (issue #39, RFC 9078): an emoji to the sender and everyone else it went to.
        CommandSpec::new("mail.react", "React", "Reading pane › Reactions", |s, v| s.react(parse_key(v), p::req_str(v, "emoji")?))
            .on_open_message()
            .params(r#"{"emoji": string (👍 ❤️ 🎉 😆 😮 😢, or other emoji), "key"?: string (the message shown)}"#)
            .when(has_reading)
            .asks().ai_asks(),
        // A received message's subject changed, as Outlook's message window lets it be (issue #392).
        CommandSpec::new("mail.editSubject", "Edit subject", "Message › Actions", edit_subject)
            .on_open_message_or_named()
            .params(r#"{"subject": string, "key"?: string (a message; else the one open)}"#)
            .undoable(),
        // Home › Move
        CommandSpec::new("mail.move", "Move to", "Home › Move", move_to)
            .key("Mod+Shift+V")
            .params(r#"{"folder": string, "account"?: string (the folder's account, when it isn't the messages' own)}"#)
            .on_selection(has_selection),
        CommandSpec::new("mail.copy", "Copy to", "Home › Move", copy_to)
            .params(r#"{"folder": string, "account"?: string (the folder's account; else the messages' own)}"#)
            .on_selection(has_selection),
        // Home › Tags
        CommandSpec::new("mail.markRead", "Mark as read", "Home › Tags", |s, _| s.flag_selection(Flag::Seen, Some(true)))
            .key("Mod+Q")
            .on_selection(has_selection)
            .undoable(),
        CommandSpec::new("mail.markUnread", "Mark as unread", "Home › Tags", |s, _| s.flag_selection(Flag::Seen, Some(false)))
            .key("Mod+U")
            .on_selection(has_selection)
            .undoable(),
        CommandSpec::new("mail.toggleRead", "Read / Unread", "Home › Tags", |s, _| s.flag_selection(Flag::Seen, None))
            .on_selection(has_selection)
            .undoable(),
        CommandSpec::new("mail.flag", "Flag / Unflag", "Home › Tags", flag)
            .key("Insert")
            .params(r#"{"on"?: bool, "due"?: "today"|"tomorrow"|"thisWeek"|"nextWeek"|"none"|"YYYY-MM-DD" (Follow Up: flag, due then), "reminder"?: "YYYY-MM-DDTHH:MM"|"none" (Add Reminder: flag, remind then; a day alone at 09:00), "complete"?: true (Mark Complete: unflag, mark it done today; flagging again or "on": false clears that)}"#)
            .on_selection(has_selection)
            .undoable(),
        CommandSpec::new("mail.markAllRead", "Mark all as read", "Folder", mark_all_read)
            .params(r#"{"account"?: string, "folder"?: string} (that folder, all of it; none: the folder on view, or the mail another view lists)"#)
            .when(has_account)
            // An agent's, with no folder, marks the one shown as it's asked (found in the ninth
            // review: the one shown by the time it was allowed).
            .on_shown_folder()
            .undoable(),
        CommandSpec::new("mail.categorize", "Categorize", "Home › Tags", |s, v| s.categorize_selection(p::str(v, "category"), p::str(v, "keyword"), p::bool(v, "on")))
            .params(r#"{"category": string, "on"?: bool} | {"keyword": string (one not in the list, e.g. "$label6"), "on"?: bool}"#)
            .on_selection(has_selection)
            .undoable(),
        CommandSpec::new("mail.pin", "Pin / Unpin", "Home › Tags", |s, v| s.pin_selection(p::bool(v, "on"))).params(r#"{"on"?: bool}"#).on_selection(has_selection),
        CommandSpec::new("mail.noAutoArchive", "Do not AutoArchive", "A message's right-click menu", |s, v| s.keep_from_archive_selection(p::bool(v, "on")))
            .params(r#"{"on"?: bool (none: switch, following the first message)} (marked, AutoArchive and Clean up old items leave the selection where it is, and AutoArchive doesn't move it when it expires)"#)
            .on_selection(has_selection),
        CommandSpec::new("mail.snooze", "Snooze", "Home › Tags", snooze)
            .params(r#"{"preset": "later"|"tomorrow"|"weekend"|"nextWeek"} | {"at": "YYYY-MM-DDTHH:MM" (local; a day alone: 8:00)} | {"until": unix seconds}"#)
            .on_selection(has_selection),
        CommandSpec::new("mail.unsnooze", "Unsnooze", "Home › Tags", |s, _| s.unsnooze_selection()).on_selection(has_selection),
        CommandSpec::new("mail.moveToFocused", "Move to Focused", "Home › Move", |s, _| s.set_focus_for_selection(true)).on_selection(has_selection),
        CommandSpec::new("mail.moveToOther", "Move to Other", "Home › Move", |s, _| s.set_focus_for_selection(false)).on_selection(has_selection),
        CommandSpec::new("mail.moveToGroup", "Always move to a group", "Home › Move", |s, v| {
            let code = p::req_str(v, "group")?;
            let group = crate::InboxGroup::from_code(code)
                .ok_or_else(|| CmdError::Params(format!("`{code}` isn't primary, transactions, updates or promotions")))?;
            s.move_senders_to_group(group)
        })
        .params(r#"{"group": "primary"|"transactions"|"updates"|"promotions"} (the selection's senders, all their mail)"#)
        .when(has_selection),
        // Categories
        CommandSpec::new("category.list", "Categories", "Home › Tags › Categorize", |s, _| {
            Ok(json!(s.prefs.categories.iter().map(|c| json!({"name": c.name, "keyword": c.keyword, "color": c.color})).collect::<Vec<_>>()))
        })
        .agents_free(READS)
        .reads(),
        CommandSpec::new("category.unlisted", "Categories not in the list", "Home › Tags › Categorize › All Categories", |s, _| {
            Ok(json!(
                s.unlisted_keywords()
                    .into_iter()
                    .map(|(k, n)| {
                        let c = Session::unlisted_category(&k);
                        json!({"keyword": k, "name": c.name, "color": c.color, "messages": n})
                    })
                    .collect::<Vec<_>>()
            ))
        }).agents_free(READS),
        CommandSpec::new("category.create", "New category", "Home › Tags › Categorize", |s, v| {
            let at = match v.get("at") {
                None | Some(Value::Null) => None,
                Some(n) => Some(n.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| CmdError::Params("`at` is a place in the list, from 0".into()))?),
            };
            let made = s.add_category(p::req_str(v, "name")?, color(v), p::str(v, "keyword"))?;
            if let Some(at) = at {
                s.place_last_category(at);
            }
            Ok(made)
        })
        .params(r#"{"name": string, "color"?: number, "keyword"?: string (the IMAP keyword, e.g. "$label6"; else made from the name as Thunderbird does), "at"?: number (its place in the list, from 0; default: the end)}"#),
        CommandSpec::new("category.edit", "Edit category", "Home › Tags › Categorize › All Categories", |s, v| {
            s.edit_category(p::req_str(v, "name")?, p::str(v, "newName"), color(v), p::str(v, "keyword"))
        })
        .params(r#"{"name": string, "newName"?: string, "color"?: number, "keyword"?: string}"#),
        CommandSpec::new("category.delete", "Delete category", "Home › Tags › Categorize", |s, v| s.remove_category(p::req_str(v, "name")?))
            .params(r#"{"name": string}"#)
            // What the user set up, gone with no Undo (found in the twenty-third review: unasked).
            .asks(),
        CommandSpec::new("category.export", "Export categories", "Home › Tags › Categorize › All Categories", |s, v| {
            let path = p::req_str(v, "path")?;
            let bytes = s.categories_file()?;
            std::fs::write(path, bytes).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
            Ok(json!({ "categories": s.prefs.categories.len(), "path": path }))
        })
        .params(r#"{"path": string}"#)
        .asks().ai_asks(),
        CommandSpec::new("category.import", "Import categories", "Home › Tags › Categorize › All Categories", |s, v| {
            let path = p::req_str(v, "path")?;
            let bytes = read_capped(path, 1 << 20)?;
            s.import_categories(&bytes)
        })
        .params(r#"{"path": string}"#)
        // It reads a file on this computer: asked about every time, naming it (found in the
        // sixteenth review).
        .asks(),
        // Rules
        CommandSpec::new("rules.list", "Rules", "Home › Rules", |s, _| Ok(json!(s.rules))).agents_free(READS),
        CommandSpec::new("rules.set", "Replace rules", "Home › Rules", |s, v| {
            let rules = v.get("rules").cloned().ok_or_else(|| CmdError::Params("`rules` is required".into()))?;
            let rules = serde_json::from_value(rules).map_err(|e| CmdError::Params(format!("rules: {e}")))?;
            s.set_rules(rules)
        })
        .params(r#"{"rules": [Rule]} (see rules.add)"#)
        // A rule moves, deletes and files mail as it comes: agents are asked each time (found
        // in review), as for each command below that makes, changes or runs one.
        .asks(),
        CommandSpec::new("rules.add", "New rule", "Home › Rules", |s, v| {
            let rule = v.get("rule").cloned().ok_or_else(|| CmdError::Params("`rule` is required".into()))?;
            let rule = serde_json::from_value(rule).map_err(|e| CmdError::Params(format!("rule: {e}")))?;
            let mut rules = s.rules.clone();
            rules.push(rule);
            s.set_rules(rules)
        })
        .asks()
        .params(
            r#"{"rule": {"name": string, "where": Condition, "actions": [{"do": "moveTo", "value": folder} | {"do": "moveToAccount", "value": {"account": string, "folder": string}} (another account's folder) | {"do": "copyTo", "value": {"account"?: string, "folder": string}} | {"do": "moveToRole", "value": "archive"|…} | {"do": "categorize", "value": name} | {"do": "markRead"|"flag"|"pin"|"delete"}], "account"?: string, "stop"?: bool, "enabled"?: bool, "sent"?: bool (on mail you send, as its copy reaches Sent, not mail arriving)}} where a Condition is {"if": "all"|"any", "of": [Condition]} | {"if": "not", "of": Condition} | {"if": "from"|"to"|"subject"|"anyText"|"preview"|"listId", "value": string, "op"?: "contains"|"is"|"startsWith"|"endsWith"} | {"if": "feed", "value": a feed's id} | {"if": "hasAttachment"|"bulk"|"every"} | {"if": "importance", "value": "high"|"low"} | {"if": "larger"|"smaller", "kb": number} | {"if": "asks", "question": string (yes or no, answered by MailCraft's AI from the message's text when it decides the rule; one a rule at most, 300 characters at most)}, nested 6 deep at most, 50 tests at most (a rule written before, with "conditions" and "matchAll", is read as ever)"#,
        ),
        CommandSpec::new("rules.delete", "Delete rule", "Home › Rules", |s, v| {
            let i = p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` is required".into()))?;
            if i >= s.rules.len() {
                return Err(CmdError::Params(format!("no rule {i}")));
            }
            if s.rules.get(i).and_then(|r| r.account.as_ref()).is_some_and(|a| !s.reaches(a)) {
                return Err(CmdError::Params("that rule is for an account kept from AI agents".into()));
            }
            let mut rules = s.rules.clone();
            rules.remove(i);
            s.set_rules(rules)
        })
        .params(r#"{"index": number}"#)
        .asks(),
        CommandSpec::new("rules.export", "Export rules", "Home › Rules › Options", |s, v| {
            let path = p::req_str(v, "path")?;
            let bytes = s.rules_file()?;
            std::fs::write(path, bytes).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
            Ok(json!({ "rules": s.rules_exported().len(), "path": path }))
        })
        .params(r#"{"path": string}"#)
        .asks().ai_asks(),
        CommandSpec::new("rules.import", "Import rules", "Home › Rules › Options", |s, v| {
            let path = p::req_str(v, "path")?;
            let bytes = read_capped(path, 4 << 20)?;
            s.import_rules(&bytes, p::bool(v, "replace").unwrap_or(false))
        })
        .params(r#"{"path": string, "replace"?: bool (in place of the rules here; else added after them)}"#)
        .asks(),
        // The rules an Exchange mailbox keeps on its server (issue #139), or MailCraft's in an IMAP
        // server's Sieve (issue #243).
        CommandSpec::new("rules.server", "Rules on the server", "Home › Rules", |s, v| {
            let account = p::req_str(v, "account")?;
            if p::bool(v, "refresh").unwrap_or(true) { s.load_server_rules(account) } else { Ok(s.server_rules_json(account)) }
        })
        .params(r#"{"account": string (an Exchange account, or an IMAP one whose server runs Sieve), "refresh"?: bool} (asks the server; call with refresh=false for the answer)"#),
        CommandSpec::new("rules.serverResume", "Run my rules on the server again", "Home › Rules", |s, v| {
            s.resume_server_rules(p::req_str(v, "account")?)
        })
        .params(r#"{"account": string} (an IMAP account whose server runs another program's filters instead: they run too, first)"#)
        .asks(),
        CommandSpec::new("rules.serverSave", "Save a rule on the server", "Home › Rules", |s, v| {
            let rule = v.get("rule").cloned().ok_or_else(|| CmdError::Params("`rule` is required".into()))?;
            let rule = serde_json::from_value(rule).map_err(|e| CmdError::Params(format!("rule: {e}")))?;
            let extras = match v.get("extras").filter(|x| !x.is_null()) {
                Some(x) => Some(serde_json::from_value(x.clone()).map_err(|e| CmdError::Params(format!("extras: {e}")))?),
                None => None,
            };
            s.save_server_rule(p::req_str(v, "account")?, p::str(v, "id"), rule, extras, p::bool(v, "dropOutlookList").unwrap_or(false))
        })
        .params(
            r#"{"account": string, "rule": Rule (see rules.add), "id"?: string (the server's rule to change; else a new one), "extras"?: {"except"?: [Condition], "forwardTo"?: [string], "forwardAttachedTo"?: [string], "redirectTo"?: [string]} (an Exchange rule's exceptions and where it sends mail on; left out, as the rule has them), "dropOutlookList"?: bool}"#,
        )
        .asks(),
        CommandSpec::new("rules.serverSwitch", "Turn a rule on the server on or off", "Home › Rules", |s, v| {
            let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on` is required".into()))?;
            s.switch_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?, on, p::bool(v, "dropOutlookList").unwrap_or(false))
        })
        .params(r#"{"account": string, "id": string, "on": bool, "dropOutlookList"?: bool}"#)
        .asks(),
        CommandSpec::new("rules.serverMove", "Move a rule on the server", "Home › Rules", |s, v| {
            let up = p::bool(v, "up").ok_or_else(|| CmdError::Params("`up` is required".into()))?;
            s.move_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?, up, p::bool(v, "dropOutlookList").unwrap_or(false))
        })
        .params(r#"{"account": string, "id": string, "up": bool (else down), "dropOutlookList"?: bool}"#)
        .asks(),
        CommandSpec::new("rules.serverDelete", "Delete a rule on the server", "Home › Rules", |s, v| {
            s.delete_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?, p::bool(v, "dropOutlookList").unwrap_or(false))
        })
        .params(r#"{"account": string, "id": string, "dropOutlookList"?: bool}"#)
        .asks(),
        CommandSpec::new("rules.run", "Run rules now", "Home › Rules", |s, v| {
            s.run_rules_now(p::u64(v, "index").and_then(|i| usize::try_from(i).ok()), p::bool(v, "inbox").unwrap_or(false))
        })
        .params(r#"{"index"?: number, "inbox"?: bool (the mail already in the Inbox, and in Sent for rules for mail sent, not the list on screen)}"#)
            .when(has_mail_account)
            .asks(),
    ]
}

pub(super) fn new_mail(s: &mut Session, v: &Value) -> CmdResult {
    // Who it's to, checked before anything opens.
    let to = match p::str(v, "to").map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => mailcraft_model::addr::parse_list(t).map_err(|bad| CmdError::Params(format!("not an email address: {bad}")))?,
        None => Vec::new(),
    };
    let c = s.new_compose(p::str(v, "account"))?;
    if !to.is_empty() {
        c.to = mailcraft_model::addr::format_field(&to);
    }
    Ok(json!({"compose": c.id}))
}

pub(super) fn delete(s: &mut Session, v: &Value) -> CmdResult {
    // One in its own window is the Outbox's or not by itself, whatever folder is shown.
    let window = s.window_acted_on().cloned();
    if window.as_ref().map_or(s.view == View::Outbox && s.search.is_none() && !s.acts_elsewhere(), |k| k.folder == crate::session::OUTBOX) {
        return s.delete_outbox_selection();
    }
    // A conversation's row stands for the whole conversation (issue #170); put back as it was
    // if nothing is deleted, so what's done next isn't done to the rest of it too.
    let picked = s.selection.clone();
    // An AI agent's messages named are each it was asked about, whole conversations already
    // (the window names them as it asks): none that came in since (found in the eighth review).
    let named = s.for_agent.get() && v.get("keys").is_some_and(|k| !k.is_null());
    if !named && window.is_none() {
        s.selection = s.with_conversations(&picked);
    }
    let done = delete_selection(s, v);
    if done.is_err() {
        s.selection = picked;
    }
    done
}

/// A list row's own button (Delete, Flag, Mark read, issue #216) on that message alone: what's
/// selected and open stays as it was. They selected the row first (the commands act on the
/// selection), and the selection the user had was lost.
/// A notification's button: the messages it told of marked read, archived or deleted.
fn notice_act(s: &mut Session, v: &Value) -> CmdResult {
    let code = p::req_str(v, "action")?;
    let act = crate::session::NoticeAct::from_code(code).ok_or_else(|| CmdError::Params(format!("`{code}` isn't read, archive or delete")))?;
    let keys = v.get("keys").and_then(Value::as_array).ok_or_else(|| CmdError::Params("`keys` is required: the messages' keys".into()))?;
    let keys = keys
        .iter()
        .map(|k| {
            k.as_str()
                .and_then(mailcraft_model::MessageKey::from_id)
                .ok_or_else(|| CmdError::Params("`keys` holds one that isn't a message's key".into()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    s.act_on_noticed(act, &keys)
}

fn row_action(s: &mut Session, v: &Value) -> CmdResult {
    let key = key_param(s, v)?;
    let code = p::req_str(v, "action")?;
    let action = crate::RowAction::from_code(code).ok_or_else(|| CmdError::Params(format!("`{code}` isn't delete, archive, flag, read or pin")))?;
    let was = s.choose_instead(vec![key.clone()]);
    s.put_reading_aside();
    // An AI agent's, that message alone, as it was asked about (found in the fifteenth review:
    // with conversations shown, its whole conversation went, for good, asked about as one).
    let one = s.for_agent.get().then(|| json!([key.to_id()]));
    let done = match action {
        crate::RowAction::Delete => delete(s, &json!({"permanent": p::bool(v, "permanent").unwrap_or(false), "keys": one})),
        crate::RowAction::Archive => s.move_selection(MoveTarget::Role(FolderRole::Archive)),
        crate::RowAction::Flag => flag(s, &json!({})),
        crate::RowAction::Read => s.flag_selection(Flag::Seen, None),
        crate::RowAction::Pin => s.pin_selection(None),
    };
    // Put back as it was, but the message deleted or archived (the one it went to stays shown
    // when that was the one open).
    // In the Outbox each is by the row it has now already, the deleted one let go there: `key`
    // is the next message's (found in GHSA-j6hp's twenty-ninth review: what was selected came
    // back as another message, never sent, and Delete lost it).
    let before = s.chosen_before(was);
    let gone = matches!(action, crate::RowAction::Delete | crate::RowAction::Archive) && done.is_ok() && key.folder != crate::session::OUTBOX;
    let kept = |k: &mailcraft_model::MessageKey| !gone || *k != key;
    s.selection = before.selection.into_iter().filter(&kept).collect();
    s.focus = before.focus.filter(kept);
    s.anchor = before.anchor.filter(kept);
    if before.reading.as_ref().is_none_or(|r| kept(&r.key)) {
        s.reading = before.reading;
        s.show_outbox_again();
    }
    done
}

impl Session {
    /// Whether `mail.delete` with `v` deletes for good ([`deletes_for_good`]), for an agent's
    /// question to say so (found in the fifteenth review: it never did).
    pub fn deletes_for_good(&self, v: &Value) -> bool {
        let s = self;
        let in_trash = |k: &mailcraft_model::MessageKey| s.in_deleted_items(k);
        let named: Vec<mailcraft_model::MessageKey> = v
            .get("keys")
            .and_then(Value::as_array)
            .map(|k| k.iter().filter_map(Value::as_str).filter_map(mailcraft_model::MessageKey::from_id).collect())
            .unwrap_or_default();
        let deleted = if named.is_empty() { s.selection.clone() } else { named };
        // The Outbox's are gone with nothing to undo (found in the twenty-first review).
        let outbox = deleted.iter().any(|k| k.folder == crate::session::OUTBOX);
        p::bool(v, "permanent").unwrap_or(false)
            || (s.view_role() == Some(FolderRole::Trash) && s.search.is_none() && deleted.iter().all(|k| s.listed(k)))
            || deleted.iter().any(in_trash)
            || outbox
    }
}

fn delete_selection(s: &mut Session, v: &Value) -> CmdResult {
    let in_trash = s.view_role() == Some(FolderRole::Trash) && s.search.is_none() && s.window_acted_on().is_none() && !s.acts_elsewhere();
    // The Deleted Items each would go to: in the online archive, the archive's own.
    let all_in_trash = s.selected_shared().iter().all(|m| s.in_deleted_items(&m.key));
    if p::bool(v, "permanent").unwrap_or(false) || in_trash || all_in_trash {
        return s.expunge_selection();
    }
    s.move_selection(MoveTarget::Role(FolderRole::Trash))
}

/// Copy the selection into a folder: its own account's, or `account`'s.
pub(super) fn copy_to(s: &mut Session, v: &Value) -> CmdResult {
    let folder = p::req_str(v, "folder")?;
    let own = s.first_selected().map(|m| m.key.account.clone());
    let Some(account) = p::str(v, "account").map(str::to_string).or(own) else {
        return Err(CmdError::Disabled("no message selected".into()));
    };
    s.transfer_selection(&account, folder, false)
}

pub(super) fn move_to(s: &mut Session, v: &Value) -> CmdResult {
    let folder = p::req_str(v, "folder")?;
    // Into another account's folder: a copy is filed there, then it's deleted where it was.
    if let Some(account) = p::str(v, "account")
        && s.selected_iter().any(|m| m.key.account != account)
    {
        return s.transfer_selection(account, folder, true);
    }
    if let Some(role) = folder.strip_prefix("role:").and_then(FolderRole::from_code) {
        return s.move_selection(MoveTarget::Role(role));
    }
    s.move_selection(MoveTarget::Folder(folder.to_string()))
}

pub(super) fn snooze(s: &mut Session, v: &Value) -> CmdResult {
    let until = match (p::str(v, "preset"), p::str(v, "at"), v.get("until").and_then(Value::as_i64)) {
        (Some(code), _, _) => {
            mailcraft_model::organize::SnoozeUntil::from_code(code).ok_or_else(|| CmdError::Params(format!("unknown preset `{code}`")))?.at(&s.clock)
        }
        // A time of the user's own (issue #274: Choose a date…), as the presets' a day alone is
        // eight in its morning.
        (None, Some(at), _) => match crate::session::pim::parse_local(at, &s.clock) {
            Some((day, true)) => s.clock.utc(day.saturating_add(8 * 3600)),
            Some((t, false)) => t,
            None => return Err(CmdError::Params(format!("`at`: not a date and time (YYYY-MM-DDTHH:MM): `{at}`"))),
        },
        (None, None, Some(t)) => t,
        (None, None, None) => return Err(CmdError::Params("`preset`, `at` or `until` is required".into())),
    };
    s.snooze_selection(until)
}

/// Flag or unflag; or Follow Up by a day, with a reminder, or Mark Complete.
pub(super) fn flag(s: &mut Session, v: &Value) -> CmdResult {
    if p::bool(v, "complete") == Some(true) {
        return s.follow_up_selection(None, true);
    }
    let reminder = follow_up_reminder(s, v)?;
    match (p::str(v, "due"), reminder) {
        (None, None) => s.flag_selection(Flag::Flagged, p::bool(v, "on")),
        (due, reminder) => {
            let day = due.map(|d| follow_up_day(s, d)).transpose()?;
            s.follow_up_selection_with(day, reminder)
        }
    }
}

/// A follow-up's `reminder` as `mail.flag` takes it (gap 9): a local date and time, a day alone
/// (at nine in its morning, as a task's), or `none`; not given, `None`.
pub(crate) fn follow_up_reminder(s: &Session, v: &Value) -> Result<Option<Option<i64>>, CmdError> {
    match v.get("reminder") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(x)) if matches!(x.trim(), "" | "none") => Ok(Some(None)),
        Some(Value::String(x)) => match crate::session::pim::parse_local(x.trim(), &s.clock) {
            Some((day, true)) => Ok(Some(Some(s.clock.utc(day.saturating_add(9 * 3600))))),
            Some((at, false)) => Ok(Some(Some(at))),
            None => Err(CmdError::Params(format!("`reminder`: not a date and time (YYYY-MM-DDTHH:MM) or none: `{x}`"))),
        },
        Some(_) => Err(CmdError::Params("`reminder` is a date and time (YYYY-MM-DDTHH:MM) or none".into())),
    }
}

/// A follow-up's `due` as `mail.flag` takes it: a Follow Up choice's day, a date, or `none`.
pub(crate) fn follow_up_day(s: &Session, d: &str) -> Result<Option<i64>, CmdError> {
    if d.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    match mailcraft_model::dates::FollowUp::from_code(d) {
        Some(f) => Ok(Some(f.due(&s.clock))),
        None if mailcraft_model::job::is_day(d) => {
            let num = |a: usize, z: usize| d.get(a..z).and_then(|x| x.parse::<u32>().ok()).unwrap_or(1);
            Ok(Some(mailcraft_model::dates::days_from_civil(i64::from(num(0, 4)), num(5, 7), num(8, 10))))
        }
        None => Err(CmdError::Params(format!("`due`: not today, tomorrow, thisWeek, nextWeek, none or a date: `{d}`"))),
    }
}

/// `todo.flag`: `mail.flag` for a flagged message of the To-Do Bar's task list, in whatever
/// folder it is (issue #160: its menu gives it another day, completes it or clears its flag).
pub(super) fn todo_flag(s: &mut Session, v: &Value) -> CmdResult {
    let key = p::req_str(v, "key")?;
    let key = mailcraft_model::MessageKey::from_id(key).ok_or_else(|| CmdError::Params(format!("`{key}` isn't a message")))?;
    let m = s.todo_shared(&key).cloned().ok_or_else(|| CmdError::Params(format!("`{}` isn't flagged", key.to_id())))?;
    if p::bool(v, "complete") == Some(true) {
        return s.complete_messages(vec![m]);
    }
    let reminder = follow_up_reminder(s, v)?;
    match (p::str(v, "due"), reminder) {
        (None, None) => s.flag_messages(&[m], p::bool(v, "on").unwrap_or(false)),
        (due, reminder) => {
            let day = due.map(|d| follow_up_day(s, d)).transpose()?;
            s.follow_up_with(&[m], day, reminder)
        }
    }
}

/// Mark All as Read, as Outlook's: the folder named, or the one on view, all of it (issue #197:
/// a search's results or one tab of Focused / Other alone, and none of the mail on the server
/// past what's kept here); another view (all Inboxes, a search folder), the mail it lists.
pub(super) fn mark_all_read(s: &mut Session, v: &Value) -> CmdResult {
    let named = match (p::str(v, "account"), p::str(v, "folder")) {
        (Some(a), Some(f)) => {
            s.folder(a, f).ok_or_else(|| CmdError::Params(format!("no folder `{f}` in `{a}`")))?;
            Some((a.to_string(), f.to_string()))
        }
        (None, None) => match &s.view {
            crate::View::Folder { account, folder } => Some((account.clone(), folder.clone())),
            _ => None,
        },
        _ => return Err(CmdError::Params("`account` and `folder` name a folder together".into())),
    };
    if let Some((account, folder)) = named {
        return mark_folder_read(s, &account, &folder);
    }
    let keys: Vec<_> = s.list.iter().filter(|m| !m.flags.seen).map(|m| m.key.clone()).collect();
    let n = keys.len();
    let mut by_account: std::collections::BTreeMap<String, Vec<_>> = Default::default();
    for k in keys {
        by_account.entry(k.account.clone()).or_default().push(k);
    }
    remember_unread(s, by_account.iter().map(|(a, keys)| (a.clone(), keys.clone())).collect());
    for (a, keys) in by_account {
        s.apply_op(&a, mailcraft_model::Op::SetFlag { keys, flag: Flag::Seen, on: true });
    }
    Ok(json!({"count": n}))
}

/// Mark all as read can be undone, as any marking read (issue #248: one click on it by mistake
/// lost which mail was unread): Undo marks unread again the messages it marked, by account.
fn remember_unread(s: &mut Session, unread: Vec<(String, Vec<mailcraft_model::MessageKey>)>) {
    let ops: Vec<_> = unread
        .into_iter()
        .filter(|(_, keys)| !keys.is_empty())
        .map(|(a, keys)| (a, vec![mailcraft_model::Op::SetFlag { keys, flag: Flag::Seen, on: false }]))
        .collect();
    if !ops.is_empty() {
        s.remember(crate::session::Undo::Ops { ops });
    }
}

/// Every message of a folder read: those kept here as any marked read, and on a server holding
/// unread mail past them (its count says more than are kept), the rest there at once.
fn mark_folder_read(s: &mut Session, account: &str, folder: &str) -> CmdResult {
    let keys: Vec<_> = s.folder_state(account, folder).messages.iter().filter(|m| !m.flags.seen).map(|m| m.key.clone()).collect();
    let on_server = s.folder(account, folder).map_or(0, |f| f.unread as usize);
    let remote = s.account(account).is_some_and(|a| !a.is_local() && a.config.pop.is_none());
    let n = keys.len().max(if remote { on_server } else { 0 });
    if !keys.is_empty() {
        // Those kept here can be marked unread again; mail the server marks read past them
        // (below) isn't known by name, so it stays read.
        remember_unread(s, vec![(account.to_string(), keys.clone())]);
        s.apply_op(account, mailcraft_model::Op::SetFlag { keys: keys.clone(), flag: Flag::Seen, on: true });
    }
    if remote && on_server > keys.len() {
        s.apply_op(account, mailcraft_model::Op::MarkFolderRead { path: folder.to_string() });
    }
    Ok(json!({"count": n, "account": account, "folder": folder}))
}

/// A category colour from the params (an index into the palette).
fn color(v: &Value) -> Option<u8> {
    p::u64(v, "color").and_then(|c| u8::try_from(c).ok())
}

/// Whether `list.rowAction` with `v` deletes for good: its delete, of the message `key` names, as
/// [`Session::deletes_for_good`] decides.
fn row_deletes_for_good(s: &Session, v: &Value) -> bool {
    p::str(v, "action") == Some("delete") && s.deletes_for_good(&json!({"keys": [v.get("key").cloned().unwrap_or(Value::Null)]}))
}
