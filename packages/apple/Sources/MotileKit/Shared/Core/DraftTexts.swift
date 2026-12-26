import CryptoKit
import Foundation

/// What is written in the composers, each text under a key of its own, by the thread or the draft it
/// is for. It has a place apart from the client's other defaults: SwiftUI runs every view that has an
/// `@AppStorage` again on any write to those, and this is written with every key typed.
struct DraftTexts {
    private static let prefix = "draft."
    /// Where the versions before kept the texts, all in one dictionary. It is still written when the
    /// client goes to the back or quits, for a user who goes back to one of them.
    private static let formerKey = "drafts"
    /// The digest of each text in that dictionary when this version last read or wrote it, which
    /// tells what a version before changed there since.
    private static let knownKey = "knownDrafts"

    private let texts: UserDefaults
    private let settings: UserDefaults

    init(settings: UserDefaults = .standard, suite: String = "\(Bundle.main.bundleIdentifier ?? "app.motile.motile").drafts") {
        self.settings = settings
        texts = UserDefaults(suiteName: suite) ?? settings
    }

    var all: [String: String] {
        let kept = texts.dictionaryRepresentation().compactMap { key, value in
            key.hasPrefix(Self.prefix) ? (value as? String).map { (String(key.dropFirst(Self.prefix.count)), $0) } : nil
        }
        return Dictionary(kept, uniquingKeysWith: { first, _ in first })
    }

    func text(for key: String) -> String? {
        texts.string(forKey: Self.prefix + key)
    }

    func keep(_ text: String, for key: String) {
        guard !text.isEmpty else { return texts.removeObject(forKey: Self.prefix + key) }
        texts.set(text, forKey: Self.prefix + key)
    }

    func clear() {
        all.keys.forEach { keep("", for: $0) }
        settings.removeObject(forKey: Self.formerKey)
        settings.removeObject(forKey: Self.knownKey)
    }

    /// Takes in what a version before wrote: everything the first time, and after that what it
    /// changed. What it knows is kept last, so that one cut short starts over.
    func takeFormer() {
        let known = settings.dictionary(forKey: Self.knownKey) as? [String: Data]
        guard let former else {
            // Those versions remove the dictionary when they sign out.
            if known != nil, settings.object(forKey: Self.formerKey) == nil { clear() }
            return
        }
        let digests = former.mapValues(Self.digest)
        guard digests != known else { return }
        for (key, text) in former where digests[key] != known?[key] { keep(text, for: key) }
        for key in known?.keys.filter({ former[$0] == nil }) ?? [] { keep("", for: key) }
        settings.set(digests, forKey: Self.knownKey)
    }

    /// Leaves the texts as a version before reads them.
    func leaveForFormer() {
        let texts = all
        guard texts != former ?? [:] else { return }
        settings.set(texts, forKey: Self.formerKey)
        settings.set(texts.mapValues(Self.digest), forKey: Self.knownKey)
    }

    private var former: [String: String]? {
        settings.dictionary(forKey: Self.formerKey) as? [String: String]
    }

    private static func digest(_ text: String) -> Data {
        Data(SHA256.hash(data: Data(text.utf8)))
    }
}
