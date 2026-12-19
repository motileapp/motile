package app.motile.core

import app.motile.platform.Symbol

/** The icons a server can be shown with, in the order they are offered, as the core names them. */
enum class ServerIcon(val raw: String, val label: String, val symbol: Symbol) {
    Server("server", "Server", Symbol.Server),
    MacMini("mac-mini", "Mac mini", Symbol.MacMini),
    MacStudio("mac-studio", "Mac Studio", Symbol.MacStudio),
    DgxSpark("dgx-spark", "DGX Spark", Symbol.DgxSpark),
    Laptop("laptop", "Laptop", Symbol.Laptop),
    Monitor("monitor", "Desktop", Symbol.Monitor),
    PcCase("pc-case", "Tower", Symbol.PcCase),
    HardDrive("hard-drive", "Storage", Symbol.HardDrive),
    Cpu("cpu", "Board", Symbol.Cpu),
    Cloud("cloud", "Cloud", Symbol.Cloud),
    Container("container", "Container", Symbol.Container);

    companion object {
        fun of(raw: String): ServerIcon = named(raw) ?: Server

        fun named(raw: String): ServerIcon? = entries.firstOrNull { it.raw == raw }
    }
}
