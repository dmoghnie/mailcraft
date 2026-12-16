//! Engine tests: a table pasted into a message (issue #268), by its command.

use super::*;

/// `compose.pasteHtml` pastes as the editor does: a table in HTML stays a table, and the message
/// goes with it; HTML with no table is its text.
#[test]
fn a_table_is_pasted_by_its_command() {
    let mut s = sample_session("paste-table");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Prices", "body": "Prices below"})).unwrap();
    let html = "<table><tr><td>Paper</td><td>12.50</td></tr><tr><td>Ink</td><td>8.00</td></tr></table>";
    let answer = s.run("compose.pasteHtml", &json!({"html": html})).unwrap();
    assert_eq!(answer["tables"], 1);
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, "Prices below\nPaper\t12.50\nInk\t8.00");
    assert!(c.bodies().1.is_some_and(|h| h.contains(mailcraft_mime::TABLE_CLASS)));
    let answer = s.run("compose.pasteHtml", &json!({"html": "<p>Thanks, <b>Riley</b></p>", "at": 0})).unwrap();
    assert_eq!((answer["at"].as_u64(), answer["tables"].as_u64()), (Some(13), Some(1)));
    assert!(s.compose.as_ref().unwrap().body.starts_with("Thanks, Riley"));
    assert!(s.run("compose.pasteHtml", &json!({})).is_err(), "html is needed");
}

/// Insert › Table and changing it by their commands (gap 21): an empty 2 × 3 table at the
/// cursor, a cell's text, a row put in, and the message goes out with the table as it is.
#[test]
fn a_table_is_made_and_changed_by_its_commands() {
    let mut s = sample_session("insert-table");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Plan", "body": "Plan\nThanks"})).unwrap();
    let answer = s.run("compose.insertTable", &json!({"rows": 2, "columns": 3, "at": 4})).unwrap();
    assert_eq!(answer["tables"], 1);
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, "Plan\n\u{a0}\t\u{a0}\t\u{a0}\n\u{a0}\t\u{a0}\t\u{a0}\nThanks", "on lines of its own");
    s.run("compose.editTable", &json!({"table": 0, "do": "text", "row": 0, "cell": 1, "text": "Mon"})).unwrap();
    let answer = s.run("compose.editTable", &json!({"table": 0, "do": "rowBelow", "row": 1})).unwrap();
    assert_eq!(answer["changed"], true);
    s.run("compose.editTable", &json!({"table": 0, "do": "text", "row": 2, "cell": 2, "text": "Wed"})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, "Plan\n\tMon\t\n\t\tWed\nThanks");
    // With light marks: formatted in the cell.
    s.run(
        "compose.editTable",
        &json!({"table": 0, "do": "text", "row": 1, "cell": 0, "text": "**Due** [here](https://studio.example/)", "marks": true}),
    )
    .unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, "Plan\n\tMon\t\nDue here\t\t\n\t\tWed\nThanks");
    let html = c.bodies().1.expect("HTML");
    let table = html.split_once("<table").map(|(_, t)| t).unwrap_or_default();
    assert_eq!(table.matches("<tr>").count(), 3, "{html}");
    assert_eq!(table.matches("<td ").count(), 9, "{html}");
    assert!(table.find("Mon").zip(table.find("Wed")).is_some_and(|(m, w)| m < w), "{html}");
    assert!(table.contains("<b>Due</b>") && table.contains("href=\"https://studio.example/\""), "{html}");
    // Merged and split again.
    let answer = s.run("compose.editTable", &json!({"table": 0, "do": "mergeRight", "row": 0, "cell": 1})).unwrap();
    assert_eq!(answer["changed"], true);
    let html = s.compose.as_ref().unwrap().bodies().1.expect("HTML");
    assert!(html.contains("colspan=\"2\""), "{html}");
    let answer = s.run("compose.editTable", &json!({"table": 0, "do": "mergeDown", "row": 2, "cell": 0})).unwrap();
    assert_eq!(answer["changed"], false, "nothing below the last row");
    s.run("compose.editTable", &json!({"table": 0, "do": "split", "row": 0, "cell": 1})).unwrap();
    assert!(!s.compose.as_ref().unwrap().bodies().1.expect("HTML").contains("colspan"));
    // Taken out with its lines; nonsense asked is an error, nothing changed.
    assert!(s.run("compose.editTable", &json!({"table": 3, "do": "deleteRow"})).is_err());
    assert!(s.run("compose.editTable", &json!({"table": 0, "do": "explode"})).is_err());
    assert!(s.run("compose.insertTable", &json!({"rows": 2, "columns": 99})).is_err());
    let answer = s.run("compose.editTable", &json!({"table": 0, "do": "deleteTable"})).unwrap();
    assert_eq!(answer["tables"], 0);
    assert_eq!(s.compose.as_ref().unwrap().body, "Plan\nThanks");
}
