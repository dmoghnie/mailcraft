use proptest::prelude::*;

use super::*;
use crate::office::{self, Block as Read, Preview};

fn text(t: &str) -> Option<Cell> {
    Some(Cell::Text(t.into()))
}

fn sheet(name: &str, columns: &[&str], rows: Vec<Vec<Option<Cell>>>) -> Sheet {
    Sheet { name: name.into(), columns: columns.iter().map(|c| (*c).to_string()).collect(), rows }
}

/// A CSV file's records, its fields read back as RFC 4180 says (after its byte order mark).
fn csv_records(bytes: &[u8]) -> Vec<Vec<String>> {
    let s = String::from_utf8(bytes.to_vec()).unwrap();
    let s = s.strip_prefix(csv::BOM).expect("a byte order mark first");
    let (mut records, mut record, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut chars = s.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => quoted = true,
            (false, ',') => record.push(std::mem::take(&mut field)),
            (false, '\r') if chars.peek() == Some(&'\n') => {
                chars.next();
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            (false, c) => field.push(c),
        }
    }
    assert!(field.is_empty() && record.is_empty(), "every record ends with CRLF");
    records
}

fn workbook(bytes: &[u8]) -> Vec<(String, Vec<Vec<String>>)> {
    match office::preview("made.xlsx", Format::Xlsx.mime(), bytes) {
        Some(Preview::Workbook(sheets)) => sheets,
        other => panic!("not read as a workbook: {other:?}"),
    }
}

fn document(bytes: &[u8]) -> Vec<Read> {
    match office::preview("made.docx", Format::Docx.mime(), bytes) {
        Some(Preview::Document(blocks)) => blocks,
        other => panic!("not read as a document: {other:?}"),
    }
}

fn paragraph(b: &Read) -> (String, bool, bool) {
    match b {
        Read::Paragraph { runs, heading, list } => (runs.iter().map(|r| r.text.as_str()).collect(), *heading, *list),
        Read::Table(_) => panic!("a table where a paragraph was written"),
    }
}

#[test]
fn a_csv_file_quotes_what_it_must_and_guards_against_formulas() {
    let table = Table {
        sheets: vec![sheet(
            "",
            &["Name", "Note, with comma"],
            vec![
                vec![text("Zoë"), text("said \"hi\"\nthen left")],
                vec![text("=HYPERLINK(\"http://x.example\")"), Some(Cell::Number(-12.5))],
                vec![text("+1"), text("-2"), text("@SUM(A1)"), text("\tTab")],
                vec![None, Some(Cell::Bool(true)), Some(Cell::Number(3.0)), Some(Cell::Number(f64::NAN))],
            ],
        )],
    };
    let bytes = write_table(Format::Csv, &table).unwrap();
    let s = String::from_utf8(bytes.clone()).unwrap();
    assert!(s.contains("\"Note, with comma\"") && s.contains("\"said \"\"hi\"\"\nthen left\""), "{s}");
    let records = csv_records(&bytes);
    assert_eq!(records[0], ["Name", "Note, with comma"]);
    assert_eq!(records[1], ["Zoë", "said \"hi\"\nthen left"]);
    // Text that starts as a formula doesn't run; a number keeps its sign.
    assert_eq!(records[2], ["'=HYPERLINK(\"http://x.example\")", "-12.5"]);
    assert_eq!(records[3], ["'+1", "'-2", "'@SUM(A1)", "'\tTab"]);
    assert_eq!(records[4], ["", "TRUE", "3", ""]);
}

#[test]
fn a_csv_file_holds_one_sheet() {
    let two = Table { sheets: vec![sheet("a", &["x"], vec![]), sheet("b", &["y"], vec![])] };
    assert!(write_table(Format::Csv, &two).unwrap_err().contains("one sheet"));
    assert!(write_table(Format::Csv, &Table::default()).is_err(), "no sheet");
}

#[test]
fn a_workbook_reads_back_with_its_sheets_and_types() {
    let table = Table {
        sheets: vec![
            sheet("Budget: Q1/Q2", &["Item", "Cost", "Paid"], vec![vec![text("Paint"), Some(Cell::Number(12.5)), Some(Cell::Bool(false))]]),
            sheet("budget: q1/q2", &[], vec![vec![None, text("=1+1")]]),
            sheet("", &[], vec![vec![text("  spaced  ")]]),
        ],
    };
    let bytes = write_table(Format::Xlsx, &table).unwrap();
    let sheets = workbook(&bytes);
    let names: Vec<&str> = sheets.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Budget  Q1 Q2", "budget  q1 q2 (2)", "Sheet3"]);
    assert_eq!(sheets[0].1, [vec!["Item", "Cost", "Paid"], vec!["Paint", "12.5", "FALSE"]]);
    // A formula's text stays text: the cell has no formula.
    assert_eq!(sheets[1].1, [vec!["", "=1+1"]]);
    assert_eq!(sheets[2].1, [vec!["  spaced  "]]);
    let mut p = craft_xlsx::Package::open(&bytes, &craft_xlsx::Limits::default()).unwrap();
    let book = p.workbook().unwrap();
    let mut formulas = 0;
    let mut kinds = Vec::new();
    for entry in &book.sheets {
        p.sheet(entry, |row| {
            for c in &row.cells {
                formulas += usize::from(c.formula.is_some());
                kinds.push(std::mem::discriminant(&c.value));
            }
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(formulas, 0);
    assert!(kinds.contains(&std::mem::discriminant(&craft_xlsx::CellValue::Number(0.0))));
    assert!(kinds.contains(&std::mem::discriminant(&craft_xlsx::CellValue::Bool(false))));
}

#[test]
fn a_sheet_name_is_kept_within_excels_rules() {
    let long = "x".repeat(40);
    let sheets = vec![
        sheet(&long, &[], vec![]),
        sheet(&long, &[], vec![]),
        sheet("'quoted'", &[], vec![]),
        sheet("[]", &[], vec![]),
        sheet("HISTORY", &[], vec![]),
    ];
    let names = xlsx::sheet_names(&sheets);
    assert_eq!(names[0].chars().count(), 31);
    assert_eq!(names[1], format!("{} (2)", "x".repeat(27)));
    assert_eq!(names[2], "quoted");
    assert_eq!(names[3], "Sheet4");
    // Excel keeps History for itself, and refuses it as a sheet's name.
    assert_eq!(names[4], "HISTORY (2)");
}

#[test]
fn a_word_document_reads_back_with_its_headings_lists_and_tables() {
    let doc = Text {
        title: "Project plan".into(),
        blocks: vec![
            Block::Heading { text: "Budget".into(), level: 2 },
            Block::Paragraph { text: "First line.\nSecond & <last> line.".into() },
            Block::Bullets { items: vec!["Paint".into(), "Brushes".into()] },
            Block::Table { columns: vec!["Item".into(), "Cost".into()], rows: vec![vec![text("Paint"), Some(Cell::Number(12.0))]] },
        ],
    };
    let bytes = write_docx(&doc).unwrap();
    let blocks = document(&bytes);
    assert_eq!(paragraph(&blocks[0]), ("Project plan".into(), true, false));
    assert_eq!(paragraph(&blocks[1]), ("Budget".into(), true, false));
    assert_eq!(paragraph(&blocks[2]), ("First line.".into(), false, false));
    assert_eq!(paragraph(&blocks[3]), ("Second & <last> line.".into(), false, false));
    assert_eq!(paragraph(&blocks[4]), ("Paint".into(), false, true));
    assert_eq!(paragraph(&blocks[5]), ("Brushes".into(), false, true));
    assert_eq!(blocks[6], Read::Table(vec![vec!["Item".into(), "Cost".into()], vec!["Paint".into(), "12".into()]]));
    // Word's own reader reads it too, with its title.
    let again = craft_docx::read(&bytes).unwrap();
    assert_eq!(again.core.title, "Project plan");
}

#[test]
fn what_is_too_big_is_refused_before_it_is_written() {
    let row = vec![text("x"); 100];
    let big = Table { sheets: vec![sheet("a", &[], vec![row; 501])] };
    assert!(big.checked().unwrap_err().contains("cells"));
    let wide = Table { sheets: vec![sheet("a", &[], vec![vec![None; COLUMNS_MOST + 1]])] };
    assert!(wide.checked().unwrap_err().contains("columns"));
    let many = Table { sheets: vec![Sheet::default(); SHEETS_MOST + 1] };
    assert!(many.checked().unwrap_err().contains("sheets"));
    let long = Table { sheets: vec![sheet("a", &[], vec![vec![text(&"x".repeat(CHARS_MOST + 1))]])] };
    assert!(long.checked().unwrap_err().contains("too long"));
    let blocks = Text { title: String::new(), blocks: vec![Block::Paragraph { text: "x".into() }; BLOCKS_MOST + 1] };
    assert!(blocks.checked().unwrap_err().contains("blocks"));
    let items = Text { title: String::new(), blocks: vec![Block::Bullets { items: vec!["x".into(); BLOCKS_MOST] }] };
    assert!(items.checked().unwrap_err().contains("blocks"), "a list's items count");
    let lots = Text { title: String::new(), blocks: vec![Block::Paragraph { text: "x".repeat(CHARS_MOST) }; 100] };
    assert!(lots.checked().unwrap_err().contains("in all"));
    assert!(Text::default().checked().is_err(), "nothing to say");
    assert!(within(vec![0; OUTPUT_MOST + 1]).is_err());
    assert!(write_table(Format::Docx, &Table::default()).is_err());
}

#[test]
fn hostile_text_is_written_without_a_crash() {
    let nasty = "\u{0}\u{1}\u{b}\u{fffe}\u{ffff}_x0041_]]><!--\u{202e}🎨\r";
    let table = Table { sheets: vec![sheet(nasty, &[nasty], vec![vec![text(nasty), Some(Cell::Number(f64::INFINITY))]])] };
    for format in [Format::Csv, Format::Xlsx] {
        assert!(!write_table(format, &table).unwrap().is_empty());
    }
    let sheets = workbook(&write_table(Format::Xlsx, &table).unwrap());
    assert!(sheets[0].1[1][0].contains("_x0041_]]><!--"), "{:?}", sheets[0].1);
    let doc = Text {
        title: nasty.into(),
        blocks: vec![
            Block::Heading { text: nasty.into(), level: 200 },
            Block::Paragraph { text: nasty.into() },
            Block::Bullets { items: vec![nasty.into(), String::new()] },
            Block::Table { columns: vec![], rows: vec![vec![], vec![text(nasty)]] },
            Block::Table { columns: vec![], rows: vec![] },
        ],
    };
    let blocks = document(&write_docx(&doc).unwrap());
    assert!(!blocks.is_empty());
}

#[test]
fn file_names_take_the_formats_extension() {
    assert_eq!(file_name("Budget 2026", Format::Xlsx), "Budget 2026.xlsx");
    assert_eq!(file_name("report.pdf", Format::Docx), "report.docx");
    assert_eq!(file_name("notes.v2", Format::Csv), "notes.v2.csv");
    assert_eq!(file_name("../../etc/passwd", Format::Pdf), "passwd.pdf");
    assert_eq!(file_name("  ", Format::Csv), "file.csv");
    assert!(file_name(&"a".repeat(500), Format::Docx).ends_with(".docx"));
    assert_eq!(Format::parse(".XLSX"), Some(Format::Xlsx));
    assert_eq!(Format::parse("exe"), None);
}

fn cell() -> impl Strategy<Value = Option<Cell>> {
    prop_oneof![
        Just(None),
        any::<bool>().prop_map(|b| Some(Cell::Bool(b))),
        (-1_000_000i64..1_000_000).prop_map(|n| Some(Cell::Number(n as f64))),
        "[ -~À-ÿ\n]{0,12}".prop_map(|t| Some(Cell::Text(t))),
    ]
}

fn rows() -> impl Strategy<Value = Vec<Vec<Option<Cell>>>> {
    prop::collection::vec(prop::collection::vec(cell(), 0..6), 0..12)
}

/// What a writer is given, as a reader shows it: a cell's text (formula guard aside), the empty
/// cells at the end of a row left out.
fn shown(rows: &[Vec<Option<Cell>>]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|r| {
            let mut row: Vec<String> = r.iter().map(|c| c.as_ref().map(Cell::shown).unwrap_or_default()).collect();
            while row.last().is_some_and(String::is_empty) {
                row.pop();
            }
            row
        })
        .collect()
}

proptest! {
    #[test]
    fn a_csv_file_reads_back_as_written(rows in rows()) {
        let table = Table { sheets: vec![Sheet { rows: rows.clone(), ..Sheet::default() }] };
        let records = csv_records(&write_table(Format::Csv, &table).unwrap());
        prop_assert_eq!(records.len(), rows.len());
        for (record, row) in records.iter().zip(&rows) {
            let unguarded: Vec<String> = record
                .iter()
                .zip(row)
                .map(|(f, c)| match c {
                    Some(Cell::Text(t)) if f.len() == t.len() + 1 => f.strip_prefix('\'').unwrap_or(f).to_string(),
                    _ => f.clone(),
                })
                .collect();
            let expected: Vec<String> = row.iter().map(|c| c.as_ref().map(Cell::shown).unwrap_or_default()).collect();
            prop_assert_eq!(unguarded, expected);
        }
    }

    #[test]
    fn a_workbook_reads_back_as_written(rows in rows(), columns in prop::collection::vec("[A-Za-z ]{1,8}", 0..4)) {
        let table = Table { sheets: vec![Sheet { name: "Data".into(), columns: columns.clone(), rows: rows.clone() }] };
        let sheets = workbook(&write_table(Format::Xlsx, &table).unwrap());
        let mut expected: Vec<Vec<String>> = Vec::new();
        if !columns.is_empty() {
            expected.push(columns);
        }
        expected.extend(shown(&rows));
        // The reader leaves out the rows at the end with nothing in them.
        while expected.last().is_some_and(Vec::is_empty) {
            expected.pop();
        }
        let mut got = sheets[0].1.clone();
        got.resize(expected.len().max(got.len()), Vec::new());
        prop_assert_eq!(got, expected);
    }
}
