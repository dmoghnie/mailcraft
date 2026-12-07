import ExtensionFoundation
import Foundation
import XPC

@available(iOS 26.0, *)
extension AppExtensionPoint {
  @Definition static var agentStore: AppExtensionPoint {
    Name("agentStore")
    EnhancedSecurity()
  }
}

/// The containing app sends only typed store operations to its own signed extension.
@available(iOS 26.0, *)
@MainActor final class StorageHost {
  // Every chat uses the same app-group cluster. A new host must wait for the old peer.
  private static var retirement: (id: UUID, task: Task<Void, Never>)?
  private var closing: Task<Void, Never>?
  private var process: AppExtensionProcess?
  private var session: XPCSession?
  private var generation = UUID()
  private var starting: Task<XPCSession, Error>?

  private func connect() async throws -> XPCSession {
    let beforeWait = generation
    if let retirement = Self.retirement { await retirement.task.value }
    guard beforeWait == generation else { throw CancellationError() }
    if let session { return session }
    if let starting { return try await starting.value }
    let expected = generation
    let task = Task { @MainActor in
      let monitor = try await AppExtensionPoint.Monitor(appExtensionPoint: .agentStore)
      guard let identity = monitor.identities.first else { throw CocoaError(.fileNoSuchFile) }
      let process = try await AppExtensionProcess(
        configuration: .init(
          appExtensionIdentity: identity,
          onInterruption: { [weak self] in
            Task { @MainActor in
              guard self?.generation == expected else { return }
              self?.invalidate()
            }
          }))
      guard generation == expected else {
        process.invalidate()
        throw CancellationError()
      }
      let session = try process.makeXPCSession()
      do { try session.activate() } catch {
        process.invalidate()
        throw error
      }
      self.process = process
      self.session = session
      return session
    }
    starting = task
    defer { if generation == expected { starting = nil } }
    return try await task.value
  }
  func perform(_ payload: [String: Any]) async throws -> [String: Any] {
    let peer = try await connect()
    return try await send(payload, to: peer)
  }
  private func send(_ payload: [String: Any], to peer: XPCSession) async throws -> [String: Any] {
    let data = try JSONSerialization.data(withJSONObject: payload)
    guard data.count <= 512 * 1024, let json = String(data: data, encoding: .utf8) else {
      throw CocoaError(.fileReadTooLarge)
    }
    let answer: StorageMessage.Reply = try await withCheckedThrowingContinuation { continuation in
      do {
        try peer.send(StorageMessage(json: json)) { result in
          do {
            continuation.resume(returning: try result.get().decode(as: StorageMessage.Reply.self))
          } catch { continuation.resume(throwing: error) }
        }
      } catch { continuation.resume(throwing: error) }
    }
    guard let result = answer.json.data(using: .utf8), result.count <= 512 * 1024,
      let response = try JSONSerialization.jsonObject(with: result) as? [String: Any]
    else { throw CocoaError(.fileReadCorruptFile) }
    return response
  }
  func close() async {
    if let closing {
      await closing.value
      return
    }
    guard let peer = session else {
      invalidate()
      return
    }
    let expected = generation
    let previous = Self.retirement?.task
    let task = Task { @MainActor in
      if let previous { await previous.value }
      let reply = try? await send(["method": "close"], to: peer)
      if reply?["value"] is NSNull {
        // Only this peer may retire. Its voluntary exit completes the second request.
        _ = try? await send(["method": "retire"], to: peer)
      }
      if generation == expected { invalidate() }
    }
    closing = task
    Self.retirement = (expected, task)
    await task.value
    if Self.retirement?.id == expected { Self.retirement = nil }
    closing = nil
  }
  private func invalidate() {
    generation = UUID()
    starting?.cancel()
    starting = nil
    session?.cancel(reason: "Agent storage closed")
    session = nil
    process?.invalidate()
    process = nil
  }
}
