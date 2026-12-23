#if os(iOS)
import SwiftUI
import UIKit

/// A list that only has views for the rows on screen and reuses them as it scrolls, so that it
/// goes through thousands of rows as fast as through ten. Each row is as tall as it needs.
struct RecycledList<Item: Identifiable, Row: View>: UIViewRepresentable {
    let items: [Item]
    var bottomInset: CGFloat = 0
    /// When it changes, the list scrolls to its row.
    var scrollTarget: Item.ID?
    /// Whether the target's row is scrolled to the top, clear of the fade, or only into sight.
    var scrollsTargetToTop = false
    /// The row above the target that goes to the top in its place when both fit, such as its
    /// section's line.
    var scrollAnchor: Item.ID?
    /// A finger has started to scroll the list, or to drag a row.
    var scrolled: () -> Void = {}
    /// The shape a row lifts in when it is held: its light, inset from the row's edges.
    var rowInset = UIEdgeInsets.zero
    var rowRadius: CGFloat = 0
    /// What the row can be held and dragged among: the rows of the same group. `nil` keeps it in
    /// its place.
    var movable: (Item) -> AnyHashable? = { _ in nil }
    /// The row was dropped where `index` is in `items` without it.
    var moved: (Item, Int) -> Void = { _, _ in }
    /// What a hold on the row offers, in groups a line divides.
    var menu: (Item) -> [[RowAction]] = { _ in [] }
    /// A pointer came to rest on a row, its rect in the view given, or left the rows.
    var pointed: (Item?, CGRect, UIView) -> Void = { _, _, _ in }
    /// The row that takes the room the others leave, so that the rows after it lie at the bottom
    /// while they all fit, never lower than `stretchedLeast`.
    var stretched: Item.ID?
    var stretchedLeast: CGFloat = 1
    /// Told where the list is scrolled, and given the way to its top and bottom.
    var jumps: ListJumps?
    @ViewBuilder let row: (Item) -> Row
    @Environment(AppStore.self) private var store

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UICollectionView {
        var layout = UICollectionLayoutListConfiguration(appearance: .plain)
        layout.showsSeparators = false
        layout.backgroundColor = .clear
        let view = FadingCollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: layout))
        view.backgroundColor = .clear
        view.allowsSelection = false
        view.keyboardDismissMode = .onDrag
        // A press lights what it lands on at once, so that a quick tap shows as the pointer does.
        view.delaysContentTouches = false
        view.delegate = context.coordinator
        view.dragDelegate = context.coordinator
        view.dropDelegate = context.coordinator
        view.dragInteractionEnabled = true
        view.addGestureRecognizer(UIHoverGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.hovered(_:))))
        context.coordinator.attach(view)
        context.coordinator.scrollTarget = scrollTarget
        return view
    }

    func updateUIView(_ view: UICollectionView, context: Context) {
        let coordinator = context.coordinator
        coordinator.list = self
        coordinator.store = store
        coordinator.surface = context.environment.surface
        view.contentInset.bottom = bottomInset
        coordinator.show(in: view)
        coordinator.scroll(view, to: scrollTarget)
        jumps?.go = { [weak coordinator, weak view] toBottom in
            guard let view else { return }
            coordinator?.jump(view, toBottom: toBottom)
        }
    }

    /// Takes the room it is offered, so that SwiftUI doesn't measure the rows through Auto Layout.
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UICollectionView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions()
    }

    final class Coordinator: NSObject, UICollectionViewDelegate, UICollectionViewDragDelegate, UICollectionViewDropDelegate {
        var list: RecycledList?
        var store: AppStore?
        var surface = Surface.background
        var scrollTarget: Item.ID?
        private var source: UICollectionViewDiffableDataSource<Int, Item.ID>?
        private var ids: [Item.ID] = []
        /// Counts the list's updates, so that a cell made ahead of time is redrawn if one came since.
        private var generation = 0
        /// The row being dragged, and the rows it can land among.
        private var dragged: Item.ID?
        private var landing: ClosedRange<Int>?
        /// The row a pointer is on.
        private var pointedRow: Item.ID?
        /// The target the list keeps at the top while the rows take their heights and the keyboard
        /// leaves, until a finger scrolls, the rows change or another target comes.
        private var held: Item.ID?

        func attach(_ view: UICollectionView) {
            let registration = UICollectionView.CellRegistration<RecycledCell, Item.ID> { [weak self] cell, indexPath, _ in
                self?.configure(cell, at: indexPath.item)
            }
            let source = UICollectionViewDiffableDataSource<Int, Item.ID>(collectionView: view) { view, indexPath, id in
                view.dequeueConfiguredReusableCell(using: registration, for: indexPath, item: id)
            }
            source.reorderingHandlers.canReorderItem = { [weak self] id in self?.movable(id) != nil }
            source.reorderingHandlers.didReorder = { [weak self] transaction in self?.reordered(to: transaction.finalSnapshot.itemIdentifiers) }
            self.source = source
            (view as? FadingCollectionView)?.scrolled = { [weak self] above, below, screen in
                self?.list?.jumps?.update(above: above, below: below, screen: screen)
            }
            (view as? FadingCollectionView)?.laidOut = { [weak self, weak view] in
                guard let self, let view else { return false }
                guard !self.stretch(in: view) else { return true }
                self.keepHeld(in: view)
                return false
            }
        }

        private var stretchedHeight: CGFloat = 1

        /// Gives the stretched row the room the other rows leave, after the layout that changed
        /// them, and says whether it did, so that the list is laid out again before it is drawn.
        private func stretch(in view: UICollectionView) -> Bool {
            guard let stretched = list?.stretched, let index = ids.firstIndex(of: stretched) else { return false }
            let room = view.bounds.height - view.adjustedContentInset.top - view.adjustedContentInset.bottom
            let height = max(list?.stretchedLeast ?? 1, (room - (view.contentSize.height - stretchedHeight)).rounded())
            guard abs(height - stretchedHeight) >= 1 else { return false }
            stretchedHeight = height
            if let cell = view.cellForItem(at: IndexPath(item: index, section: 0)) as? RecycledCell {
                configure(cell, at: index)
            }
            view.collectionViewLayout.invalidateLayout()
            return true
        }

        /// Applies the rows when they are others, and redraws the rows on screen.
        func show(in view: UICollectionView) {
            generation += 1
            let ids = list?.items.map(\.id) ?? []
            if ids != self.ids {
                self.ids = ids
                held = nil
                var snapshot = NSDiffableDataSourceSnapshot<Int, Item.ID>()
                snapshot.appendSections([0])
                snapshot.appendItems(ids)
                source?.apply(snapshot, animatingDifferences: false)
            }
            for indexPath in view.indexPathsForVisibleItems {
                guard let cell = view.cellForItem(at: indexPath) as? RecycledCell else { continue }
                configure(cell, at: indexPath.item)
            }
        }

        func collectionView(_ view: UICollectionView, willDisplay cell: UICollectionViewCell, forItemAt indexPath: IndexPath) {
            guard let cell = cell as? RecycledCell, cell.generation != generation else { return }
            configure(cell, at: indexPath.item)
        }

        func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
            held = nil
            list?.scrolled()
            point(at: nil, in: scrollView)
        }

        @objc func hovered(_ hover: UIHoverGestureRecognizer) {
            guard let view = hover.view as? UICollectionView else { return }
            let hovering = hover.state == .began || hover.state == .changed
            point(at: hovering ? view.indexPathForItem(at: hover.location(in: view)) : nil, in: view)
        }

        private func point(at indexPath: IndexPath?, in view: UIScrollView) {
            guard let list, let view = view as? UICollectionView else { return }
            let item = indexPath.flatMap { list.items[safe: $0.item] }
            guard item?.id != pointedRow else { return }
            pointedRow = item?.id
            guard let item, let indexPath, let frame = view.layoutAttributesForItem(at: indexPath)?.frame else {
                list.pointed(nil, .zero, view)
                return
            }
            list.pointed(item, frame, view)
        }

        /// Brings the target's row into sight once it is in the list. A row is only as tall as it
        /// is once it has been laid out, so the list is put where the target seems to be until it
        /// stays there.
        func scroll(_ view: UICollectionView, to target: Item.ID?) {
            guard target != scrollTarget else { return }
            held = nil
            guard let target else {
                scrollTarget = nil
                return
            }
            guard let index = list?.items.firstIndex(where: { $0.id == target }) else { return }
            scrollTarget = target
            view.layoutIfNeeded()
            guard list?.scrollsTargetToTop == true else {
                guard let frame = view.layoutAttributesForItem(at: IndexPath(item: index, section: 0))?.frame else { return }
                view.scrollRectToVisible(frame, animated: false)
                return
            }
            for _ in 0..<5 {
                guard let next = topOffset(for: index, in: view), abs(next.y - view.contentOffset.y) >= 1 else { break }
                view.contentOffset = next
                view.layoutIfNeeded()
            }
            held = target
        }

        /// Goes to the top or the bottom. The rows below are only as tall as they are once laid
        /// out, so the bottom is gone to until it stays there.
        func jump(_ view: UICollectionView, toBottom: Bool) {
            held = nil
            view.setContentOffset(view.contentOffset, animated: false)
            let top = -view.adjustedContentInset.top
            guard toBottom else {
                view.contentOffset.y = top
                return
            }
            for _ in 0..<5 {
                let bottom = max(top, view.contentSize.height + view.adjustedContentInset.bottom - view.bounds.height)
                guard abs(bottom - view.contentOffset.y) >= 1 else { break }
                view.contentOffset.y = bottom
                view.layoutIfNeeded()
            }
        }

        private func keepHeld(in view: UICollectionView) {
            guard let held, let index = ids.firstIndex(of: held),
                  let offset = topOffset(for: index, in: view), abs(offset.y - view.contentOffset.y) >= 1
            else { return }
            view.contentOffset = offset
        }

        /// Where the list puts the row at the top, clear of the fade, with the anchor above it
        /// when both fit.
        private func topOffset(for index: Int, in view: UICollectionView) -> CGPoint? {
            guard let frame = view.layoutAttributesForItem(at: IndexPath(item: index, section: 0))?.frame else { return nil }
            let top = -view.adjustedContentInset.top
            let bottom = max(top, view.contentSize.height + view.adjustedContentInset.bottom - view.bounds.height)
            let room = view.bounds.height - view.adjustedContentInset.top - view.adjustedContentInset.bottom - 2 * EdgeFade.length
            let anchor = list?.scrollAnchor.flatMap { id in list?.items.firstIndex { $0.id == id } }
                .flatMap { view.layoutAttributesForItem(at: IndexPath(item: $0, section: 0))?.frame }
            let lead = anchor.flatMap { frame.maxY - $0.minY <= room ? $0.minY : nil } ?? frame.minY
            return CGPoint(x: view.contentOffset.x, y: min(bottom, max(top, lead - EdgeFade.length)))
        }

        private func configure(_ cell: RecycledCell, at index: Int) {
            guard let list, let store, let item = list.items[safe: index] else { return }
            cell.generation = generation
            let row = RecycledRow(row: list.row(item), store: store, surface: surface)
            if item.id == list.stretched {
                let height = stretchedHeight
                cell.contentConfiguration = UIHostingConfiguration { row.frame(height: height) }
                    .margins(.all, 0)
                    .minSize(width: 0, height: 0)
                return
            }
            cell.contentConfiguration = UIHostingConfiguration { row }
                .margins(.all, 0)
                .minSize(width: 0, height: 0)
        }

        private func item(_ id: Item.ID) -> Item? {
            list?.items.first { $0.id == id }
        }

        private func movable(_ id: Item.ID) -> AnyHashable? {
            guard let list, let item = item(id) else { return nil }
            return list.movable(item)
        }

        // MARK: Moving a row

        func collectionView(_ view: UICollectionView, itemsForBeginning session: UIDragSession, at indexPath: IndexPath) -> [UIDragItem] {
            guard let list, let item = list.items[safe: indexPath.item], let group = list.movable(item) else { return [] }
            let movable = list.items.indices.filter { list.movable(list.items[$0]) == group }
            guard let first = movable.first, let last = movable.last else { return [] }
            dragged = item.id
            landing = first...last
            return [UIDragItem(itemProvider: NSItemProvider())]
        }

        func collectionView(_ view: UICollectionView, dragSessionIsRestrictedToDraggingApplication session: UIDragSession) -> Bool { true }

        func collectionView(_ view: UICollectionView, dragSessionWillBegin session: UIDragSession) {
            list?.scrolled()
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        }

        func collectionView(_ view: UICollectionView, dragSessionDidEnd session: UIDragSession) {
            dragged = nil
            landing = nil
        }

        func collectionView(_ view: UICollectionView, dragPreviewParametersForItemAt indexPath: IndexPath) -> UIDragPreviewParameters? {
            lifted(view, at: indexPath, UIDragPreviewParameters())
        }

        func collectionView(_ view: UICollectionView, dropPreviewParametersForItemAt indexPath: IndexPath) -> UIDragPreviewParameters? {
            lifted(view, at: indexPath, UIDragPreviewParameters())
        }

        func collectionView(_ view: UICollectionView, canHandle session: UIDropSession) -> Bool {
            session.localDragSession != nil && dragged != nil
        }

        /// The other rows part where the dragged one can land: among the rows of its group. Past
        /// them, it lands at the nearest end.
        func collectionView(
            _ view: UICollectionView, dropSessionDidUpdate session: UIDropSession, withDestinationIndexPath destination: IndexPath?
        ) -> UICollectionViewDropProposal {
            guard dragged != nil, let landing else { return UICollectionViewDropProposal(operation: .cancel) }
            guard let destination, landing.contains(destination.item) else {
                return UICollectionViewDropProposal(operation: .move, intent: .unspecified)
            }
            return UICollectionViewDropProposal(operation: .move, intent: .insertAtDestinationIndexPath)
        }

        func collectionView(_ view: UICollectionView, performDropWith coordinator: UICollectionViewDropCoordinator) {
            guard let drop = coordinator.items.first,
                  let index = lands(view, at: coordinator.destinationIndexPath, point: coordinator.session.location(in: view))
            else { return }
            coordinator.drop(drop.dragItem, toItemAt: IndexPath(item: index, section: 0))
        }

        /// Where a drop lands: where the finger is among the rows of its group, or at the end it is past.
        private func lands(_ view: UICollectionView, at destination: IndexPath?, point: CGPoint) -> Int? {
            guard let landing else { return nil }
            if let destination { return min(max(destination.item, landing.lowerBound), landing.upperBound) }
            guard let first = view.layoutAttributesForItem(at: IndexPath(item: landing.lowerBound, section: 0)) else { return nil }
            return point.y < first.frame.midY ? landing.lowerBound : landing.upperBound
        }

        private func reordered(to ids: [Item.ID]) {
            self.ids = ids
            guard let list, let dragged, let item = item(dragged), let index = ids.firstIndex(of: dragged) else { return }
            list.moved(item, index)
        }

        /// The row lifts in the shape of its light, on the colour its list lies on.
        private func lifted<Parameters: UIPreviewParameters>(_ view: UICollectionView, at indexPath: IndexPath, _ parameters: Parameters) -> Parameters? {
            guard let list, let cell = view.cellForItem(at: indexPath) else { return nil }
            parameters.visiblePath = UIBezierPath(roundedRect: cell.bounds.inset(by: list.rowInset), cornerRadius: list.rowRadius)
            parameters.backgroundColor = surface.platform(.row)
            return parameters
        }

        // MARK: The row's menu

        func collectionView(
            _ view: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint
        ) -> UIContextMenuConfiguration? {
            guard let list, let indexPath = indexPaths.first, let item = list.items[safe: indexPath.item] else { return nil }
            let groups = list.menu(item)
            guard !groups.isEmpty else { return nil }
            return UIContextMenuConfiguration { _ in
                Self.menu(groups)
            }
        }

        /// The groups of a row's menu, each set apart by a line, and its submenus.
        private static func menu(_ groups: [[RowAction]], title: String = "") -> UIMenu {
            UIMenu(title: title, children: groups.map { group in
                UIMenu(options: .displayInline, children: group.map { action -> UIMenuElement in
                    guard action.children.isEmpty else { return menu(action.children, title: action.title) }
                    var attributes = UIMenuElement.Attributes()
                    if action.destructive { attributes.insert(.destructive) }
                    if action.disabled { attributes.insert(.disabled) }
                    return UIAction(title: action.title, subtitle: action.detail, attributes: attributes) { _ in action.perform() }
                })
            })
        }

        func collectionView(
            _ view: UICollectionView, contextMenuConfiguration configuration: UIContextMenuConfiguration, highlightPreviewForItemAt indexPath: IndexPath
        ) -> UITargetedPreview? {
            held(view, at: indexPath)
        }

        func collectionView(
            _ view: UICollectionView, contextMenuConfiguration configuration: UIContextMenuConfiguration, dismissalPreviewForItemAt indexPath: IndexPath
        ) -> UITargetedPreview? {
            held(view, at: indexPath)
        }

        private func held(_ view: UICollectionView, at indexPath: IndexPath) -> UITargetedPreview? {
            guard let cell = view.cellForItem(at: indexPath), let parameters = lifted(view, at: indexPath, UIPreviewParameters()) else { return nil }
            return UITargetedPreview(view: cell, parameters: parameters)
        }
    }
}

/// Fades its rows out at an edge with more of them behind it.
private final class FadingCollectionView: UICollectionView {
    private let fade = EdgeFade()

    override init(frame: CGRect, collectionViewLayout layout: UICollectionViewLayout) {
        super.init(frame: frame, collectionViewLayout: layout)
        layer.mask = fade
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Told after each layout; when it changed the rows, they are laid out again.
    var laidOut: () -> Bool = { false }
    /// Told how far there is to scroll above and below, and how tall a screen of rows is.
    var scrolled: (_ above: CGFloat, _ below: CGFloat, _ screen: CGFloat) -> Void = { _, _, _ in }

    override func layoutSubviews() {
        super.layoutSubviews()
        if laidOut() { super.layoutSubviews() }
        let above = contentOffset.y + adjustedContentInset.top
        let below = contentSize.height + adjustedContentInset.bottom - bounds.maxY
        fade.update(frame: bounds, above: above, below: below)
        fade.follow(layer)
        laidOut()
        scrolled(above, below, bounds.height - adjustedContentInset.top - adjustedContentInset.bottom)
    }
}

final class RecycledCell: UICollectionViewCell {
    var generation = 0
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}
#endif
