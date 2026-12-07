import XCTest

@testable import MailCraft

@available(iOS 26.0, *)
@MainActor final class VectorIndexTests: XCTestCase {
  func testLargePartitionAndExactFallbackSurviveAColdReopen() async throws {
    typealias Fields = [String: Any]
    var host = StorageHost()
    func call(_ name: String, _ scope: Fields, _ fields: Fields) async throws -> Fields {
      let args = scope.merging(fields) { _, value in value }
      let response = try await host.perform([
        "method": "call", "params": ["name": name, "arguments": args],
      ])
      XCTAssertNil(response["error"], name)
      return try XCTUnwrap(response["value"] as? Fields, name)
    }
    func session() async throws -> Fields {
      try await call("start_session", [:], ["agent": "vector fixture", "run": UUID().uuidString])
    }
    let a = try await session()
    let b = try await session()
    let flat = Array(repeating: 1, count: 32)
    let target = [1] + Array(repeating: 0, count: 31)
    let model = "synthetic-32"
    func remember(_ scope: Fields, _ value: [Int], _ body: String, _ group: String) async throws {
      let reply = try await call(
        "remember", scope, ["embedding": value, "body": body, "model": group])
      XCTAssertNotNil(reply["id"], "remember")
    }
    func nearest(_ scope: Fields, _ value: [Int], _ limit: Int) async throws -> [String] {
      let reply = try await call(
        "nearest", scope, ["model": model, "embedding": value, "limit": limit])
      let rows = try XCTUnwrap(reply["memories"] as? [[Any]])
      return try rows.map { try XCTUnwrap($0.last as? String) }
    }
    try await remember(a, [1, 0], "two dimensions", model)
    try await remember(b, target, "private", model)
    try await remember(a, target, "other model", "different")
    for n in 0..<520 { try await remember(a, flat, "tie-\(n)", model) }
    try await remember(a, target, "unique target", model)
    await host.close()
    host = StorageHost()
    let exact = try await nearest(a, target, 20)
    XCTAssertEqual(exact.first, "unique target")
    let rank = try await nearest(a, target, 1)
    XCTAssertEqual(rank, ["unique target"])
    let tied = try await nearest(a, flat, 8)
    XCTAssertEqual(tied, (0..<8).map { "tie-\($0)" })
    let mixed = try await nearest(a, [1, 0], 8)
    XCTAssertEqual(mixed, ["two dimensions"])
    let privateRows = try await nearest(b, target, 8)
    XCTAssertEqual(privateRows, ["private"])
    await host.close()
    host = StorageHost()
    let reopened = try await nearest(a, target, 1)
    XCTAssertEqual(reopened, ["unique target"])
    await host.close()
  }
}
