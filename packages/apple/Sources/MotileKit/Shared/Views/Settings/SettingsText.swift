import Foundation

/// What the settings say of a server, an account and the images kept here, on either client.
extension Server {
    var settingsDescription: String {
        guard !deleting else { return "Deleting" }
        guard state == .connected else { return stateLabel }
        return "Connected · Version \(version) · \(installedAgents)"
    }

    /// It and this client can't read each other until one of them is updated.
    var isIncompatible: Bool {
        state == .clientOutdated || state == .serverOutdated
    }

    var stateLabel: String {
        switch state {
        case .connected: "Connected"
        case .connecting: "Connecting"
        case .disconnected: "Offline"
        case .refused: "This server no longer accepts this \(Platform.device)"
        case .off: offLabel
        case .clientOutdated: "Update the app to connect"
        case .serverOutdated: "Update it to connect"
        }
    }

    /// What a server out of reach is called: "Off" when it is sometimes on.
    var offlineWord: String {
        state == .off ? "Off" : "Offline"
    }

    /// "Off", and when the client last had it, once that is a while ago.
    var offLabel: String {
        guard let offlineSince, Date().timeIntervalSince1970 - offlineSince >= 60 else { return "Off" }
        return "Off · Seen \(Time.ago(offlineSince)) ago"
    }

    /// The first protocol whose servers keep updates for the servers that are off.
    static let queuedUpdatesProtocol = 50

    var availabilityLabel: String {
        sometimesOff ? "Sometimes On" : "Always On"
    }

    static let autoUpdateCaption = "A server installs each new release as it comes out. Its agents keep working; one that has to restart waits for them."

    static let availabilityCaption = "A server that is sometimes on shows as off while it can't be reached, with its threads as they last were."

    /// The word or two in the chip by its name.
    var statusLabel: String {
        guard !deleting else { return "Deleting" }
        switch state {
        case .connected: return "Connected"
        case .connecting: return "Connecting"
        case .disconnected: return "Offline"
        case .refused: return "Refused"
        case .off: return offLabel
        case .clientOutdated: return "App Outdated"
        case .serverOutdated: return "Outdated"
        }
    }

    var installedAgents: String {
        let agents = agents.sorted { $0.key.rawValue < $1.key.rawValue }.map { "\($0.key.name) \($0.value)" }
        return agents.isEmpty ? "no agent installed" : agents.joined(separator: ", ")
    }

    /// Why its accounts can't be shown or changed, if they can't.
    var accountsUnavailable: String? {
        guard state == .connected else { return settingsDescription }
        guard switchesAccounts else { return "Update it to give its agents more accounts" }
        return nil
    }

    func writer(_ purpose: WriterPurpose) -> WriterPick {
        purpose == .text ? textWriter : dictationWriter
    }

    func writerModel(_ purpose: WriterPurpose) -> ModelInfo? {
        models.first { $0.id == writer(purpose).model }
    }

    func writerModelName(_ purpose: WriterPurpose) -> String {
        writerModel(purpose)?.name ?? "Automatic"
    }

    /// The efforts the picked model writes at, "" for automatic first. Only automatic without a
    /// picked model, as the server's pick decides what it runs at.
    func writerEfforts(_ purpose: WriterPurpose) -> [String] {
        [""] + (writerModel(purpose)?.writerEfforts ?? [])
    }

    func writerEffort(_ purpose: WriterPurpose) -> String {
        writer(purpose).effort ?? ""
    }

    /// "Claude Opus 5.5 · High", or "Automatic".
    func writerSummary(_ purpose: WriterPurpose) -> String {
        let effort = writerEffort(purpose)
        return effort.isEmpty ? writerModelName(purpose) : "\(writerModelName(purpose)) · \(Server.writerEffortLabel(effort))"
    }

    static func writerEffortLabel(_ effort: String) -> String {
        effort.isEmpty ? "Automatic" : ComposerView.effortLabel(effort)
    }

    static func writerEffortSymbol(_ effort: String) -> Symbol {
        effort.isEmpty ? .gauge : ComposerView.effortSymbol(effort)
    }
}

extension WriterPurpose {
    var title: String {
        switch self {
        case .text: "Model"
        case .dictation: "Dictation cleanup"
        }
    }

    var caption: String {
        switch self {
        case .text: "The model that writes thread titles, branch names, commit messages and pull requests"
        case .dictation: "The model that cleans up what you dictate"
        }
    }
}

extension [Project] {
    /// The projects every word of the search is found in, by name or path.
    func matching(_ query: String) -> [Project] {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return self }
        return filter { project in
            words.allSatisfy { project.name.localizedCaseInsensitiveContains($0) || project.path.localizedCaseInsensitiveContains($0) }
        }
    }
}

extension ServerSync {
    /// The line under a server, with when it last synced unless it is copying now.
    func line(now: Double) -> String {
        guard state != .copying, let syncedAt else { return text }
        let ago = Time.ago(syncedAt, now: now)
        let when = ago == "now" ? "just now" : "\(ago) ago"
        return state == .synced ? "\(text) \(when)" : "\(text) · synced \(when)"
    }
}

extension AgentAccount {
    /// "Claude Code · Work". The Gateway account has no name of its own to show: the gateway's symbol
    /// after its agent's says it.
    var settingsTitle: String {
        gateway ? agent.name : "\(agent.name) · \(name)"
    }

    /// It signs in with no sign-in and no variables, so nothing works until it is signed in.
    var needsSignIn: Bool { !gateway && email == nil && variables.isEmpty }

    /// What signing it in is called, or nil for the gateway's, which signs in on the gateway.
    var signInLabel: String? {
        guard !gateway else { return nil }
        return email == nil ? "Sign In" : "Sign In Again"
    }

    /// What its chip says beside its name while nothing works until it is signed in.
    var signInWarning: String? { needsSignIn ? "Not signed in" : nil }

    /// Nil when there is nothing to say: a default account that isn't signed in says so in its chip.
    func settingsDescription(isDefault: Bool) -> String? {
        let signedIn = email.map { [$0, plan].compactMap { $0 }.joined(separator: " · ") }
        let who = gateway ? "Your gateway's accounts" : signedIn ?? (variables.isEmpty ? nil : "Signs in with its variables")
        let parts = [isDefault ? "Default" : nil, who, gateway || folder.isEmpty ? nil : folder].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}

extension AppStore {
    /// The servers keep every image and video; the ones kept here only make threads open with them.
    var mediaStorageDescription: String {
        guard mediaStorage != nil else { return "Kept on this \(Platform.device) so threads open with them" }
        return "\(mediaStorageUsed) on this \(Platform.device). Your servers keep them all."
    }

    var mediaStorageUsed: String {
        guard let storage = mediaStorage else { return "" }
        let formatter = ByteCountFormatter()
        formatter.countStyle = .file
        formatter.allowsNonnumericFormatting = false
        return "\(formatter.string(fromByteCount: storage.used)) of \(formatter.string(fromByteCount: storage.limit))"
    }

    static func steersDescription(_ steers: Bool) -> String {
        steers ? "The agent reads it at once, in the turn that runs." : "Waits for the turn to end and starts the next one."
    }
}
