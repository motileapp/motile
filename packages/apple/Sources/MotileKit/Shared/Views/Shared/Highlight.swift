import SwiftUI

/// The row the arrow keys are on. An object, since a field keeps the key handler of an earlier
/// render at times, which would read the row as it was then: this one it reads as it is.
@Observable
final class Highlight {
    private(set) var index = 0
    /// The row the list brings into sight: the one the keys moved to, never one under the pointer.
    private(set) var shown: Int?
    #if os(macOS)
    /// Where the pointer was as the keys, or new rows, last chose.
    @ObservationIgnored private var rested: NSPoint?
    #endif

    func key(_ index: Int) {
        self.index = index
        shown = index
        #if os(macOS)
        rested = NSEvent.mouseLocation
        #endif
    }

    /// The pointer moved over the row. One that rests while rows come and go under it chooses none.
    func move(_ index: Int) {
        #if os(macOS)
        guard NSEvent.mouseLocation != rested else { return }
        rested = nil
        #endif
        guard self.index != index || shown != nil else { return }
        point(index)
    }

    func point(_ index: Int) {
        self.index = index
        shown = nil
    }
}
