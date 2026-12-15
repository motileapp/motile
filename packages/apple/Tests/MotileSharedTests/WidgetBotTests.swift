import CoreGraphics
import Foundation
import Testing

@testable import MotileShared

/// A face off its grid's middle: a 10 by 6 box at (2, 4), with one eye, stroked 2 wide on 24.
private let face = FaceDrawing(json: [
    "size": 24, "stroke": 2,
    "body": [
        ["type": "move", "x": 2, "y": 4], ["type": "line", "x": 12, "y": 4], ["type": "line", "x": 12, "y": 10],
        ["type": "line", "x": 2, "y": 10], ["type": "close"],
    ],
    "eyes": [["x": 7, "top": 6, "bottom": 8]],
])

@Test func aFittedFaceFillsItsSquareWithItsStrokeAndStaysInIt() throws {
    let fitted = try #require(face.fitted(side: 60))
    let bounds = fitted.path.boundingBoxOfPath.insetBy(dx: -fitted.lineWidth / 2, dy: -fitted.lineWidth / 2)
    #expect(abs(bounds.width - 60) < 0.001)
    #expect(abs(bounds.midX - 30) < 0.001 && abs(bounds.midY - 30) < 0.001)
    #expect(bounds.minY >= -0.001 && bounds.maxY <= 60.001)
}

@Test func aFaceOfNothingFitsNowhere() {
    #expect(FaceDrawing().fitted(side: 60) == nil)
}

@Test func aBotOpensItsChatAndKeepsItsIdThroughARename() {
    let bot = WidgetBot(serverId: "studio", serverName: "Studio", botId: "atlas", chatId: "chat-1", name: "Atlas", shape: "cloud", color: "blue")
    let renamed = WidgetBot(serverId: "studio", serverName: "Studio", botId: "atlas", chatId: "chat-1", name: "Scout", shape: "drop", color: "red")
    #expect(bot.id == renamed.id)
    #expect(ThreadLink(url: bot.link) == ThreadLink(serverId: "studio", threadId: "chat-1"))
}
