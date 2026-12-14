import Foundation

/// A file of the thread's folder a reply points at, which its chip opens in the panel at its lines.
struct FileLink: Equatable {
    let path: String
    let line: Int?
    let endLine: Int?

    private static let scheme = "motile-file"

    init(path: String, line: Int?, endLine: Int?) {
        self.path = path
        self.line = line
        self.endLine = endLine
    }

    init(json: JSON) {
        path = json.string("path")
        line = (json["line"] as? NSNumber)?.intValue
        endLine = (json["end_line"] as? NSNumber)?.intValue
    }

    /// The address its chip's text links to, which the transcript opens in the panel.
    var url: URL? {
        var components = URLComponents()
        components.scheme = Self.scheme
        components.host = "open"
        components.queryItems = [URLQueryItem(name: "path", value: path)]
            + [line.map { URLQueryItem(name: "line", value: String($0)) }, endLine.map { URLQueryItem(name: "end", value: String($0)) }].compactMap { $0 }
        return components.url
    }

    init?(url: URL) {
        guard url.scheme == Self.scheme, let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              let path = items.first(where: { $0.name == "path" })?.value else { return nil }
        let number = { (name: String) in items.first { $0.name == name }?.value.flatMap(Int.init) }
        self.init(path: path, line: number("line"), endLine: number("end"))
    }

    /// What its chip says of it on hover: its whole path and its lines.
    var summary: String {
        switch (line, endLine) {
        case (let line?, let end?): "\(path), lines \(line) to \(end)"
        case (let line?, nil): "\(path), line \(line)"
        default: path
        }
    }
}

extension AppStore {
    /// Opens the file a chip points at in the panel, showing its lines. In a group chat it is in
    /// the home folder of the member `botID`, which wrote it.
    func openFile(_ link: FileLink, botID: String? = nil) {
        rightPanel.showFile(link, botID: selectedGroup != nil ? botID : nil)
    }
}
