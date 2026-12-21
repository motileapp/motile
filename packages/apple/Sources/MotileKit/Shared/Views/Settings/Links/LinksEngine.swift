import CMotileCore
import Foundation
import QuartzCore
import os

/// A value of JSON kept as it came, to be sent back as it was: the commands the canvas's toolbar,
/// menus, link bar and accessibility actions carry.
enum CanvasJSON: Decodable, Hashable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([CanvasJSON])
    case object([String: CanvasJSON])

    init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() {
            self = .null
        } else if let bool = try? value.decode(Bool.self) {
            self = .bool(bool)
        } else if let number = try? value.decode(Double.self) {
            self = .number(number)
        } else if let string = try? value.decode(String.self) {
            self = .string(string)
        } else if let array = try? value.decode([CanvasJSON].self) {
            self = .array(array)
        } else {
            self = .object(try value.decode([String: CanvasJSON].self))
        }
    }

    var value: Any {
        switch self {
        case .null: NSNull()
        case .bool(let bool): bool
        case .number(let number): number
        case .string(let string): string
        case .array(let array): array.map(\.value)
        case .object(let object): object.mapValues(\.value)
        }
    }

    /// A command by its name and fields, as the core takes it.
    static func command(_ name: String, _ fields: [String: String] = [:]) -> CanvasJSON {
        .object(fields.mapValues(CanvasJSON.string).merging(["name": .string(name)]) { field, _ in field })
    }
}

/// What the canvas answers every op with: the scene to paint and what the client shows natively
/// beside it. The shapes are `crates/core/src/server_map/frame.rs`.
struct LinksFrame: Decodable {
    let id: UInt64
    let scene: DecodedScene
    let animating: Bool
    let cursor: String
    let haptic: String?
    let toolbar: Toolbar
    let menu: Menu?
    let tip: Tip?
    let toast: Toast?
    let changes: Changes?
    let accessibility: [Element]
    let pairs: [Pair]
    let hint: Hint?
    let openServer: String?
    let editGroup: EditGroup?
    let handled: Bool
    let zoom: Double
    let tool: String
    let selection: Selection

    /// A group to name, give an icon and take servers out of, which comes once: `name` is blank while
    /// it is called by its members' names, `placeholder`.
    struct EditGroup: Decodable, Identifiable {
        let group: String
        let title: String
        let name: String
        let placeholder: String
        let icon: String
        let members: [Member]

        var id: String { group }

        struct Member: Decodable, Identifiable {
            let id: String
            let name: String
            let icon: String
        }
    }

    struct Toolbar: Decodable, Equatable {
        let items: [Item]
        let link: LinkBar?
    }

    struct Item: Decodable, Equatable, Identifiable {
        let command: CanvasJSON
        let title: String
        let symbol: String
        let enabled: Bool
        /// A toggle's state; nil for a button.
        let selected: Bool?
        let group: Int

        var id: String { title }
    }

    /// The selected link's bar, centred on (`x`, `y`) in the view, which the core places clear of
    /// the cards: which way the link goes, and removing it.
    struct LinkBar: Decodable, Equatable {
        let a: String
        let b: String
        let aName: String?
        let bName: String?
        let x: Double
        let y: Double
        let direction: String
        let choices: [Choice]
        let remove: CanvasJSON
    }

    struct Choice: Decodable, Equatable {
        let direction: String
        let title: String
        let command: CanvasJSON
    }

    /// A context menu at (`x`, `y`) in the view, which comes once.
    struct Menu: Decodable {
        let x: Double
        let y: Double
        let items: [MenuItem]
    }

    struct MenuItem: Decodable {
        let title: String?
        /// A Lucide name, shown beside the title.
        let symbol: String?
        let command: CanvasJSON?
        let disabled: Bool?
        let checked: Bool?
        let destructive: Bool?
        let separator: Bool?
        let children: [MenuItem]?
    }

    struct Tip: Decodable, Equatable {
        let x: Double
        let y: Double
        let text: String
    }

    struct Toast: Decodable, Equatable {
        let id: UInt64
        let text: String
        let undo: Bool
        let seconds: Double
    }

    struct Changes: Decodable {
        let links: [Link]?
        let map: Map?
        let groups: [Group]?
    }

    struct Group: Decodable {
        let id: String
        let name: String?
        let icon: String?
        let members: [String]

        var json: JSON {
            var json: JSON = ["id": id, "members": members]
            if let name, !name.isEmpty { json["name"] = name }
            if let icon, !icon.isEmpty { json["icon"] = icon }
            return json
        }
    }

    struct Link: Decodable {
        let from: String
        let to: String
    }

    struct Map: Decodable {
        let positions: [String: [Double]]
        let changedAt: Double
    }

    /// A card or a link as assistive technologies see it, its frame in the view.
    struct Element: Decodable, Equatable {
        let id: String
        let label: String
        let value: String
        let frame: [Double]
        let actions: [Action]

        var rect: CGRect {
            guard frame.count == 4 else { return .zero }
            return CGRect(x: frame[0], y: frame[1], width: frame[2], height: frame[3])
        }
    }

    struct Action: Decodable, Equatable {
        let title: String
        let command: CanvasJSON
    }

    /// A pair of servers that can link, and which way they are, for the phone's list.
    struct Pair: Decodable, Equatable, Identifiable {
        let a: String
        let b: String
        let aName: String
        let bName: String
        let direction: String
        let inUse: Bool

        var id: String { "\(a):\(b)" }
    }

    struct Hint: Decodable, Equatable {
        let text: String
        /// There is no canvas to show, only the text.
        let empty: Bool
    }

    struct Selection: Decodable, Equatable {
        let cards: [String]
        let link: [String]?
    }
}

/// The links canvas, driven through the core (`server_map::server_map_json`): every op is
/// answered at once on the calling thread with a frame, so a drag never waits for anything.
final class LinksEngine {
    private(set) var id: UInt64?

    private static let decoder: JSONDecoder = {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }()

    deinit { close() }

    /// Opens the canvas with every field `open` takes.
    func open(_ fields: JSON) -> LinksFrame? {
        close()
        var input = fields
        input["op"] = "open"
        input["time"] = CACurrentMediaTime()
        let frame = Self.call(input)
        id = frame?.id
        return frame
    }

    /// Sends an op to the open canvas, at `time` on the media clock, or now.
    func send(_ op: String, _ fields: JSON = [:], time: CFTimeInterval? = nil) -> LinksFrame? {
        guard let id else { return nil }
        var input = fields
        input["op"] = op
        input["id"] = id
        input["time"] = time ?? CACurrentMediaTime()
        return Self.call(input)
    }

    func close() {
        guard let id else { return }
        self.id = nil
        _ = Self.answer(["op": "close", "id": id])
    }

    private static let log = Logger(subsystem: "app.motile", category: "links")

    private static func call(_ input: JSON) -> LinksFrame? {
        guard let data = answer(input) else {
            log.error("The links canvas gave no answer to \(input["op"] as? String ?? "?", privacy: .public)")
            return nil
        }
        do {
            return try decoder.decode(LinksFrame.self, from: data)
        } catch {
            let answer = String(decoding: data.prefix(1000), as: UTF8.self)
            log.error("The links canvas's frame can't be read: \(error, privacy: .public) \(answer, privacy: .public)")
            return nil
        }
    }

    private static func answer(_ input: JSON) -> Data? {
        guard let data = try? JSONSerialization.data(withJSONObject: input), let json = String(data: data, encoding: .utf8) else { return nil }
        guard let answer = json.withCString({ motile_server_map($0) }) else { return nil }
        defer { motile_free_string(answer) }
        return Data(bytes: answer, count: strlen(answer))
    }
}
