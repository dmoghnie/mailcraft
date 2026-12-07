import Darwin
import ExtensionFoundation
import Foundation
import MailCraftCore
import XPC

@main struct AgentStoreExtension: AppExtension {
  @AppExtensionPoint.Bind var point: AppExtensionPoint {
    AppExtensionPoint.Identifier(host: "io.github.zidan44.MailCraft", name: "agentStore")
  }
  var configuration: some AppExtensionConfiguration {
    ConnectionHandler(onSessionRequest: { request in request.accept { _ in StorageService() } })
  }
}

private struct StorageService: XPCPeerHandler, Sendable {
  private static let worker = SerialStorage()
  func handleIncomingRequest(_ message: StorageMessage) -> (any Encodable)? {
    Self.worker.answer(message)
  }
}

private final class SerialStorage: @unchecked Sendable {
  private let queue = DispatchQueue(label: "MailCraft agent database")
  private var closed = false
  private var cluster: URL?
  private var drain: DispatchSourceRead?
  func answer(_ message: StorageMessage) -> StorageMessage.Reply {
    queue.sync {
      do {
        guard message.json.utf8.count <= 512 * 1024 else { throw CocoaError(.fileReadTooLarge) }
        // Tool discovery and closing an unused helper never initialize a database.
        let data = Data(message.json.utf8)
        let method =
          (try JSONSerialization.jsonObject(with: data) as? [String: Any])?["method"] as? String
        if closed {
          // The host already acknowledged the PostgreSQL shutdown. A closed backend cannot
          // reopen inside this process, which ExtensionFoundation can otherwise reuse.
          if method == "retire" { Darwin.exit(EXIT_SUCCESS) }
          return .init(json: #"{"error":"Agent storage is closed"}"#)
        }
        if method == "call", cluster == nil { cluster = try prepare() }
        guard let ptr = mailcraft_store_request(cluster?.path ?? "", message.json) else {
          throw CocoaError(.fileReadUnknown)
        }
        defer { mailcraft_free(ptr) }
        let result = String(cString: ptr)
        if method == "close",
          let reply = try JSONSerialization.jsonObject(with: Data(result.utf8)) as? [String: Any]
        {
          closed = reply["value"] is NSNull
        }
        return .init(json: result)
      } catch { return .init(json: #"{"error":"Could not initialize local agent storage"}"#) }
    }
  }
  private func prepare() throws -> URL {
    let fm = FileManager.default
    guard
      let root = fm.containerURL(
        forSecurityApplicationGroupIdentifier: "group.io.github.zidan44.MailCraft.agentstore"),
      let executable = Bundle.main.executableURL
    else { throw CocoaError(.fileNoSuchFile) }
    let directory = root.appendingPathComponent("agent-store-pg17", isDirectory: true)
    try fm.createDirectory(
      at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    var backup = URLResourceValues()
    backup.isExcludedFromBackup = true
    var privateDirectory = directory
    try privateDirectory.setResourceValues(backup)
    let cluster = directory.appendingPathComponent("cluster", isDirectory: true)
    if !fm.fileExists(atPath: cluster.path) {
      let staged = directory.appendingPathComponent(UUID().uuidString, isDirectory: true)
      defer { try? fm.removeItem(at: staged) }
      try fm.copyItem(at: Bundle.main.bundleURL.appendingPathComponent("BlankCluster"), to: staged)
      try fm.setAttributes([.posixPermissions: 0o700], ofItemAtPath: staged.path)
      try fm.moveItem(at: staged, to: cluster)
    }
    let runtime = directory.appendingPathComponent("runtime", isDirectory: true)
    let bin = runtime.appendingPathComponent("bin", isDirectory: true)
    try fm.createDirectory(at: bin, withIntermediateDirectories: true)
    let marker = runtime.appendingPathComponent(".extracted")
    if !fm.fileExists(atPath: marker.path) { try Data().write(to: marker, options: .atomic) }
    let target = bin.appendingPathComponent("postgres")
    let staged = bin.appendingPathComponent(UUID().uuidString)
    try fm.createSymbolicLink(at: staged, withDestinationURL: executable)
    defer { try? fm.removeItem(at: staged) }
    guard rename(staged.path, target.path) == 0, setenv("PGLITE_RUNTIME_DIR", runtime.path, 1) == 0
    else { throw CocoaError(.fileWriteUnknown) }
    if drain == nil { try prepareOutput() }
    return cluster
  }
  private func prepareOutput() throws {
    // The backend expects fd 1 to support socket events. XPC retains its own transport.
    var pair = [Int32](repeating: -1, count: 2)
    guard socketpair(AF_UNIX, SOCK_STREAM, 0, &pair) == 0 else {
      throw CocoaError(.fileWriteUnknown)
    }
    defer { Darwin.close(pair[0]) }
    let reader = pair[1]
    guard dup2(pair[0], STDOUT_FILENO) >= 0 else {
      Darwin.close(reader)
      throw CocoaError(.fileWriteUnknown)
    }
    let source = DispatchSource.makeReadSource(
      fileDescriptor: reader, queue: .global(qos: .utility))
    source.setEventHandler {
      var bytes = [UInt8](repeating: 0, count: 8192)
      _ = read(reader, &bytes, bytes.count)
    }
    source.setCancelHandler { Darwin.close(reader) }
    source.resume()
    drain = source
  }
}
