/// The icons a server can be shown with, in the order they are offered, as the core names them.
enum ServerIcon: String, CaseIterable, Identifiable {
    case server
    case macMini = "mac-mini"
    case macStudio = "mac-studio"
    case dgxSpark = "dgx-spark"
    case laptop
    case monitor
    case pcCase = "pc-case"
    case hardDrive = "hard-drive"
    case cpu
    case cloud
    case container

    var id: String { rawValue }

    init(name: String) {
        self = ServerIcon(rawValue: name) ?? .server
    }

    var label: String {
        switch self {
        case .server: "Server"
        case .macMini: "Mac mini"
        case .macStudio: "Mac Studio"
        case .dgxSpark: "DGX Spark"
        case .laptop: "Laptop"
        case .monitor: "Desktop"
        case .pcCase: "Tower"
        case .hardDrive: "Storage"
        case .cpu: "Board"
        case .cloud: "Cloud"
        case .container: "Container"
        }
    }

    var symbol: Symbol {
        switch self {
        case .server: .server
        case .macMini: .macMini
        case .macStudio: .macStudio
        case .dgxSpark: .dgxSpark
        case .laptop: .laptop
        case .monitor: .monitor
        case .pcCase: .pcCase
        case .hardDrive: .hardDrive
        case .cpu: .cpu
        case .cloud: .cloud
        case .container: .container
        }
    }
}
