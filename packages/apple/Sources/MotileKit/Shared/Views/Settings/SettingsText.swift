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

    static let answerDialogsCaption = "With computer use on, agents answer system dialogs themselves."
    static let autoApproveCaption = "Agents with full access never wait for an approval: your server allows whatever they still ask for. Questions and plans still wait for you."
    static let autoUpdateCaption = "A server installs each new release of Motile and of its providers as it comes out, and restarts once no agent works there."

    static let availabilityCaption = "A server that is always on never goes to sleep by itself. One that is sometimes on may while no agent works there, and shows as off while it can't be reached, with its threads as they last were."

    static let restoredBotsCaption = "Their routines stay paused until you turn them on."

    static let noBotTakersCaption = "They can be restored once a server that backs up to your bucket has copied them."

    /// The word or two in the chip by its name.
    var statusLabel: String {
        guard !deleting else { return "Deleting" }
        switch state {
        case .connected: return "Connected"
        case .connecting: return "Connecting"
        case .disconnected: return "Offline"
        case .refused: return "Refused"
        case .off: return offLabel
        case .clientOutdated: return "App outdated"
        case .serverOutdated: return "Outdated"
        }
    }

    var installedAgents: String {
        let agents = agents.sorted { $0.key.rawValue < $1.key.rawValue }.map { "\($0.key.name) \($0.value)" }
        return agents.isEmpty ? "no provider installed" : agents.joined(separator: ", ")
    }

    /// Why its accounts can't be shown or changed, if they can't.
    var accountsUnavailable: String? {
        guard state == .connected else { return settingsDescription }
        guard switchesAccounts else { return "Update it to give its providers more accounts" }
        return nil
    }

    func writer(_ purpose: WriterPurpose) -> WriterPick {
        switch purpose {
        case .text: textWriter
        case .dictation: dictationWriter
        case .ask: askWriter
        }
    }

    func writerModel(_ purpose: WriterPurpose) -> ModelInfo? {
        models.first { $0.id == writer(purpose).model }
    }

    func writerModelName(_ purpose: WriterPurpose) -> String {
        writerModel(purpose)?.nameWithProvider ?? "Automatic"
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
        case .dictation: "Dictation Cleanup"
        case .ask: "Ask AI"
        }
    }

    var caption: String {
        switch self {
        case .text: "The model that writes thread titles, branch names, commit messages and pull requests"
        case .dictation: "The model that cleans up what you dictate"
        case .ask: "The model that reads what you ask in the command panel"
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
        return state == .synced ? "\(text) \(when)" : "\(text) · Synced \(when)"
    }
}

extension AgentRelease {
    /// What its row says under the agent's name: "v0.176.0 · v0.177.3 is available", "Updating to
    /// v0.177.3", "Not installed".
    var settingsDescription: String {
        let latest = self.latest.map { "v\($0)" }
        guard let version else {
            return updating ? "Installing" : "Not installed"
        }
        if updating { return latest.map { "Updating to \($0)" } ?? "Updating" }
        guard let latest else { return "v\(version)" }
        guard behind else { return "v\(version) · Up to date" }
        guard updateCommand != nil else { return "v\(version) · \(latest) is available. Update it the way you installed it." }
        return "v\(version) · \(latest) is available"
    }

    /// What its version row says under the version: "Up to date", "v0.177.3 is available".
    var versionStatus: String? {
        let latest = self.latest.map { "v\($0)" }
        guard version != nil else { return updating ? "Installing" : nil }
        if updating { return latest.map { "Updating to \($0)" } ?? "Updating" }
        guard let latest else { return nil }
        guard behind else { return "Up to date" }
        guard updateCommand != nil else { return "\(latest) is available. Update it the way you installed it." }
        return "\(latest) is available"
    }

    /// What its button is called, or nil when it has none: it is up to date, or the server can't
    /// update it.
    var actionTitle: String? {
        guard updateCommand != nil else { return nil }
        if failure != nil { return "Try Again" }
        if version == nil { return "Install" }
        return behind || updating ? "Update" : nil
    }

    var pendingTitle: String { version == nil ? "Installing" : "Updating" }

    /// What its button's tooltip says it runs.
    var actionHelp: String? {
        updateCommand.map { "Runs \($0)" }
    }

    /// The chip beside its name after an update that failed.
    var failureWarning: String? {
        failure == nil ? nil : version == nil ? "Install failed" : "Update failed"
    }
}

extension Server {
    /// What updating its agents does, for a button that updates them all: "Updates Codex and
    /// Claude Code to their newest versions".
    var agentsBehindText: String {
        let names = agentsBehind.map(\.agent.name)
        return "Update \(ListFormatter.localizedString(byJoining: names)) to the newest version"
    }
}

extension Server {
    /// What an agent's row says under its name: who new threads sign in as, and how many other
    /// accounts it has. "Your gateway's accounts", "loop@gmail.com and 1 more".
    func accountsSummary(of agent: Agent) -> String? {
        let accounts = accounts(of: agent)
        guard let first = accounts.first else { return nil }
        let who = first.gateway ? "Your gateway's accounts" : first.email ?? first.name
        return accounts.count > 1 ? "\(who) and \(accounts.count - 1) more" : who
    }
}

extension AgentAccount {
    /// What it is called among its agent's accounts: the gateway's has no name of its own.
    var settingsName: String {
        gateway ? "Gateway" : name
    }

    /// Nothing works until it is signed in: its sign-in stopped working, or it has none and no
    /// variables. OpenCode's free models work without one.
    var needsSignIn: Bool { signInAgain || (!gateway && email == nil && variables.isEmpty && agent != .opencode) }

    /// "loop@gmail.com · Max", or the providers OpenCode is signed in to.
    var signedInAs: String? { Self.who(email: email, plan: plan) }

    static func who(email: String?, plan: String?) -> String? {
        guard let email, !email.isEmpty else { return nil }
        return [email, plan].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// What signing it in is called, or nil for the gateway's, which signs in on the gateway.
    var signInLabel: String? {
        guard !gateway else { return nil }
        guard agent != .opencode else { return "Add a Provider" }
        return email == nil && !signInAgain ? "Sign In" : "Sign In Again"
    }

    /// What its chip says beside its name while nothing works until it is signed in.
    var signInWarning: String? { signInAgain ? "Sign in again" : needsSignIn ? "Not signed in" : nil }

    /// Nil when there is nothing to say: a default account that isn't signed in says so in its chip.
    func settingsDescription(isDefault: Bool) -> String? {
        let signedIn = signedInAs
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
