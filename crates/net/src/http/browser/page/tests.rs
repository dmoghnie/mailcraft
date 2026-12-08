//! Chromium can temporarily detach its rendering page while navigating between documents.
use super::*;
use std::net::TcpListener;

fn fixture_page(address: SocketAddr) -> Page {
    let stream = TcpStream::connect(address).unwrap();
    let (socket, _) = tungstenite::client(format!("ws://{address}/fixture"), stream).unwrap();
    Page {
        socket,
        _proxy: super::super::proxy::Proxy::start(vec![]).unwrap(),
        context: "private".into(),
        session: "page".into(),
        main_frame: "root".into(),
        target: "fixture".into(),
        next_id: 0,
        viewport_size: None,
        inspector: inspector::Inspector::new(Default::default()),
    }
}

#[test]
fn renderer_transition_retries_frame_reads_without_replaying_user_input() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        for (method, available) in [
            ("Page.getNavigationHistory", false),
            ("Page.getNavigationHistory", true),
            ("Page.captureScreenshot", false),
            ("Page.captureScreenshot", true),
            ("Input.insertText", false),
        ] {
            let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(request["method"], method);
            let mut reply = json!({"id":request["id"],"sessionId":"page"});
            if available {
                reply["result"] = json!({"ready":true});
            } else {
                reply["error"] = json!({"code":-32000,"message":"Not attached to an active page"});
            }
            socket.send(Message::text(reply.to_string())).unwrap();
        }
    });
    let mut page = fixture_page(address);
    let deadline = Instant::now() + Duration::from_secs(3);
    for method in ["Page.getNavigationHistory", "Page.captureScreenshot"] {
        assert_eq!(page.call(method, json!({}), deadline).unwrap()["ready"], true);
    }
    assert!(page.call("Input.insertText", json!({"text":"fixture"}), deadline).unwrap_err().to_string().contains("changed during this action"));
    server.join().unwrap();
}

#[test]
fn late_screenshot_cannot_replace_a_new_frame() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(request["method"], "Page.captureScreenshot");
            ids.push(request["id"].clone());
        }
        for (id, frame) in ids.into_iter().zip(["expired", "current"]) {
            socket.send(Message::text(json!({"id":id,"sessionId":"page","result":{"frame":frame}}).to_string())).unwrap();
        }
    });
    let mut page = fixture_page(address);
    let value = page.call("Page.captureScreenshot", json!({}), Instant::now() + Duration::from_secs(10)).unwrap();
    assert_eq!(value["frame"], "current");
    server.join().unwrap();
}

#[test]
fn script_navigation_waits_for_the_new_document_before_reading_it() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let frame = |loader| json!({"frameTree":{"frame":{"loaderId":loader}}});
        for (method, result) in [
            ("Page.getFrameTree", frame("previous")),
            ("Page.navigate", json!({"frameId":"root","loaderId":"current"})),
            ("Page.getFrameTree", frame("previous")),
            ("Page.getFrameTree", frame("current")),
            ("Runtime.evaluate", json!({"result":{"value":"loading"}})),
            ("Page.getFrameTree", frame("current")),
            ("Runtime.evaluate", json!({"result":{"value":"interactive"}})),
        ] {
            let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(request["method"], method);
            socket.send(Message::text(json!({"id":request["id"],"sessionId":"page","result":result}).to_string())).unwrap();
        }
    });
    fixture_page(address).navigate("https://fixture.test/", Instant::now() + Duration::from_secs(3)).unwrap();
    server.join().unwrap();
}

#[test]
fn a_closed_driver_socket_ends_the_retained_session() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket.read().unwrap();
        socket.close(None).unwrap();
    });
    assert!(matches!(fixture_page(address).call("Page.getFrameTree", json!({}), Instant::now() + Duration::from_secs(3)), Err(NetError::Closed(_))));
    server.join().unwrap();
}

#[test]
fn only_the_owned_targets_detachment_ends_its_session() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
        let detached = |session| json!({"method":"Target.detachedFromTarget","params":{"sessionId":session}});
        socket.send(Message::text(detached("other").to_string())).unwrap();
        socket.send(Message::text(json!({"id":request["id"],"sessionId":"page","result":{}}).to_string())).unwrap();
        socket.read().unwrap();
        socket.send(Message::text(detached("page").to_string())).unwrap();
    });
    let mut page = fixture_page(address);
    let deadline = Instant::now() + Duration::from_secs(3);
    assert!(page.call("Page.getFrameTree", json!({}), deadline).is_ok());
    assert!(matches!(page.call("Page.getFrameTree", json!({}), deadline), Err(NetError::Closed(_))));
    server.join().unwrap();
}

#[test]
fn semantic_click_aborts_if_the_document_changes_after_hit_testing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let frame = |loader| json!({"frameTree":{"frame":{"loaderId":loader}}});
        for (method, result) in [
            ("Page.getFrameTree", frame("before")),
            (
                "Accessibility.getFullAXTree",
                json!({"nodes":[{"role":{"value":"button"},"name":{"value":"Submit"},"ignored":false,"backendDOMNodeId":7}]}),
            ),
            ("DOM.resolveNode", json!({"object":{"objectId":"element"}})),
            ("Runtime.callFunctionOn", json!({"result":{"value":{"x":10,"y":10}}})),
            ("Runtime.releaseObjectGroup", json!({})),
            ("Page.getFrameTree", frame("after")),
        ] {
            let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(request["method"], method);
            socket.send(Message::text(json!({"id":request["id"],"sessionId":"page","result":result}).to_string())).unwrap();
        }
    });
    let mut page = fixture_page(address);
    let error = page.click_role(Some("button"), "Submit", Instant::now() + Duration::from_secs(3)).unwrap_err();
    assert!(error.to_string().contains("document changed before the click"));
    server.join().unwrap();
}
