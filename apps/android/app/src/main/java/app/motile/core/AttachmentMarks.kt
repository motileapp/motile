package app.motile.core

/** An attached file's mark as the text writes it, and its name as the mark's chip shows it. */
data class FileMark(val written: String, val label: String)

/**
 * A message's marks of the files attached to it, `[Image #1]`, which the core reads and rewrites (`attachment_marks::marks_json`), at
 * once on any thread. `files` are the files' names, in their order.
 */
object AttachmentMarks {
    fun mayBeIn(text: String): Boolean = "[Image #" in text || "[Video #" in text || "[File #" in text

    fun of(files: List<String>): List<FileMark> {
        if (files.isEmpty()) return emptyList()
        return ask("op" to "marks", "files" to files)?.objects("marks").orEmpty().map { FileMark(it.string("written"), it.string("label")) }
    }

    /** The kind of the chip of a mark, as written. */
    fun kind(written: String): ChipKind = when {
        written.startsWith("[Image") -> ChipKind.AttachedImage
        written.startsWith("[Video") -> ChipKind.AttachedVideo
        else -> ChipKind.AttachedFile
    }

    /** The text once the file at `removed` is gone from `files`. */
    fun without(removed: Int, text: String, files: List<String>): String = rewritten(text, "op" to "without", "files" to files, "removed" to removed)

    /** The text once its `files` come after those `before` them. */
    fun after(before: List<String>, text: String, files: List<String>): String = rewritten(text, "op" to "after", "files" to files, "before" to before)

    /** The text without its marks, for a preview. */
    fun plain(text: String, files: List<String>): String = rewritten(text, "op" to "plain", "files" to files)

    fun spans(text: String, files: List<String>): List<SkillSpan> {
        if (files.isEmpty() || !mayBeIn(text)) return emptyList()
        return ask("op" to "chips", "text" to text, "files" to files)?.objects("chips")?.map(::SkillSpan).orEmpty()
    }

    private fun rewritten(text: String, vararg fields: Pair<String, Any?>): String {
        if (!mayBeIn(text)) return text
        return ask(*fields, "text" to text)?.optionalString("text") ?: text
    }

    private fun ask(vararg fields: Pair<String, Any?>): JSON? = parseJSON(Native.attachmentMarks(json(*fields).toString()))
}
