import Foundation
import Security

/// The user and password of each Mac server's lock screen, kept in this device's keychain.
enum ScreenCredentials {
    struct Kept: Codable, Equatable {
        let user: String
        let password: String
    }

    private static let service = "app.motile.screen"

    static func load(_ serverID: String) -> Kept? {
        var search = query(serverID)
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        #if os(macOS)
        // The Mac app has no keychain group of its own; a build signed otherwise is never asked about.
        search[kSecUseAuthenticationUI as String] = kSecUseAuthenticationUIFail
        #endif
        var found: CFTypeRef?
        guard SecItemCopyMatching(search as CFDictionary, &found) == errSecSuccess, let data = found as? Data else { return nil }
        return try? JSONDecoder().decode(Kept.self, from: data)
    }

    static func save(_ kept: Kept, for serverID: String) {
        guard let data = try? JSONEncoder().encode(kept), load(serverID) != kept else { return }
        SecItemDelete(query(serverID) as CFDictionary)
        var item = query(serverID)
        item[kSecValueData as String] = data
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(item as CFDictionary, nil)
    }

    /// Keeps the user, to fill in the next time, without the password that was refused.
    static func forgetPassword(_ serverID: String) {
        guard let kept = load(serverID) else { return }
        save(Kept(user: kept.user, password: ""), for: serverID)
    }

    private static func query(_ serverID: String) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: serverID,
        ]
        #if os(iOS)
        query[kSecUseDataProtectionKeychain as String] = true
        #endif
        return query
    }
}
