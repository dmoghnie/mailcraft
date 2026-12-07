import Foundation

struct StorageMessage: Codable, Sendable {
  let json: String
  struct Reply: Codable, Sendable { let json: String }
}
