package app.motile.core

/**
 * A server's paths, split as `crates/protocol/src/paths.rs` splits them, so that `C:\a\x` splits as
 * `/a/x` does. Written here rather than asked of the core, so that the models' tests run without it.
 */
object ServerPath {
    /** The last part: `x` of `/a/x` and of `C:\a\x`. */
    fun name(path: String): String {
        val separators = separators(path)
        return path.trimEnd(*separators).substringAfterLast(separators)
    }

    /** The folder it is in, empty at a root. */
    fun parent(path: String): String {
        val separators = separators(path)
        val trimmed = path.trimEnd(*separators)
        val index = trimmed.lastIndexOfAny(separators)
        if (index < 0) return ""
        val parent = trimmed.substring(0, index)
        return when {
            parent.isEmpty() -> path.substring(0, 1)
            parent.length == 2 && isDrivePath(path) -> path.substring(0, 3)
            else -> parent
        }
    }

    /** What it says before its name: `C:\a\` of `C:\a\x`, `src/` of `src/x`. */
    fun folder(path: String): String {
        val name = name(path)
        return if (path.endsWith(name)) path.dropLast(name.length) else ""
    }

    private fun isDrivePath(path: String) = path.length >= 3 && path[0].isLetter() && path[1] == ':' && path[2] in "\\/"

    private fun separators(path: String): CharArray =
        if (isDrivePath(path) || path.startsWith("\\\\") || path.startsWith("~\\")) charArrayOf('\\', '/') else charArrayOf('/')

    private fun String.substringAfterLast(separators: CharArray): String = substring(lastIndexOfAny(separators) + 1)
}
