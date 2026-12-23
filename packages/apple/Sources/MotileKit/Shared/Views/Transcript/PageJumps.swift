import Foundation

/// Which way out of a bot's page shows over it: only far down the page, the one the user scrolls
/// toward, until they rest.
struct PageJumps {
    enum Way { case top, bottom }

    /// How many screens down the page the ways out start to show.
    private static let far: CGFloat = 3
    /// How far a scroll goes the other way before it counts as turned around.
    private static let turn: CGFloat = 24
    /// How long after the last scroll they stay.
    static let rest: TimeInterval = 3

    private(set) var shown: Way?
    private var heading: Way?
    private var above: CGFloat = 0
    /// The furthest the viewport came the way it is heading, or where it rested.
    private var furthest: CGFloat = 0

    /// Follows the viewport to `offset`, and says whether it moved. A bounce past an edge is no move.
    @discardableResult
    mutating func follow(offset: CGFloat, content: CGFloat, screen: CGFloat) -> Bool {
        guard screen > 0 else { return false }
        let most = max(0, content - screen)
        let now = min(max(0, offset), most)
        let moved = now != above
        above = now
        head()
        let isFar = above >= screen * Self.far
        switch heading {
        case .top where isFar: shown = .top
        case .bottom where isFar && most - above >= screen: shown = .bottom
        default: shown = nil
        }
        return moved
    }

    /// The user stopped scrolling a while ago.
    mutating func rested() {
        shown = nil
        heading = nil
        furthest = above
    }

    private mutating func head() {
        let way: Way = above > furthest ? .bottom : .top
        guard above != furthest, way == heading || abs(above - furthest) >= Self.turn else { return }
        heading = way
        furthest = above
    }
}
