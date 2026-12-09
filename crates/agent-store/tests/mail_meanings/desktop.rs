//! Search by meaning's vectors through the desktop's private channel (`local.meaning…`): every
//! bound checked before the store is asked, and no answer holding a vector.
use super::{MODEL, Outcome, vector};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mailcraft_agent_store::desktop_queries::{call, meanings};
use mailcraft_agent_store::{PGlite, mail, open};
use mailcraft_model::search::meaning::likeness;
use serde_json::{Value, json};

fn encoded(parts: &[i8]) -> String {
    STANDARD.encode(parts.iter().map(|p| p.to_ne_bytes()[0]).collect::<Vec<u8>>())
}

/// Every string an answer holds: a vector would be one (its base64).
fn strings(value: &Value) -> Vec<&str> {
    match value {
        Value::String(text) => vec![text.as_str()],
        Value::Array(items) => items.iter().flat_map(strings).collect(),
        Value::Object(fields) => fields.values().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

/// No answer holds a vector: no string but the model's name, and no list as long as one's parts.
fn holds_no_vector(answer: &Value, dims: usize) {
    assert!(strings(answer).iter().all(|text| *text == MODEL), "{answer}");
    fn lists(value: &Value) -> Vec<usize> {
        match value {
            Value::Array(items) => std::iter::once(items.len()).chain(items.iter().flat_map(lists)).collect(),
            Value::Object(fields) => fields.values().flat_map(lists).collect(),
            _ => Vec::new(),
        }
    }
    assert!(!lists(answer).contains(&dims), "{answer}");
}

async fn ask(db: &PGlite, method: &str, args: Value) -> Result<Value, &'static str> {
    call(db, method, &args).await
}

#[test]
fn vectors_are_kept_searched_and_let_go_through_the_desktop_methods() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let dims = 768;
        let vectors: Vec<(u64, Vec<i8>)> = (0..40u64).map(|n| (n.wrapping_mul(0x0123_4567_89AB_CDEF), vector(n, dims))).collect();
        let sent: Vec<Value> = vectors.iter().map(|(id, parts)| json!([id, encoded(parts)])).collect();
        let added = ask(&db, "local.meaningAdd", json!({"account":"me","model":MODEL,"vectors":sent})).await?;
        assert_eq!(added, json!({"added":40}));
        let state = ask(&db, "local.meaningState", json!({"account":"me"})).await?;
        assert_eq!(state, json!({"model":MODEL,"dims":dims,"count":40}));
        let mut ids: Vec<u64> = vectors.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let first = ask(&db, "local.meaningKnown", json!({"account":"me","most":25})).await?;
        let rest = ask(&db, "local.meaningKnown", json!({"account":"me","most":25,"after":first["ids"][24]})).await?;
        let known: Vec<u64> =
            [&first, &rest].iter().flat_map(|page| page["ids"].as_array().into_iter().flatten()).filter_map(Value::as_u64).collect();
        assert_eq!(known, ids);

        // The search answers what the store's own does.
        let (_, question) = vectors.get(3).ok_or("no vector")?;
        let among = &ids[..30];
        let found = ask(
            &db,
            "local.meaningNearest",
            json!({"account":"me","model":MODEL,"query":encoded(question),"most":10,"least":-1_000_000,"among":among}),
        )
        .await?;
        let ask_store = mail::Nearest { model: MODEL, query: question, most: 10, least: -1_000_000, among: Some(among) };
        let expected = mail::nearest(&db, "me", &ask_store).await?;
        assert_eq!(found, json!({"count":expected.count,"hits":expected.hits}));
        let counted = ask(&db, "local.meaningNearest", json!({"account":"me","model":MODEL,"query":encoded(question),"most":0,"least":0})).await?;
        assert_eq!(counted, json!({"count":40,"hits":[]}));
        for answer in [&added, &state, &first, &rest, &found, &counted] {
            holds_no_vector(answer, dims);
        }

        let dropped = ask(&db, "local.meaningDrop", json!({"account":"me","ids":&ids[..5]})).await?;
        assert_eq!(dropped, json!({"dropped":5}));
        assert_eq!(ask(&db, "local.meaningSettle", json!({"account":"me"})).await?, Value::Null);
        ask(&db, "local.meaningAdd", json!({"account":"other","model":MODEL,"vectors":[[1, encoded(&[1, 2])]]})).await?;
        assert_eq!(ask(&db, "local.meaningForget", json!({"except":["me"]})).await?, json!({"forgotten":1}));
        assert_eq!(ask(&db, "local.meaningState", json!({"account":"other"})).await?, json!({"model":"","dims":0,"count":0}));
        assert_eq!(ask(&db, "local.meaningForget", json!({"account":"me"})).await?, Value::Null);
        assert_eq!(ask(&db, "local.meaningState", json!({"account":"me"})).await?["count"], 0);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn junk_and_over_limit_requests_are_refused_without_reaching_the_store() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let one = encoded(&[1, 2, 3]);
        let id_list = |n: usize| (0..n as u64).collect::<Vec<_>>();
        let too_many: Vec<Value> = (0..=meanings::ADD_MOST as u64).map(|id| json!([id, one])).collect();
        // More base64 than a line to the Windows helper carries.
        let too_wide: Vec<Value> = (0..meanings::ADD_MOST as u64).map(|id| json!([id, encoded(&vector(id, mail::DIMS_MOST))])).collect();
        let too_long = vec!["a".repeat(mail::ACCOUNT_MOST); meanings::KEPT_TEXT_MOST / mail::ACCOUNT_MOST + 1];
        let refused = [
            // Accounts and models.
            ("local.meaningState", json!({})),
            ("local.meaningState", json!({"account":""})),
            ("local.meaningState", json!({"account":"a".repeat(mail::ACCOUNT_MOST + 1)})),
            ("local.meaningState", json!({"account":7})),
            ("local.meaningAdd", json!({"account":"a","model":"","vectors":[]})),
            ("local.meaningAdd", json!({"account":"a","model":"m".repeat(mail::MODEL_MOST + 1),"vectors":[]})),
            // Vectors: their parts, their count, their encoding and their shape.
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[1, STANDARD.encode([0x80u8, 1])]]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":too_many})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":too_wide})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[1, encoded(&[127; 100])]]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[1, encoded(&vec![1; mail::DIMS_MOST + 1])]]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[1, "not base64!"]]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[1, ""]]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[-1, one]]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[1, one, 2]]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[{"id":1,"parts":one}]})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":"[]"})),
            ("local.meaningAdd", json!({"account":"a","model":MODEL})),
            // Identities and counts.
            ("local.meaningDrop", json!({"account":"a","ids":id_list(mail::DROP_MOST + 1)})),
            ("local.meaningDrop", json!({"account":"a","ids":[1.5]})),
            ("local.meaningDrop", json!({"account":"a","ids":["1"]})),
            ("local.meaningKnown", json!({"account":"a","most":mail::KNOWN_MOST + 1})),
            ("local.meaningKnown", json!({"account":"a","most":-1})),
            ("local.meaningKnown", json!({"account":"a","most":10,"after":-1})),
            ("local.meaningForget", json!({"except":vec!["a"; mail::KEPT_MOST + 1]})),
            ("local.meaningForget", json!({"except":[""]})),
            ("local.meaningForget", json!({"except":too_long})),
            ("local.meaningForget", json!({"except":"a"})),
            // Searches.
            ("local.meaningNearest", json!({"account":"a","model":MODEL,"query":one,"most":mail::NEAREST_MOST + 1,"least":0})),
            ("local.meaningNearest", json!({"account":"a","model":MODEL,"query":one,"most":1,"least":i64::from(i32::MAX) + 1})),
            ("local.meaningNearest", json!({"account":"a","model":MODEL,"query":one,"most":1})),
            ("local.meaningNearest", json!({"account":"a","model":MODEL,"query":[1, 2, 3],"most":1,"least":0})),
            ("local.meaningNearest", json!({"account":"a","model":MODEL,"query":one,"most":1,"least":0,"among":id_list(mail::AMONG_MOST + 1)})),
            ("local.meaningNearest", json!({"account":"a","model":MODEL,"query":one,"most":1,"least":0,"among":[-3]})),
        ];
        for (method, args) in refused {
            let answer = ask(&db, method, args.clone()).await;
            assert!(answer.is_err(), "{method} {args} was answered: {answer:?}");
        }
        // Junk of every kind, for every method, is refused or answered, never fatal.
        let junk =
            [json!(null), json!(1), json!("x"), json!([1]), json!({"account":{"a":1}}), json!({"account":"a","model":[],"query":{},"vectors":{}})];
        for method in meanings::METHODS {
            for args in &junk {
                let _ = ask(&db, method, args.clone()).await;
            }
        }
        // Nothing refused was kept.
        assert_eq!(ask(&db, "local.meaningState", json!({"account":"a"})).await?["count"], 0);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_largest_addition_and_search_are_taken() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        // As many of the widest vectors as one addition's base64 holds.
        let most = meanings::ADD_MOST.min(meanings::ADD_TEXT_MOST / encoded(&vector(0, mail::DIMS_MOST)).len());
        let widest: Vec<Value> = (0..most as u64).map(|id| json!([id, encoded(&vector(id, mail::DIMS_MOST))])).collect();
        let added = ask(&db, "local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":widest})).await?;
        assert_eq!(added, json!({"added":most}));
        let among: Vec<u64> = (0..mail::AMONG_MOST as u64).collect();
        let query = encoded(&vector(1, mail::DIMS_MOST));
        let found = ask(
            &db,
            "local.meaningNearest",
            json!({"account":"a","model":MODEL,"query":query,"most":mail::NEAREST_MOST,"least":i32::MIN,"among":among}),
        )
        .await?;
        assert_eq!(found["count"], most);
        let itself = vector(1, mail::DIMS_MOST);
        assert_eq!(found["hits"][0], json!([1, likeness(&itself, &itself).ok_or("no likeness")?]));
        holds_no_vector(&found, mail::DIMS_MOST);
        db.close().await?;
        Ok(())
    })
}
