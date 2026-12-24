import SwiftUI

/// What the last git action or project add did, what was refused, or an alert of another thread,
/// at the top of the thread, whose shadow `ThreadCorner` casts.
/// What follows is one click away: the push after a commit, the pull request after a push, the
/// thread in a project that was cloned, the clone into a free folder, the thread an alert is about.
struct ToastView: View {
    @Environment(AppStore.self) private var store
    let toast: Toast

    private static let radius = Radius.lg
    private static let padding: CGFloat = 14
    private static let closeSize = ControlSize.regular.height
    private static let titleHeight: CGFloat = scaled(16)
    /// Tucks the close button into the corner, its own corner running along the toast's.
    private static let closeMargin = radius - ControlSize.regular.radius
    private static let trailing = closeMargin + closeSize + 4
    private static let titleSpacing: CGFloat = 4
    /// Starts the output, which runs under the close button, just below it.
    private static let outputTop = closeMargin + closeSize + 2 - padding - titleHeight - titleSpacing

    var body: some View {
        Group {
            if let alert = toast.alert {
                alertContent(alert)
            } else {
                content
            }
        }
        .padding(.vertical, Self.padding)
        .padding(.leading, Self.padding)
        .padding(.trailing, Self.trailing)
        .frame(maxWidth: Platform.scale > 1 ? 440 : 320)
        .background {
            RoundedRectangle(cornerRadius: Self.radius, style: .continuous).fill(Color.themePopover)
        }
        .overlay {
            RoundedRectangle(cornerRadius: Self.radius, style: .continuous).strokeBorder(Color.themeBorderPopover, lineWidth: 1)
        }
        .overlay(alignment: .topTrailing) {
            ActionButton(icon: .x, help: "Close", symbolSize: ControlSize.regular.smallSymbol) { store.dismissToast() }
                .padding(Self.closeMargin)
        }
        // What it says changes as it grows or shrinks, and never shows past its edge meanwhile.
        .clipShape(RoundedRectangle(cornerRadius: Self.radius, style: .continuous))
        .environment(\.surface, .popover)
    }

    /// What the thread did, as its sidebar row says it, then the thread and where it is.
    private func alertContent(_ alert: AlertToast) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Image(alert.kind.symbol, size: .sm)
                Text(alert.kind.label)
                    .font(.ui(.xs, weight: .medium))
            }
            .foregroundStyle(alert.kind.color)
            .frame(height: Self.titleHeight)
            Text(toast.title)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 8)
            let place = [alert.project, alert.serverName].filter { !$0.isEmpty }
            if !place.isEmpty {
                place.dropFirst().reduce(Text(verbatim: place[0])) { line, part in
                    Text("\(line)\(Text(verbatim: " · ").foregroundStyle(Color.themeMutedStrongerForeground))\(part)")
                }
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
                    .padding(.top, 2)
            }
            ActionButton("Open", variant: .primary) { store.openThread(serverId: alert.serverID, threadId: alert.threadID) }
                .padding(.top, 10)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The server the toast says can't connect until it or this client is updated.
    private var incompatible: Server? {
        guard let server = toast.serverID.flatMap({ store.server($0) }), server.isIncompatible else { return nil }
        return server
    }

    /// What git or a project add did.
    private var content: some View {
        let url = toast.url.flatMap { URL(string: $0) }
        return HStack(alignment: .top, spacing: 10) {
            Group {
                if toast.pending {
                    Spinner(size: .md)
                } else if incompatible != nil {
                    Image(.triangleAlert, size: .md)
                        .foregroundStyle(Color.themeWarning)
                } else {
                    Image(toast.failed ? .circleAlert : .circleCheck, size: .md)
                        .foregroundStyle(toast.failed ? Color.themeDestructive : Color.themeSuccess)
                }
            }
            .frame(height: Self.titleHeight)
            VStack(alignment: .leading, spacing: Self.titleSpacing) {
                Text(toast.title)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(incompatible == nil ? Color.themeForeground : Color.themeWarning)
                    .frame(minHeight: Self.titleHeight)
                if let description = toast.description {
                    if toast.failed, incompatible == nil, toast.cloneAs == nil {
                        output(description)
                    } else {
                        Text(description)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(incompatible == nil ? 2 : nil)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                let buttons = actions(url: url)
                if !buttons.isEmpty {
                    HStack(spacing: 0) {
                        ForEach(Array(buttons.enumerated()), id: \.offset) { index, button in
                            ActionButton(
                                button.title, variant: button.prominent ? .primary : .secondary,
                                margin: .sharing(Self.actionGap, at: index, of: buttons.count), action: button.run
                            )
                        }
                    }
                    .padding(.top, 6)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    /// The room between the buttons' lights, which their presses share.
    private static let actionGap: CGFloat = 8

    private func actions(url: URL?) -> [(title: String, prominent: Bool, run: () -> Void)] {
        var actions: [(title: String, prominent: Bool, run: () -> Void)] = []
        if let url {
            actions.append(("View PR", toast.nextLabel == nil, { store.showPullRequest(url) }))
        }
        if let next = toast.nextLabel {
            actions.append((next, true, { store.runNextGit() }))
        }
        if toast.projectID != nil {
            actions.append(("Open Project", true, { store.openToastProject() }))
        }
        if toast.threadID != nil {
            actions.append(("Open", true, { store.openToastThread() }))
        }
        if let retry = toast.cloneAs {
            actions.append(("Clone as \(retry.folder)", true, { store.cloneAgain() }))
        }
        if let server = incompatible {
            let app = server.state == .clientOutdated
            actions.append((app ? "Update App" : "Update", true, { app ? store.updater.update() : store.update(server) }))
        }
        return actions
    }

    private static let outputFont = PlatformFont.uiMono(.xs)
    private static let outputPadding: CGFloat = scaled(8)
    /// Eight lines of output and the room around them.
    private static let outputHeight = (outputFont.textLineHeight + 2) * 8 + outputPadding * 2

    /// What git printed, scrolled to its end, where a hook says what it found.
    private func output(_ text: String) -> some View {
        FadingScroll(maxHeight: Self.outputHeight, anchor: .bottom, padding: Self.outputPadding) {
            Text(text)
                .font(.ui(.xs, design: .monospaced))
                .foregroundStyle(Color.themeMutedForeground)
                .lineSpacing(2)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .box(in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous), bordered: true)
        .padding(.top, Self.outputTop)
        .padding(.trailing, Self.padding - Self.trailing)
    }
}

/// What a shortcut did, on a card of the toast's kind, for a moment.
struct NoticeView: View {
    @Environment(\.colorScheme) private var scheme
    let notice: Notice

    private static let radius = Radius.lg

    var body: some View {
        HStack(spacing: 10) {
            Image(symbol, size: .md)
                .foregroundStyle(Color.themeMutedForeground)
            Text(title)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
        }
        .padding(.vertical, 10)
        .padding(.horizontal, 14)
        .background {
            RoundedRectangle(cornerRadius: Self.radius, style: .continuous).fill(Color.themePopover)
        }
        .overlay {
            RoundedRectangle(cornerRadius: Self.radius, style: .continuous).strokeBorder(Color.themeBorderPopover, lineWidth: 1)
        }
        .clipShape(RoundedRectangle(cornerRadius: Self.radius, style: .continuous))
        .environment(\.surface, .popover)
    }

    private var symbol: Symbol {
        switch notice {
        case .theme(.system): .monitor
        case .theme(.light): .sun
        case .theme(.dark): .moon
        case .copied: .copy
        }
    }

    /// The system's theme says which it is now, as following it may change nothing on screen.
    private var title: String {
        switch notice {
        case .theme(.system): "Theme: System (\(scheme == .dark ? "Dark" : "Light"))"
        case .theme(let appearance): "Theme: \(appearance.label)"
        case .copied(let title): title
        }
    }
}
