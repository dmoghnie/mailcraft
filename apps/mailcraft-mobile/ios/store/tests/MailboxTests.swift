import XCTest

@testable import MailCraft

@available(iOS 26.0, *)
@MainActor
final class MailboxTests: XCTestCase {
  func testDurableMailboxesAndIsolation() async throws {
    var host = StorageHost()
    typealias Fields = [String: Any]
    func call(_ method: String, _ auth: Fields, _ values: Fields = [:], denied: Bool = false)
      async throws -> Fields
    {
      let args = auth.merging(values) { _, new in new }
      let result = try await host.perform([
        "method": "call", "params": ["name": method, "arguments": args],
      ])
      if denied {
        XCTAssertNotNil(result["error"], method)
        XCTAssertNil(result["value"], method)
        return [:]
      }
      XCTAssertNil(result["error"], method)
      return try XCTUnwrap(result["value"] as? Fields, method)
    }
    func session() async throws -> Fields {
      try await call("start_session", [:], ["agent": "synthetic", "run": UUID().uuidString])
    }
    let a = try await session()
    let b = try await session()
    let c = try await session()
    let aid = try XCTUnwrap(a["session"] as? Int)
    let bid = try XCTUnwrap(b["session"] as? Int)
    let cid = try XCTUnwrap(c["session"] as? Int)
    XCTAssertEqual(Set([aid, bid, cid]).count, 3)
    _ = try await call("write_scratch", a, ["name": "private", "value": "A"])
    _ = try await call("write_scratch", b, ["name": "private", "value": "B"])
    _ = try await call("read_scratch", b, ["session": aid, "name": "private"], denied: true)
    let direct = try await call("create_conversation", a, ["recipients": [bid]])
    let group = try await call("create_conversation", a, ["recipients": [bid, cid]])
    let did = try XCTUnwrap(direct["conversation"] as? Int)
    let gid = try XCTUnwrap(group["conversation"] as? Int)
    XCTAssertNotEqual(did, gid)
    let directArgs: Fields = [
      "conversation": did, "request": "direct-1", "body": "synthetic direct",
    ]
    let groupArgs: Fields = ["conversation": gid, "request": "group-1", "body": "synthetic group"]
    let dm = try await call("send_message", a, directArgs)
    let gm = try await call("send_message", a, groupArgs)
    let mid = try XCTUnwrap(gm["message"] as? Int)
    XCTAssertNotNil(dm["message"])
    await host.close()
    host = StorageHost()
    let redelivery = try await call("send_message", a, groupArgs)
    XCTAssertEqual(redelivery["message"] as? Int, mid)
    func read(_ auth: Fields, _ id: Int, _ cursor: Int = 0) async throws -> [Fields] {
      let v = try await call(
        "read_messages", auth, ["conversation": id, "after": cursor, "limit": 5])
      return try XCTUnwrap(v["messages"] as? [Fields])
    }
    let dmRead = try await read(b, did)
    let gmRead = try await read(c, gid)
    let bGroup = try await read(b, gid)
    XCTAssertEqual(dmRead.compactMap { $0["body"] as? String }, ["synthetic direct"])
    XCTAssertEqual(gmRead.compactMap { $0["body"] as? String }, ["synthetic group"])
    XCTAssertEqual(bGroup.count, 1)
    let tail = try await read(c, gid, mid)
    XCTAssertTrue(tail.isEmpty)
    _ = try await call(
      "read_messages", c, ["conversation": did, "after": 0, "limit": 5], denied: true)
    let scratchA = try await call("read_scratch", a, ["name": "private"])
    let scratchB = try await call("read_scratch", b, ["name": "private"])
    XCTAssertEqual(scratchA["value"] as? String, "A")
    XCTAssertEqual(scratchB["value"] as? String, "B")
    await host.close()
  }
}
