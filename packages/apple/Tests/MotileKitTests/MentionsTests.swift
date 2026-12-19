import XCTest

@testable import MotileKit

/// What a server's or a server group's chip keeps of what it names.
final class MentionsTests: XCTestCase {
    func testAGroupsChipKeepsItsGroupAndIconThroughItsAddress() {
        let json: JSON = ["server": ["id": "5f1c-77ab", "icon": "group", "written": "[Minis](motile://server-group/5f1c-77ab)", "group": true] as JSON]
        guard let mention = ChipMention(json: json), case .server(let group) = mention else { return XCTFail("a group's chip names it") }
        XCTAssertTrue(group.group)
        XCTAssertEqual(group.symbol, .group)
        XCTAssertEqual(mention.address, "motile://server-group/5f1c-77ab/group")
        XCTAssertEqual(ChipMention(address: mention.address, written: group.written), mention)
    }

    func testAServersChipStaysAServersThroughItsAddress() {
        let json: JSON = ["server": ["id": "ab12", "icon": "mac-mini", "written": "[studio](motile://server/ab12)"] as JSON]
        guard let mention = ChipMention(json: json), case .server(let server) = mention else { return XCTFail("a server's chip names it") }
        XCTAssertFalse(server.group)
        XCTAssertEqual(server.symbol, .macMini)
        XCTAssertEqual(ChipMention(address: mention.address, written: server.written), mention)
    }
}
