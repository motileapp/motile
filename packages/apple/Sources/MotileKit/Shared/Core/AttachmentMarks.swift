import CMotileCore
import Foundation

/// A message's marks of the files attached to it, `[Image #1]`, which the core reads and rewrites
/// (`attachment_marks::marks_json`), at once on any thread. `files` are the files' names, in their order.
enum AttachmentMarks {
    static func mayBeIn(_ text: String) -> Bool {
        text.contains("[Image #") || text.contains("[Video #") || text.contains("[File #")
    }

    static func of(_ files: [String]) -> [FileMark] {
        guard !files.isEmpty else { return [] }
        return ask(["op": "marks", "files": files]).objects("marks").map { FileMark(written: $0.string("written"), label: $0.string("label")) }
    }

    /// The text once the file at `removed` is gone from `files`.
    static func without(_ removed: Int, in text: String, files: [String]) -> String {
        rewrite(text, ["op": "without", "files": files, "removed": removed])
    }

    /// The text once its `files` come after those `before` them.
    static func after(_ before: [String], in text: String, files: [String]) -> String {
        rewrite(text, ["op": "after", "files": files, "before": before])
    }

    /// The text without its marks, for a preview.
    static func plain(_ text: String, files: [String]) -> String {
        rewrite(text, ["op": "plain", "files": files])
    }

    static func spans(in text: String, files: [String]) -> [SkillSpan] {
        guard mayBeIn(text), !files.isEmpty else { return [] }
        return ask(["op": "chips", "text": text, "files": files]).objects("chips").map(SkillSpan.init(json:))
    }

    private static func rewrite(_ text: String, _ fields: JSON) -> String {
        guard mayBeIn(text) else { return text }
        return ask(fields.merging(["text": text]) { $1 }).optionalString("text") ?? text
    }

    private static func ask(_ input: JSON) -> JSON {
        guard let data = try? JSONSerialization.data(withJSONObject: input), let json = String(data: data, encoding: .utf8),
            let answer = json.withCString({ motile_attachment_marks($0) })
        else { return [:] }
        defer { motile_free_string(answer) }
        return (try? JSONSerialization.jsonObject(with: Data(String(cString: answer).utf8)) as? JSON) ?? [:]
    }
}

/// An attached file's mark as the text writes it, and its name as the mark's chip shows it.
struct FileMark: Equatable {
    let written: String
    let label: String
}

/// The attached file a mark's chip opens: its place among its message's.
struct AttachmentLink: Equatable {
    private static let scheme = "motile-attachment"

    let index: Int

    init(index: Int) { self.index = index }

    init?(url: URL) {
        guard url.scheme == Self.scheme, let index = Int(url.lastPathComponent) else { return nil }
        self.index = index
    }

    var url: URL? { URL(string: "\(Self.scheme)://file/\(index)") }
}
