import XCTest

@testable import MotileKit

/// The orders of what a blank tab offers and of a bot's tabs, as they are saved and dragged.
final class PanelOrderTests: XCTestCase {
    func testDropsWhatIsUnknownAndAddsWhatIsNewInItsPlace() {
        let loaded = PanelOrder.launcher.loaded(["diff", "gone", "agents", "diff", "ricrac", "files"])
        XCTAssertEqual(loaded, [.diff, .pullRequest, .pullRequests, .actions, .linear, .agents, .newSideChat, .highlights, .ricrac, .media, .screen, .files, .newTerminal])
    }

    func testMovesARowAmongTheShownOnes() {
        let order: [PanelTab] = [.agents, .files, .diff, .pullRequest, .pullRequests, .linear, .ricrac]
        let shown: [PanelTab] = [.agents, .files, .diff, .pullRequest, .linear]
        XCTAssertEqual(
            PanelOrder.moved(order, .agents, to: 3, among: shown),
            [.files, .diff, .pullRequest, .pullRequests, .agents, .linear, .ricrac])
        XCTAssertEqual(
            PanelOrder.moved(order, .files, to: 4, among: shown),
            [.agents, .diff, .pullRequest, .pullRequests, .linear, .files, .ricrac])
        XCTAssertEqual(
            PanelOrder.moved(order, .linear, to: 0, among: shown),
            [.linear, .agents, .files, .diff, .pullRequest, .pullRequests, .ricrac])
    }

    func testABotsTabsStartInTheirOrderAndKeepTheScreenInPlaceWhereItIsHidden() {
        XCTAssertEqual(PanelOrder.bot.loaded([]), [.routines, .media, .highlights, .pages, .agents, .screen, .memory, .files])
        let order = PanelOrder.bot.loaded([])
        let shown = order.filter { $0 != .screen }
        XCTAssertEqual(PanelOrder.moved(order, .files, to: 0, among: shown), [.files, .routines, .media, .highlights, .pages, .agents, .screen, .memory])
        XCTAssertEqual(PanelOrder.moved(order, .routines, to: 6, among: shown), [.media, .highlights, .pages, .agents, .screen, .memory, .files, .routines])
    }
}
