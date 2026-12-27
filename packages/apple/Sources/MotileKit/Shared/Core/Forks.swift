import Foundation

/// Forks: threads that go on from another one's conversation up to one of its replies, and tell it
/// what was said in them once they are merged back.
extension AppStore {
    /// Whether the thread's replies offer to fork it.
    func forksReplies(of threadID: String?) -> Bool {
        guard let thread = threadID.flatMap(anyThread), !isChat(thread.id), !thread.readOnly, !onRemovedServer(thread) else { return false }
        return server(thread.serverID)?.forks == true
    }

    /// Whether the thread can be forked from its last reply.
    func forks(_ thread: ThreadInfo) -> Bool {
        thread.forks && !thread.running && !thread.deleting
    }

    /// Whether the text forks the thread: `/fork`, or with `$`, then the fork's first message.
    static func asksToFork(_ text: String) -> Bool {
        text.range(of: #"^\s*[/$]fork(\s|$)"#, options: .regularExpression) != nil
    }

    /// Forks the thread after the turn that ended with the item `turn`, or after its last one, and opens
    /// the fork.
    func fork(_ thread: ThreadInfo, after turn: String? = nil) {
        var command: JSON = ["server_id": thread.serverID, "thread_id": thread.id]
        command["turn"] = turn
        core.send("fork", command) { [weak self] result in
            switch result {
            case .success(let answer): self?.openFork(answer)
            case .failure(let error): self?.alert(error)
            }
        }
    }

    /// Opens the fork a `/fork` or a fork button made, once the client has it.
    func openFork(_ answer: JSON) {
        guard answer.optionalString("fork_of") != nil else { return }
        forkToOpen = answer.string("thread_id")
        openForkOnceHere()
    }

    func openForkOnceHere() {
        guard let threadID = forkToOpen, anyThread(threadID) != nil else { return }
        forkToOpen = nil
        showInPlace(threadID)
    }

    /// Has the thread the fork is from tell its agent what was said in the fork with its next message,
    /// and opens that thread.
    func mergeBack(_ fork: ThreadInfo) {
        guard let sourceID = fork.mergesInto else { return }
        request(fork.serverID, ["type": "merge_back", "thread_id": fork.id], done: { [weak self] in self?.showInPlace(sourceID) })
    }

    private func showInPlace(_ threadID: String) {
        openStartedThread(threadID)
        if rightPanel.isMaximized { rightPanel.isOpen = false }
        focusComposer()
    }
}
