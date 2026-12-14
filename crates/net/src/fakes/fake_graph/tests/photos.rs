//! Gap 12 against the fake Graph server: people's photos on Exchange Online, as on-premises
//! Exchange's `GetUserPhoto` gives them: a colleague's and the account's own, the fixed size
//! first, none where there's none or where the token isn't allowed to read them.

use super::*;

const ALICE: &str = "alice.moreno@contoso.example";

fn photos(d: &mut Data) -> (Vec<u8>, Vec<u8>) {
    let (alice, me) = (b"\xff\xd8\xff\xe0Alice".to_vec(), b"\x89PNG\r\n\x1a\nMe".to_vec());
    d.photos.push((ALICE.into(), alice.clone()));
    d.photos.push((ME.into(), me.clone()));
    (alice, me)
}

/// A colleague's photo (`/users/{address}`) and the account's own (`/me`), the 96-pixel one
/// asked for first and the one there is where that size isn't offered; someone with none, or
/// what isn't an address, is none; a token not allowed to read photos is none too, not a
/// failure; one too big, or that isn't a picture, is refused; never plain http away from this
/// computer.
#[test]
fn colleagues_and_the_accounts_own_photos_come_from_exchange_online() {
    let mut d = Data { directory_token: Some("dir".into()), ..Default::default() };
    let (alice, me) = photos(&mut d);
    let server = serve(d);
    let photo = |token: &str, who: Option<&str>| crate::graph::user_photo(&server.base, token, who).unwrap();
    assert_eq!(photo(TOKEN, Some("Alice.Moreno@contoso.example")), Some(alice.clone()));
    assert_eq!(photo(TOKEN, None), Some(me.clone()), "the account's own");
    assert_eq!(photo("dir", Some(ALICE)), Some(alice.clone()), "the directory's token reads them too");
    assert_eq!(photo(TOKEN, Some("bob@contoso.example")), None);
    assert_eq!(photo(TOKEN, Some("not an address")), None);
    {
        let d = server.data.lock().unwrap();
        let asked: Vec<&String> = d.calls.iter().filter(|c| c.contains("/photo")).collect();
        assert!(asked[0].ends_with("/photos/96x96/$value") && asked.len() == 5, "{asked:?}");
        assert!(!asked.iter().any(|c| c.contains("not an address")), "{asked:?}");
    }
    // Kept at one size only: the one there is.
    server.data.lock().unwrap().photos_unsized = true;
    assert_eq!(photo(TOKEN, Some(ALICE)), Some(alice.clone()));
    assert!(server.data.lock().unwrap().calls.last().is_some_and(|c| c.ends_with("/photo/$value")));
    // The mail's token not allowed to read photos: none, not a failure; the directory's reads them.
    server.data.lock().unwrap().photos_need_directory = true;
    assert_eq!(photo(TOKEN, Some(ALICE)), None);
    assert_eq!(photo(TOKEN, None), None);
    assert_eq!(photo("dir", None), Some(me));
    // Too big, or not a picture: refused.
    server.data.lock().unwrap().photos.push(("big@contoso.example".into(), vec![0xFF; crate::ews::MAX_PHOTO + 1]));
    assert!(crate::graph::user_photo(&server.base, "dir", Some("big@contoso.example")).is_err());
    assert!(crate::graph::user_photo("http://graph.example/v1.0", TOKEN, Some(ALICE)).is_err());
}

/// Through the worker: a colleague's photo, and the account's own asked by its address, come as
/// the account's answers; someone with none is none.
#[test]
fn the_worker_asks_exchange_online_for_photos() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    let (alice, me) = photos(&mut d);
    let server = serve(d);
    let store = crate::fake::store("graph-photos");
    let mut pool = crate::worker::Pool::new(store, Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account("a1", &server.base), password: Some(Secret(TOKEN.into())) });
    for (email, want) in [(ALICE, Some(alice)), ("ME@contoso.example", Some(me)), ("bob@contoso.example", None)] {
        pool.submit(Job::FetchPhoto { account: "a1".into(), email: email.into() });
        let seen = until(&pool, "the photo", |e| matches!(e, Event::Photo { email: e, .. } if e == email));
        let Some(Event::Photo { photo, error, .. }) = seen.into_iter().rev().find(|e| matches!(e, Event::Photo { .. })) else { panic!() };
        assert_eq!((photo, error), (want, None), "{email}");
    }
    let d = server.data.lock().unwrap();
    assert!(d.calls.iter().any(|c| c == "GET /me/photos/96x96/$value"), "the account's own asked as its own: {:?}", d.calls);
}

/// An account signed in with Microsoft whose mail sign-in may not read photos: once the user
/// allowed the directory, its sign-in reads them; before, none is asked for in the browser.
#[test]
fn photos_are_read_with_the_directorys_sign_in_once_given() {
    let (oauth_base, _token_requests) = token_answers(&[
        ("200 OK", r#"{"access_token":"mail-1","expires_in":3600}"#),
        ("200 OK", r#"{"access_token":"dir-1","refresh_token":"dr2","expires_in":3600}"#),
    ]);
    let mut p = crate::oauth::tests::local(&format!("{oauth_base}/token"));
    p.id = "test-graph-photos".into();
    crate::oauth::TEST_PROVIDERS.lock().unwrap().push(p);
    let mut d = Data { token: Some("mail-1".into()), directory_token: Some("dir-1".into()), photos_need_directory: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    let (alice, _) = photos(&mut d);
    let server = serve(d);
    let store = crate::fake::store("graph-photos-directory");
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store, creds.clone());
    let account = AccountConfig { oauth: Some("test-graph-photos".into()), ..account("a1", &server.base) };
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret("r1".into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let ask = |pool: &mut crate::worker::Pool| {
        pool.submit(Job::FetchPhoto { account: "a1".into(), email: ALICE.into() });
        let seen = until(pool, "the photo", |e| matches!(e, Event::Photo { .. }));
        let Some(Event::Photo { photo, error, .. }) = seen.into_iter().rev().find(|e| matches!(e, Event::Photo { .. })) else { panic!() };
        assert!(error.is_none(), "{error:?}");
        photo
    };
    assert_eq!(ask(&mut pool), None, "the mail's sign-in isn't allowed: none");
    crate::worker::Credentials::set_secret(creds.as_ref(), &account, "directory", "dr1").unwrap();
    assert_eq!(ask(&mut pool), Some(alice));
}
