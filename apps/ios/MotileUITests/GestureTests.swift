import XCTest

/// What fingers do, against the dev account (scripts/ui-test.sh starts it): the swipes that show
/// the sidebar and the panel, and the ones that must not.
final class GestureTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = false
        AnimationWait.reset()
        for key in ["MOTILE_AUTH_URL", "MOTILE_LOCAL", "MOTILE_SERVER_ADDR", "MOTILE_DEMO_SIGN_IN"] {
            app.launchEnvironment[key] = ProcessInfo.processInfo.environment[key]
        }
        // The panel's tabs an earlier test left open.
        app.launchArguments = ["-panel.tabs", "{}"]
        app.launch()
        XCTAssertTrue(app.buttons["Threads"].waitForExistence(timeout: 30))
    }

    private var newThread: XCUIElement { app.buttons["New thread"] }

    private func shown(_ element: XCUIElement) -> Bool {
        let hittable = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == true AND hittable == true"), object: element)
        return XCTWaiter().wait(for: [hittable], timeout: 3) == .completed
    }

    /// Whether `holds` comes true within the timeout: asked at once, then every 150 ms.
    private func eventually(timeout: TimeInterval = 3, _ holds: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while !holds() {
            guard Date() < deadline else { return false }
            RunLoop.current.run(until: Date().addingTimeInterval(0.15))
        }
        return true
    }

    /// What `sample` gives once two samples taken at least 150 ms apart are the same, so it has
    /// stopped moving. A sample that couldn't be taken (nil) never counts as settled. Fails the test
    /// and gives nil if nothing settles within the timeout.
    @discardableResult
    private func settle<T: Equatable>(
        timeout: TimeInterval = 3, _ what: String, file: StaticString = #filePath, line: UInt = #line, _ sample: () -> T?
    ) -> T? {
        let deadline = Date().addingTimeInterval(timeout)
        var last = sample()
        while Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.15))
            let next = sample()
            if let next, next == last { return next }
            last = next
        }
        XCTFail("\(what) didn't settle within \(timeout) s", file: file, line: line)
        return nil
    }

    /// Holds a row of the sidebar and does `steps` in the menu that comes up. While that menu is open, iOS
    /// keeps an animation paused in case the row is dragged out of it, and XCTest would wait a minute
    /// for it to end before and after each step.
    private func hold(_ row: XCUIElement, _ steps: () -> Void) {
        AnimationWait.skipped {
            row.press(forDuration: 1.2)
            steps()
        }
    }

    /// Taps what the open menu offers, once it is there and has stopped moving.
    private func pick(_ item: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(shown(item), file: file, line: line)
        settle("the menu", file: file, line: line) { item.frame }
        item.tap()
    }

    /// The thread's row in the sidebar, not its title on the thread that is off the screen. The
    /// sidebar is scrolled down to it, or back up, when the bots' rows put it out of sight.
    private func row(_ title: String) -> XCUIElement? {
        XCTAssertTrue(shown(newThread))
        for (step, down) in (Array(repeating: true, count: 4) + Array(repeating: false, count: 8)).enumerated() {
            if let found = shownRow(title) {
                // A tap on a list that still moves only stops it.
                if step > 0 { settle("the sidebar") { found.frame.minY } }
                return found
            }
            scrollSidebar(down: down)
        }
        return shownRow(title)
    }

    /// The row, when all of it shows between the sidebar's top bar and the servers under its list.
    private func shownRow(_ title: String) -> XCUIElement? {
        let servers = app.staticTexts["Servers"]
        let bottom = servers.exists ? servers.frame.minY - 12 : app.frame.maxY
        let top = app.frame.height * 0.12
        return app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", title))
            .allElementsBoundByIndex.first { $0.isHittable && $0.frame.minY >= top && $0.frame.maxY <= bottom }
    }

    /// Scrolls the sidebar's rows by a fifth of the screen, holding at the end so that it doesn't fling.
    private func scrollSidebar(down: Bool, by fraction: CGFloat = 0.2) {
        let (low, high) = (app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.55)), app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.55 - fraction)))
        let (from, to) = down ? (low, high) : (high, low)
        from.press(forDuration: 0.05, thenDragTo: to, withVelocity: .slow, thenHoldForDuration: 0.2)
    }

    /// The seeded threads, two of which show at once in the sidebar however many bots' rows come
    /// between them; the first two first, as a thread moved to another server keeps its title.
    private let seeded = ["Add API Rate Limiting", "Screenshot of the Landing Page", "Use an F-String in Greet"]

    /// The two threads' rows, the sidebar scrolled from its top by small steps till both show at once,
    /// and on while they stay in sight, so that a row's menu comes up under it rather than over the other.
    private func bothShown(_ title: String, _ other: String) -> (XCUIElement, XCUIElement)? {
        for _ in 0..<2 { scrollSidebar(down: false, by: 0.4) }
        var seen = false
        for step in 0..<10 {
            if step > 0 { scrollSidebar(down: true, by: 0.12) }
            guard let one = shownRow(title), let two = shownRow(other) else {
                guard seen else { continue }
                scrollSidebar(down: false, by: 0.12)
                break
            }
            seen = true
            guard max(one.frame.maxY, two.frame.maxY) > app.frame.height / 2 else { break }
        }
        guard seen, let one = shownRow(title) else { return nil }
        settle("the sidebar") { one.frame.minY }
        guard let one = shownRow(title), let two = shownRow(other) else { return nil }
        return (one, two)
    }

    func testASwipeToTheRightShowsTheSidebarAndOneBackHidesIt() {
        XCTAssertFalse(newThread.exists && newThread.isHittable)
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.swipeLeft()
        XCTAssertTrue(newThread.waitForNonExistence(timeout: 3) || !newThread.isHittable)
    }

    func testAThreadOpensFromTheSidebarAndScrolls() {
        app.swipeRight()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        XCTAssertTrue(newThread.waitForNonExistence(timeout: 3) || !newThread.isHittable)
        // Up and down is the transcript's, and leaves the sidebar where it is.
        app.swipeDown()
        app.swipeUp()
        XCTAssertFalse(newThread.exists && newThread.isHittable)
    }

    func testTheJumpToTheEndScrollsThereWhenTapped() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        let jump = app.buttons["Scroll to end"]
        for _ in 0..<6 where !shown(jump) { app.swipeDown() }
        XCTAssertTrue(shown(jump))
        jump.tap()
        XCTAssertTrue(jump.waitForNonExistence(timeout: 3) || !jump.isHittable)
    }

    func testAThreadScrolledUpOpensWhereItWasLeftAfterAnotherOne() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        let jump = app.buttons["Scroll to end"]
        for _ in 0..<6 where !shown(jump) { app.swipeDown() }
        XCTAssertTrue(shown(jump))
        guard let reply = shownReply(), let text = reply.value as? String else { return XCTFail("no reply") }
        let top = settled(reply)

        openSidebar()
        guard let other = row("Screenshot of the Landing Page") else { return XCTFail("no row") }
        other.tap()
        XCTAssertTrue(jump.waitForNonExistence(timeout: 3) || !jump.isHittable)
        openSidebar()
        guard let again = row("Add API Rate Limiting") else { return XCTFail("no row") }
        again.tap()

        XCTAssertTrue(shown(jump))
        guard let same = shownReply(saying: text) else { return XCTFail("the reply isn't where it was") }
        XCTAssertEqual(settled(same), top, accuracy: 2)
    }

    func testAThreadScrolledUpLessThanHalfAPageOpensAtItsEnd() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        guard let reply = shownReply(), let text = reply.value as? String else { return XCTFail("no reply") }
        let top = settled(reply)
        let middle = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
        middle.press(forDuration: 0.05, thenDragTo: middle.withOffset(CGVector(dx: 0, dy: 90)), withVelocity: .slow, thenHoldForDuration: 0.5)
        XCTAssertGreaterThan(settled(reply), top + 40)

        openSidebar()
        guard let other = row("Screenshot of the Landing Page") else { return XCTFail("no row") }
        other.tap()
        openSidebar()
        guard let again = row("Add API Rate Limiting") else { return XCTFail("no row") }
        again.tap()

        guard let same = shownReply(saying: text) else { return XCTFail("the thread isn't at its end") }
        XCTAssertEqual(settled(same), top, accuracy: 2)
    }

    /// The first reply on the screen above the composer, or the one that says `text`.
    private func shownReply(saying text: String? = nil) -> XCUIElement? {
        let composer = app.textViews.firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        sleep(1)
        return app.textViews.allElementsBoundByIndex.first { reply in
            guard reply.isHittable, reply.frame.height > 40, reply.frame.maxY < composer.frame.minY - 40 else { return false }
            return text.map { reply.value as? String == $0 } ?? true
        }
    }

    func testASwipeToTheLeftShowsThePanelAndOneBackHidesItWithoutTheSidebar() {
        let back = panelBack
        swipeLeftAcrossTheTitle()
        XCTAssertTrue(shown(back))
        app.swipeRight()
        XCTAssertTrue(back.waitForNonExistence(timeout: 3))
        XCTAssertTrue(app.buttons["Threads"].isHittable)
        XCTAssertFalse(newThread.exists && newThread.isHittable)
    }

    /// A terminal's keyboard goes away on a tap on the bar beside the panel's tabs, on the key bar's
    /// button and with the back button.
    func testTheTerminalsKeyboardGoesOnATapOnTheBarAboveTheKeyBarsButtonAndBack() {
        app.swipeRight()
        guard let thread = row("Screenshot of the Landing Page") else { return XCTFail("no row") }
        thread.tap()
        app.buttons["Files and changes"].tap()
        let back = panelBack
        XCTAssertTrue(shown(back))
        guard let terminal = panelButton("Terminal") else { return XCTFail("no terminal") }
        terminal.tap()
        let keyboard = app.keyboards.firstMatch
        let typeIn = {
            self.app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
            XCTAssertTrue(keyboard.waitForExistence(timeout: 5))
        }
        typeIn()
        back.coordinate(withNormalizedOffset: CGVector(dx: 7, dy: 0.5)).tap()
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 3))
        typeIn()
        app.buttons["Hide the keyboard"].tap()
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 3))
        typeIn()
        back.tap()
        XCTAssertTrue(back.waitForNonExistence(timeout: 3))
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 1), "the terminal hidden with the panel doesn't keep the keyboard")
    }

    func testATapOnALinearIssueOpensIt() {
        app.swipeRight()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        app.buttons["Files and changes"].tap()
        XCTAssertTrue(shown(panelBack))
        let linear = app.buttons["Linear"].firstMatch
        XCTAssertTrue(linear.waitForExistence(timeout: 5))
        linear.tap()
        let issue = app.buttons["ENG-1 Greet by name"]
        XCTAssertTrue(issue.waitForExistence(timeout: 10))
        app.textFields["Search"].tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
        issue.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 3))
        XCTAssertTrue(app.buttons["Work on Issue"].waitForExistence(timeout: 10))
        panelBack.tap()
    }

    func testReturnInANewIssuesTitleGoesOnToItsDescription() {
        app.swipeRight()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        app.buttons["Files and changes"].tap()
        let issue = app.buttons["ENG-1 Greet by name"]
        guard let linear = panelButton("Linear") else { return XCTFail("no Linear tab") }
        linear.tap()
        XCTAssertTrue(issue.waitForExistence(timeout: 10))
        app.buttons["New issue"].tap()
        let title = app.textFields["Title"]
        XCTAssertTrue(title.waitForExistence(timeout: 3))
        title.tap()
        type("Greet in French", into: title)
        title.typeText("\n")
        app.typeText("Say bonjour")
        XCTAssertEqual(title.value as? String, "Greet in French")
        XCTAssertTrue(app.textViews.matching(NSPredicate(format: "value == %@", "Say bonjour")).firstMatch.waitForExistence(timeout: 3))
    }

    func testASwipeToTheRightOnAThreadInTheSidebarMarksItDone() {
        app.swipeRight()
        guard let thread = row("Use an F-String in Greet") else { return XCTFail("no row") }
        thread.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: thread.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)))
        let undo = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Undo'")).firstMatch
        XCTAssertTrue(shown(undo))
        // The swipe was the row's, so the sidebar is where it was.
        XCTAssertTrue(newThread.isHittable)
        undo.tap()
        XCTAssertTrue(undo.waitForNonExistence(timeout: 3))
    }

    /// A hold lifts the row and a move drags it out of its menu.
    func testAThreadDragsOutOfItsMenuAboveAnotherAndTheOrderStays() {
        openSidebar()
        XCTAssertTrue(shown(newThread))
        let pairs = seeded.enumerated().flatMap { index, title in seeded.dropFirst(index + 1).map { (title, $0) } }
        guard case let (oneTitle, otherTitle)? = pairs.first(where: { bothShown($0.0, $0.1) != nil }),
            case let (one, other)? = bothShown(oneTitle, otherTitle)
        else { return XCTFail("no rows") }
        let (upper, lower) = one.frame.minY < other.frame.minY ? (one, other) : (other, one)
        let (upperTitle, lowerTitle) = upper == one ? (oneTitle, otherTitle) : (otherTitle, oneTitle)
        AnimationWait.skipped {
            // Long enough for the menu to be up on a busy Mac: a finger that sets out just as it comes up lifts nothing.
            lower.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(
                forDuration: 3, thenDragTo: upper.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15)), withVelocity: .slow,
                thenHoldForDuration: 0.4
            )
            XCTAssertTrue(app.buttons["Rename"].waitForNonExistence(timeout: 5), "the row didn't lift out of its menu")
        }
        XCTAssertTrue(ordered(lowerTitle, above: upperTitle))
        // The drag was the row's, so the sidebar is where it was.
        XCTAssertTrue(newThread.isHittable)
        app.terminate()
        app.launch()
        XCTAssertTrue(app.buttons["Threads"].waitForExistence(timeout: 30))
        app.swipeRight()
        XCTAssertTrue(ordered(lowerTitle, above: upperTitle))
    }

    /// A hold lifts a row of what a blank tab offers and a move drags it above another, and the
    /// order stays.
    func testAHoldAndAMoveOnARowOfTheBlankTabDragsItAboveAnotherAndTheOrderStays() {
        openBlankPanel()
        guard let agents = panelButton("Agents"), let files = panelButton("Files") else { return XCTFail("no rows") }
        let (upper, lower) = agents.frame.minY < files.frame.minY ? ("Agents", "Files") : ("Files", "Agents")
        drag(lower, before: upper, along: .vertical)
        XCTAssertTrue(panelOrdered(lower, before: upper, along: .vertical))
        app.terminate()
        app.launch()
        XCTAssertTrue(app.buttons["Threads"].waitForExistence(timeout: 30))
        openBlankPanel()
        XCTAssertTrue(panelOrdered(lower, before: upper, along: .vertical))
    }

    /// A swipe that sets out on a row of the blank tab still hides the panel.
    func testASwipeToTheRightOnARowOfTheBlankTabHidesThePanel() {
        openBlankPanel()
        guard let agents = panelButton("Agents") else { return XCTFail("no row") }
        let back = panelBack
        let start = agents.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 300, dy: 0)), withVelocity: .fast, thenHoldForDuration: 0)
        XCTAssertTrue(back.waitForNonExistence(timeout: 3))
    }

    /// The panel's tabs keep a swipe that starts on them, with nothing more to scroll to either.
    func testASwipeToTheRightOnThePanelsTabsLeavesThePanel() {
        openBlankPanel()
        panelButton("Agents")?.tap()
        XCTAssertNotNil(panelButton("New tab"))
        guard let agents = panelButton("Agents") else { return XCTFail("no tab") }
        let start = agents.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 250, dy: 0)), withVelocity: .fast, thenHoldForDuration: 0)
        XCTAssertFalse(panelBack.waitForNonExistence(timeout: 2))
        XCTAssertTrue(panelBack.isHittable)
    }

    /// A hold lifts a tab of the panel and a move drags it before another, along the strip only, so
    /// a finger that wanders under it still moves it. A hold that doesn't move brings up the tab's
    /// menu, and the tab stays once the menu goes.
    func testAHoldAndAMoveOnAPanelTabDragsItBeforeAnother() {
        openBlankPanel()
        panelButton("Agents")?.tap()
        panelButton("New tab")?.tap()
        panelButton("Files")?.tap()
        drag("Files", before: "Agents", along: .horizontal)
        XCTAssertTrue(panelOrdered("Files", before: "Agents", along: .horizontal))
        panelButton("Agents")?.press(forDuration: 1.2)
        XCTAssertTrue(app.menuItems["Close Others"].waitForExistence(timeout: 3))
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8)).tap()
        XCTAssertTrue(app.menuItems["Close Others"].waitForNonExistence(timeout: 3))
        XCTAssertNotNil(panelButton("Agents"))
        drag("Agents", before: "Files", along: .horizontal)
        XCTAssertTrue(panelOrdered("Agents", before: "Files", along: .horizontal))
        guard let agents = panelButton("Agents"), let files = panelButton("Files") else { return XCTFail("no tabs") }
        agents.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(
            forDuration: 0.4, thenDragTo: files.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 8)), withVelocity: .slow,
            thenHoldForDuration: 0.4)
        XCTAssertTrue(panelOrdered("Files", before: "Agents", along: .horizontal))
    }

    private var panelBack: XCUIElement { app.buttons["Back"].firstMatch }

    /// Opens the panel on its blank tab.
    private func openBlankPanel() {
        app.buttons["Files and changes"].tap()
        XCTAssertTrue(shown(panelBack))
    }

    /// The button on the screen with the title, once it is still: the panel slides in with its buttons.
    private func panelButton(_ title: String) -> XCUIElement? {
        let found = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", title))
        var still: XCUIElement?
        var last: CGRect?
        _ = eventually(timeout: 5) {
            let button = found.allElementsBoundByIndex.first { $0.isHittable }
            let frame = button?.frame
            if let frame, frame == last { still = button }
            last = frame
            return still != nil
        }
        return still
    }

    private func drag(_ title: String, before other: String, along axis: Axis) {
        guard let moved = panelButton(title), let target = panelButton(other) else { return XCTFail("nothing to drag") }
        let end = axis == .horizontal ? CGVector(dx: 0.15, dy: 0.5) : CGVector(dx: 0.5, dy: 0.15)
        moved.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(
            forDuration: 0.8, thenDragTo: target.coordinate(withNormalizedOffset: end), withVelocity: .slow, thenHoldForDuration: 0.4)
    }

    private enum Axis { case horizontal, vertical }

    private func panelOrdered(_ title: String, before other: String, along axis: Axis) -> Bool {
        for _ in 0..<10 {
            if let one = panelButton(title), let two = panelButton(other),
               axis == .horizontal ? one.frame.minX < two.frame.minX : one.frame.minY < two.frame.minY
            {
                return true
            }
            sleep(1)
        }
        return false
    }

    func testAHoldOnAThreadBringsUpItsMenu() {
        openSidebar()
        guard let thread = row("Screenshot of the Landing Page") else { return XCTFail("no row") }
        hold(thread) { pick(app.buttons["Rename"]) }
        XCTAssertTrue(app.alerts["Rename Thread"].waitForExistence(timeout: 3))
        app.alerts["Rename Thread"].buttons["Cancel"].tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForNonExistence(timeout: 3))
    }

    /// Picks `item` in the snooze menu in the thread's menu.
    private func snooze(_ title: String, _ item: String) {
        guard let thread = row(title) else { return XCTFail("no row") }
        hold(thread) {
            // The row's swipe has a Snooze of its own, which lies hidden behind the menu.
            let named = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Snooze'"))
            let snooze = { named.allElementsBoundByIndex.first { $0.isHittable } }
            XCTAssertTrue(eventually { snooze() != nil })
            settle("the menu") { snooze()?.frame }
            snooze()?.tap()
            XCTAssertTrue(app.buttons["In 6 Hours"].waitForExistence(timeout: 15))
            pick(app.buttons[item])
        }
    }

    func testCustomReadsAWrittenTimeAndSnoozesUntilAPickedDateAndEditOpensTheSettings() throws {
        let nextMonth = try XCTUnwrap(Calendar.current.date(byAdding: .month, value: 1, to: Date())).formatted(.dateTime.month(.wide))
        openSidebar()
        snooze("Screenshot of the Landing Page", "Custom")
        XCTAssertTrue(app.navigationBars["Snooze Until"].waitForExistence(timeout: 5))
        type("7 days 16:00", into: app.textFields["Try 4 pm, 2 days or Feb 9"])
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'In 7 Days'")).firstMatch.waitForExistence(timeout: 5))
        app.buttons["Pick a Date"].tap()
        let page = app.navigationBars["Pick a Date"]
        XCTAssertTrue(page.waitForExistence(timeout: 5))
        app.buttons["Next Month"].tap()
        let day = app.datePickers.buttons.matching(NSPredicate(format: "label CONTAINS %@", "\(nextMonth) 15")).firstMatch
        XCTAssertTrue(shown(day))
        day.tap()
        page.buttons["Snooze"].tap()
        let undo = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Undo'")).firstMatch
        XCTAssertTrue(shown(undo))
        undo.tap()
        XCTAssertTrue(undo.waitForNonExistence(timeout: 3))

        snooze("Screenshot of the Landing Page", "Edit")
        XCTAssertTrue(app.navigationBars["General"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Next Week (Monday)"].waitForExistence(timeout: 5))
    }

    func testAChangedSnoozeTimeAsksBeforeItResets() {
        openSidebar()
        app.buttons["Account"].tap()
        XCTAssertTrue(shown(app.buttons["Settings"]))
        app.buttons["Settings"].tap()
        XCTAssertTrue(shown(app.navigationBars["Settings"]))
        app.buttons["General"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["General"].waitForExistence(timeout: 5))
        let tomorrow = app.datePickers.firstMatch
        for _ in 0..<4 where !tomorrow.exists || tomorrow.frame.maxY > app.frame.maxY * 0.75 { app.swipeUp(velocity: .slow) }
        let reset = app.buttons["Reset"]
        XCTAssertFalse(reset.exists)
        tomorrow.buttons.firstMatch.tap()
        let hour = app.pickerWheels.firstMatch
        XCTAssertTrue(hour.waitForExistence(timeout: 5))
        let is24Hour = (hour.value as? String)?.hasPrefix("0") == true
        hour.adjust(toPickerWheelValue: is24Hour ? "07" : "7")
        app.navigationBars["General"].tap()
        XCTAssertTrue(reset.waitForExistence(timeout: 5))
        reset.tap()
        let asked = app.alerts["Reset the Snooze Times?"]
        XCTAssertTrue(asked.waitForExistence(timeout: 5))
        asked.buttons["Reset"].tap()
        XCTAssertTrue(reset.waitForNonExistence(timeout: 5))
    }

    func testABotsDetailsOpenItsChatOverTheSidebar() {
        openSidebar()
        guard let bot = row("Nap") else { return XCTFail("no row") }
        hold(bot) { pick(app.buttons["Details"]) }
        let open = app.buttons["Open Chat"]
        XCTAssertTrue(shown(open))
        open.tap()
        XCTAssertTrue(open.waitForNonExistence(timeout: 3))
        XCTAssertTrue(eventually { !newThread.exists || !newThread.isHittable })
        XCTAssertTrue(shown(app.buttons["Threads"]))
    }

    func testAHoldOnSendSendsTheMessageAsASideChat() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        let composer = app.textViews.firstMatch
        composer.tap()
        type("Why a token bucket?", into: composer)
        app.buttons["Send"].press(forDuration: 1.2)
        let sideChat = app.buttons["Send as Side Chat"]
        XCTAssertTrue(shown(sideChat))
        sideChat.tap()
        XCTAssertTrue(shown(app.buttons["Open as a thread"]))
    }

    /// Reply under a side chat's reply answers it in the side chat's own composer, and the panel stays.
    func testAReplyInASideChatIsAnsweredInItsOwnComposer() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        let composer = app.textViews.firstMatch
        composer.tap()
        type("Why a token bucket?", into: composer)
        app.buttons["Send"].press(forDuration: 1.2)
        pick(app.buttons["Send as Side Chat"])
        let asThread = app.buttons["Open as a thread"]
        XCTAssertTrue(shown(asThread))
        _ = app.buttons["Stop"].waitForExistence(timeout: 5)
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 30))
        guard let reply = lastShown(app.buttons.matching(identifier: "Reply")) else { return XCTFail("no reply") }
        settle("the reply") { reply.frame.minY }
        reply.tap()
        let sends = app.buttons.matching(identifier: "Send")
        XCTAssertTrue(eventually { sends.allElementsBoundByIndex.contains { $0.isHittable && $0.isEnabled } })
        XCTAssertTrue(asThread.isHittable)
        app.buttons["Delete the side chat"].tap()
        XCTAssertTrue(asThread.waitForNonExistence(timeout: 5))
    }

    func testAHoldOnAPictureInTheMediaTabShowsItInTheChat() {
        let back = panelBack
        openScreenshotInTheMediaTab().press(forDuration: 1.2)
        let showInChat = app.buttons["Show in Chat"]
        XCTAssertTrue(shown(showInChat))
        XCTAssertTrue(app.buttons["Add to Message"].exists)
        showInChat.tap()
        XCTAssertTrue(back.waitForNonExistence(timeout: 3))
        XCTAssertTrue(app.buttons["Threads"].isHittable)
    }

    func testAPictureOpenedFromTheMediaTabShowsItInTheChatFromTheViewersMenu() {
        let back = panelBack
        openScreenshotInTheMediaTab().tap()
        let more = app.buttons["More"]
        XCTAssertTrue(shown(more))
        more.tap()
        let showInChat = app.buttons["Show in Chat"]
        XCTAssertTrue(shown(showInChat))
        showInChat.tap()
        XCTAssertTrue(more.waitForNonExistence(timeout: 3))
        XCTAssertTrue(back.waitForNonExistence(timeout: 3))
    }

    func testSwipesInTheViewerGoThroughTheMediaTabsPicturesInItsOrder() {
        addTeardownBlock { [self] in deleteThread("Effort Level Icons") }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("show the icons")
        swipeLeftAcrossTheTitle()
        let back = panelBack
        XCTAssertTrue(shown(back))
        let media = app.buttons["Media"].firstMatch
        XCTAssertTrue(media.waitForExistence(timeout: 5))
        media.tap()
        let newest = app.buttons["mark-white.svg"].firstMatch
        XCTAssertTrue(newest.waitForExistence(timeout: 10))
        newest.tap()
        XCTAssertTrue(app.staticTexts["5 of 5"].waitForExistence(timeout: 5))
        app.swipeLeft()
        XCTAssertTrue(app.staticTexts["4 of 5"].waitForExistence(timeout: 3))
        XCTAssertTrue(app.staticTexts["mark-black.svg"].exists)
        app.swipeRight()
        XCTAssertTrue(app.staticTexts["5 of 5"].waitForExistence(timeout: 3))
        XCTAssertTrue(app.staticTexts["mark-white.svg"].exists)
        app.buttons["Close"].tap()
        XCTAssertTrue(shown(back))
        back.tap()
    }

    func testSwipesFromAPictureTheAgentSentGoThroughAllOfTheThreadsPictures() {
        addTeardownBlock { [self] in deleteThread("Effort Level Icons") }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("show the icons")
        send("send the screenshot along the way")
        let sent = app.descendants(matching: .any).matching(identifier: "The landing page").firstMatch
        XCTAssertTrue(sent.waitForExistence(timeout: 10))
        XCTAssertTrue(eventually { sent.isHittable })
        sent.tap()
        XCTAssertTrue(app.staticTexts["6 of 6"].waitForExistence(timeout: 5))
        app.swipeRight()
        XCTAssertTrue(app.staticTexts["5 of 6"].waitForExistence(timeout: 3))
        XCTAssertTrue(app.staticTexts["mark-white.svg"].exists)
        app.swipeLeft()
        XCTAssertTrue(app.staticTexts["6 of 6"].waitForExistence(timeout: 3))
        XCTAssertTrue(app.staticTexts["screenshot.png"].exists)
        app.buttons["Close"].tap()
        XCTAssertTrue(app.staticTexts["6 of 6"].waitForNonExistence(timeout: 3))

        swipeLeftAcrossTheTitle()
        let back = panelBack
        XCTAssertTrue(shown(back))
        let media = app.buttons["Media"].firstMatch
        XCTAssertTrue(media.waitForExistence(timeout: 5))
        media.tap()
        let newest = app.buttons["screenshot.png"].firstMatch
        XCTAssertTrue(newest.waitForExistence(timeout: 10))
        newest.tap()
        XCTAssertTrue(app.staticTexts["6 of 6"].waitForExistence(timeout: 5))
        app.swipeLeft()
        XCTAssertTrue(app.staticTexts["5 of 6"].waitForExistence(timeout: 3))
        XCTAssertTrue(app.staticTexts["mark-white.svg"].exists)
        app.buttons["Close"].tap()
        XCTAssertTrue(shown(back))
        back.tap()
    }

    /// The agent's screenshot in the Media tab of its thread.
    private func openScreenshotInTheMediaTab() -> XCUIElement {
        openSidebar()
        guard let thread = row("Screenshot of the Landing Page") else {
            XCTFail("no row")
            return app
        }
        thread.tap()
        app.buttons["Files and changes"].tap()
        XCTAssertTrue(shown(panelBack))
        // A terminal an earlier test left running opens as the thread's tab, in place of the blank one.
        let newTab = app.buttons["New tab"].firstMatch
        if newTab.waitForExistence(timeout: 1) { newTab.tap() }
        let media = app.buttons["Media"].firstMatch
        XCTAssertTrue(media.waitForExistence(timeout: 5))
        media.tap()
        let picture = app.buttons["screenshot.png"].firstMatch
        XCTAssertTrue(picture.waitForExistence(timeout: 10))
        return picture
    }

    /// A swipe to the left across the thread's title, where nothing of the transcript scrolls sideways.
    private func swipeLeftAcrossTheTitle() {
        let title = app.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.095))
        title.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.095)), withVelocity: .fast, thenHoldForDuration: 0)
    }

    /// Swipes the sidebar in, again if the client was still loading its threads.
    private func openSidebar() {
        for _ in 0..<3 {
            app.swipeRight()
            if shown(newThread) { return }
        }
    }

    /// Whether the sidebar lists the one thread's row over the other's, once both are drawn.
    private func ordered(_ title: String, above other: String) -> Bool {
        for _ in 0..<10 {
            if case let (one, two)? = bothShown(title, other), one.frame.minY < two.frame.minY { return true }
            sleep(1)
        }
        return false
    }

    /// A finger slid sideways across the usage chart points at the day under it, which the legend
    /// then names, and leaves the page where it is. One slid up the chart scrolls the page. One slid
    /// across the cells of when the user works picks the cell it ends on.
    func testAFingerSlidAcrossTheUsageChartsPointsAtWhatIsUnderItAndOneSlidUpScrollsThePage() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Account"].tap()
        app.buttons["Usage"].tap()
        app.buttons["Activity"].tap()
        let heading = app.staticTexts["Over Time"]
        let below = app.staticTexts["When You Work"]
        XCTAssertTrue(shown(heading))
        XCTAssertTrue(below.waitForExistence(timeout: 10))
        let pointedDay = app.staticTexts.matching(NSPredicate(format: "label MATCHES %@", "^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*[ ,][^·]+$")).firstMatch
        let cellSaid = app.staticTexts.matching(NSPredicate(format: "label MATCHES %@", "^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*,.*· .* turns?$")).firstMatch
        XCTAssertTrue(cellSaid.waitForExistence(timeout: 10))
        XCTAssertFalse(pointedDay.exists)
        let top = settled(heading)
        let middle = (app.buttons["Turns"].frame.maxY + below.frame.minY) / 2
        let chart = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.width * 0.2, dy: middle))
        chart.press(forDuration: 0.05, thenDragTo: chart.withOffset(CGVector(dx: app.frame.width * 0.5, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertTrue(pointedDay.waitForExistence(timeout: 3))
        XCTAssertEqual(heading.frame.minY, top, accuracy: 1)
        chart.press(forDuration: 0.05, thenDragTo: chart.withOffset(CGVector(dx: 0, dy: -400)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertLessThan(heading.frame.minY, top - 50)
        let row = app.staticTexts["Wed"]
        XCTAssertTrue(shown(cellSaid))
        XCTAssertTrue(shown(row))
        let latest = cellSaid.label
        let cells = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: row.frame.maxX + 30, dy: row.frame.midY))
        cells.press(forDuration: 0.05, thenDragTo: cells.withOffset(CGVector(dx: app.frame.width * 0.5, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0)
        let moved = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label != %@", latest), object: cellSaid)
        XCTAssertEqual(XCTWaiter.wait(for: [moved], timeout: 3), .completed)
    }

    /// A day tapped on the usage chart stays while a button beside it is pressed, and a tap on the
    /// page off the charts lets it go, so that the legend says the whole period again.
    func testATapOffTheUsageChartsLetsGoTheDayTheyPointAt() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Account"].tap()
        app.buttons["Usage"].tap()
        app.buttons["Activity"].tap()
        let heading = app.staticTexts["Over Time"]
        let below = app.staticTexts["When You Work"]
        XCTAssertTrue(shown(heading))
        XCTAssertTrue(below.waitForExistence(timeout: 10))
        let pointedDay = app.staticTexts.matching(NSPredicate(format: "label MATCHES %@", "^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*[ ,][^·]+$")).firstMatch
        let cellSaid = app.staticTexts.matching(NSPredicate(format: "label MATCHES %@", "^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*,.*· .* turns?$")).firstMatch
        XCTAssertTrue(cellSaid.waitForExistence(timeout: 10))
        XCTAssertFalse(pointedDay.exists)
        let middle = (app.buttons["Turns"].frame.maxY + below.frame.minY) / 2
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.width * 0.6, dy: middle)).tap()
        XCTAssertTrue(pointedDay.waitForExistence(timeout: 3))
        app.buttons["Turns"].tap()
        XCTAssertTrue(pointedDay.waitForExistence(timeout: 3))
        heading.tap()
        XCTAssertTrue(pointedDay.waitForNonExistence(timeout: 3))
    }

    /// Usage reads its page again from the button in its bar, so a finger dragging the page down
    /// takes the sheet away instead.
    func testUsageRefreshesFromItsButtonAndADragDownClosesIt() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Account"].tap()
        app.buttons["Usage"].tap()
        let title = app.navigationBars["Usage"]
        XCTAssertTrue(shown(title))
        let refresh = app.buttons["Refresh"]
        XCTAssertTrue(shown(refresh))
        refresh.tap()
        let done = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: refresh)
        XCTAssertEqual(XCTWaiter.wait(for: [done], timeout: 10), .completed)
        let page = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
        page.press(forDuration: 0.05, thenDragTo: page.withOffset(CGVector(dx: 0, dy: app.frame.height * 0.6)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertTrue(title.waitForNonExistence(timeout: 3))
    }

    func testSettingsOpenInASheetWhoseSectionsPushAndCloseTakesThemAway() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Account"].tap()
        app.buttons["Settings"].tap()
        let title = app.navigationBars["Settings"]
        XCTAssertTrue(shown(title))
        app.buttons["Servers"].tap()
        XCTAssertTrue(shown(app.navigationBars["Servers"]))
        swipeFromTheEdge()
        XCTAssertTrue(shown(title))
        title.buttons["Close"].tap()
        XCTAssertTrue(title.waitForNonExistence(timeout: 3))
        XCTAssertTrue(shown(newThread))
    }

    /// The Servers page of the settings, scrolled to the setting `title`: the switch for all servers
    /// under it, and the row that opens each server's own.
    private func allServersRows(under title: String) -> (all: XCUIElement, servers: XCUIElement)? {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Account"].tap()
        XCTAssertTrue(shown(app.buttons["Settings"]))
        app.buttons["Settings"].tap()
        XCTAssertTrue(shown(app.navigationBars["Settings"]))
        app.buttons["Servers"].tap()
        XCTAssertTrue(shown(app.navigationBars["Servers"]))
        let heading = app.staticTexts[title]
        for _ in 0..<12 where !heading.exists || heading.frame.maxY > app.frame.height * 0.45 {
            let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.7))
            from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: -app.frame.height * 0.3)))
        }
        guard heading.exists else { return nil }
        let under = { (rows: XCUIElementQuery, label: String) in
            rows.matching(NSPredicate(format: "label MATCHES %@", label)).allElementsBoundByIndex
                .first { $0.frame.minY > heading.frame.minY }
        }
        guard let all = under(app.switches, "All servers"), let servers = under(app.buttons, "Servers, \\d+ of \\d+") else { return nil }
        return (all, servers)
    }

    func testTheSwitchForAllServersTurnsEachOnAndOffAndFollowsThem() {
        let title = "Pick the Account for New Threads"
        guard let (all, servers) = allServersRows(under: title) else { return XCTFail("the setting has its two rows") }
        let press = { (toggle: XCUIElement) in toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)).tap() }
        let studio = app.switches.matching(NSPredicate(format: "label BEGINSWITH 'studio'")).firstMatch

        press(all)
        XCTAssertTrue(eventually { all.value as? String == "1" && !servers.label.contains("0 of") })
        press(all)
        XCTAssertTrue(eventually { all.value as? String == "0" && servers.label.contains("0 of") }, "off, it is off on each")

        servers.tap()
        XCTAssertTrue(shown(app.navigationBars[title]))
        XCTAssertEqual(studio.value as? String, "0")
        press(studio)
        XCTAssertTrue(eventually { studio.value as? String == "1" })
        press(studio)
        XCTAssertTrue(eventually { studio.value as? String == "0" })
        app.navigationBars[title].buttons.firstMatch.tap()
        XCTAssertTrue(eventually { all.exists && all.value as? String == "0" })
    }

    func testTheKeyboardsReturnPutsInTheFirstSkillOfTheMenu() {
        let composer = app.textViews.firstMatch
        XCTAssertTrue(shown(composer))
        composer.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
        type("$sh", into: composer)
        let menu = app.descendants(matching: .any)["Skills"]
        XCTAssertTrue(menu.waitForExistence(timeout: 5))
        app.keyboards.buttons.matching(NSPredicate(format: "label ==[c] %@", "return")).firstMatch.tap()
        XCTAssertTrue(menu.waitForNonExistence(timeout: 3))
        let written = composer.value as? String ?? ""
        XCTAssertFalse(written.contains("$sh") || written.contains("\n"), written)
        composer.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 4))
    }

    func testATapOnASkillInTheMenuPutsItIn() {
        let composer = app.textViews.firstMatch
        XCTAssertTrue(shown(composer))
        composer.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
        type("$sh", into: composer)
        let menu = app.descendants(matching: .any)["Skills"]
        XCTAssertTrue(menu.waitForExistence(timeout: 5))
        let row = menu.buttons.firstMatch
        XCTAssertTrue(shown(row))
        row.tap()
        XCTAssertTrue(menu.waitForNonExistence(timeout: 3))
        let written = composer.value as? String ?? ""
        XCTAssertFalse(written.contains("$sh"), written)
        XCTAssertTrue(app.keyboards.firstMatch.exists)
        composer.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 4))
    }

    func testCommandsOpenInASheetWhosePagesPushAndCloseTakesThemAway() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Commands"].tap()
        let title = app.navigationBars["Commands"]
        XCTAssertTrue(shown(title))
        tapRow("Add Project")
        XCTAssertTrue(shown(app.navigationBars["Add Project"]))
        tapRow("New Project")
        XCTAssertTrue(shown(app.navigationBars["New Project"]))
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
        app.navigationBars["New Project"].buttons.firstMatch.tap()
        XCTAssertTrue(shown(app.navigationBars["Add Project"]))
        swipeFromTheEdge()
        XCTAssertTrue(shown(title))
        title.buttons["Close"].tap()
        XCTAssertTrue(title.waitForNonExistence(timeout: 3))
        XCTAssertTrue(shown(newThread))
    }

    /// A question that is sent leaves the field and is the line over its answer, until another is sent.
    func testAQuestionToAskAILeavesTheFieldAndShowsOverItsAnswer() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Commands"].tap()
        XCTAssertTrue(shown(app.navigationBars["Commands"]))
        app.buttons["Ask AI"].firstMatch.tap()
        XCTAssertTrue(shown(app.navigationBars["Ask AI"]))
        let field = app.textFields["Ask about threads or settings"]
        let send = app.buttons["Ask"]
        XCTAssertTrue(shown(send))
        XCTAssertFalse(send.isEnabled)
        let answered = { (question: String) in self.app.staticTexts["Answered: \(question)"] }
        let ahead = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Ask in a New Thread")).firstMatch
        let first = "Where did I say the login page loads slowly?"
        let second = "What did I highlight this week?"
        for question in [first, second] {
            field.tap()
            type(question, into: field)
            XCTAssertTrue(send.isEnabled)
            send.tap()
            if question == first { XCTAssertTrue(app.staticTexts["Answering: \(first)"].waitForExistence(timeout: 3)) }
            XCTAssertTrue(answered(question).waitForExistence(timeout: 20))
            XCTAssertTrue(ahead.exists)
            XCTAssertNotEqual(field.value as? String, question)
            XCTAssertFalse(send.isEnabled)
            keep(question)
        }
        XCTAssertFalse(answered(first).exists)
    }

    func testATapInASheetBesideItsFieldPutsTheKeyboardAway() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.buttons["Commands"].tap()
        XCTAssertTrue(shown(app.navigationBars["Commands"]))
        tapRow("Add Project")
        tapRow("New Project")
        let bar = app.navigationBars["New Project"]
        XCTAssertTrue(shown(bar))
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
        bar.staticTexts["New Project"].tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 3))
    }

    /// Commands find only in a thread open on the main screen, and put the sidebar away to show it.
    func testCommandsFindInTheOpenThreadOnly() {
        let find = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Search in Thread")).firstMatch
        openSidebar()
        newThread.tap()
        openSidebar()
        app.buttons["Commands"].tap()
        XCTAssertTrue(shown(app.navigationBars["Commands"]))
        XCTAssertFalse(find.exists)
        app.navigationBars["Commands"].buttons["Close"].tap()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        openSidebar()
        app.buttons["Commands"].tap()
        XCTAssertTrue(shown(find))
        find.tap()
        XCTAssertTrue(shown(app.textFields["Search in thread"]))
        XCTAssertFalse(newThread.exists && newThread.isHittable)
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
        type("limit", into: app.textFields["Search in thread"])
        let next = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Next match")).firstMatch
        XCTAssertTrue(next.waitForExistence(timeout: 5) && next.isEnabled)
        next.tap()
    }

    /// The thread's title opens its menu, whose Search in Thread opens the search bar on it.
    func testTheTitleOpensTheThreadsMenu() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        let menu = app.buttons["Thread menu"]
        XCTAssertTrue(shown(menu))
        menu.tap()
        XCTAssertTrue(shown(app.buttons["Rename"]))
        app.buttons["Search in Thread"].tap()
        XCTAssertTrue(shown(app.textFields["Search in thread"]))
    }

    /// Keeps a picture of the screen in the test's results.
    private func keep(_ name: String) {
        let picture = XCTAttachment(screenshot: app.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }

    private func tapRow(_ title: String) {
        let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", title)).firstMatch
        XCTAssertTrue(shown(row))
        row.tap()
    }

    private func swipeFromTheEdge() {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)), withVelocity: .slow, thenHoldForDuration: 0)
    }

    func testATapBesideTheSidebarsSearchPutsTheKeyboardAway() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.textFields["Search"].tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
        app.images["Motile"].tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 3))
        XCTAssertTrue(newThread.isHittable)
    }

    func testTheSidebarsSearchTakesItsLineUntilItIsClosed() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.textFields["Search"].tap()
        type("api", into: app.textFields["Search"])
        let close = app.buttons["Close search"]
        XCTAssertTrue(shown(close))
        XCTAssertFalse(newThread.exists)
        close.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 3))
        XCTAssertTrue(shown(newThread))
        XCTAssertEqual(app.textFields["Search"].value as? String ?? "", "")
    }

    func testTheSidebarsSearchFindsAThreadByItsMessagesAndOpensIt() {
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        app.textFields["Search"].tap()
        type("handlers", into: app.textFields["Search"])
        let found = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "reach the handlers"))
        XCTAssertTrue(found.firstMatch.waitForExistence(timeout: 5))
        guard let result = found.allElementsBoundByIndex.first(where: { $0.isHittable }) else { return XCTFail("no result") }
        XCTAssertTrue(result.label.contains("Add API Rate Limiting"))
        result.tap()
        XCTAssertTrue(newThread.waitForNonExistence(timeout: 3) || !newThread.isHittable)
        app.swipeRight()
        XCTAssertTrue(shown(newThread))
        XCTAssertEqual(app.textFields["Search"].value as? String ?? "", "")
    }

    /// A drag on what a program's page takes, its canvas here, is the page's: the transcript stays
    /// where it is and the sidebar doesn't come in. One beside the page scrolls the transcript. In a
    /// thread of its own, deleted after, so that the others don't find a canvas where they swipe.
    func testADragOnAProgramsCanvasIsThePagesAndOneBesideItScrollsTheTranscript() {
        addTeardownBlock { [self] in deleteThread("Catch the Dot") }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("show the ui html")
        send("show the ui html")
        guard let page = lastShown(app.webViews),
            let title = lastShown(app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Take a little break")))
        else { return XCTFail("no program") }
        let top = settled(title)
        let canvas = page.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: page.frame.width / 2, dy: 150))
        canvas.press(forDuration: 0.1, thenDragTo: canvas.withOffset(CGVector(dx: 0, dy: 160)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertEqual(title.frame.minY, top, accuracy: 1)
        canvas.press(forDuration: 0.1, thenDragTo: canvas.withOffset(CGVector(dx: 160, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertFalse(newThread.exists && newThread.isHittable)
        let beside = page.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 1)).withOffset(CGVector(dx: 0, dy: 40))
        beside.press(forDuration: 0.1, thenDragTo: beside.withOffset(CGVector(dx: 0, dy: 160)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertGreaterThan(title.frame.minY, top + 50)
    }

    /// A finger dragged on a map pans it: the transcript stays where it is and the sidebar doesn't
    /// come in. In a thread of its own, deleted after.
    func testAFingerDraggedOnAMapPansItAndLeavesTheTranscript() {
        addTeardownBlock { [self] in deleteThread("San Francisco, Your Way") }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("show the ui map")
        send("show the ui map")
        guard let map = lastShown(app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Map"))),
            let title = lastShown(app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "San Francisco, your way")))
        else { return XCTFail("no map") }
        let top = settled(title)
        let pins = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Coit Tower"))
        guard let before = lastShown(pins)?.frame.midY else { return XCTFail("no pin") }
        // One look, without waiting for the pin to show as lastShown does.
        let pin = { pins.allElementsBoundByIndex.last(where: { $0.isHittable })?.frame.midY }
        let start = map.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
        start.press(forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: 0, dy: 80)), withVelocity: .slow, thenHoldForDuration: 0)
        // Once the pan has started, what is asserted is where the map and the transcript end up, so
        // a pan that snaps back fails.
        _ = eventually { (pin() ?? before) > before + 40 }
        guard let after = settle("the map and the transcript", { pin().map { [$0, title.frame.minY] } }) else { return }
        XCTAssertGreaterThan(after[0], before + 40, "the map pans")
        XCTAssertEqual(after[1], top, accuracy: 1)
        start.press(forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: 160, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertFalse(newThread.exists && newThread.isHittable)
    }

    /// The key bar over a terminal's keyboard scrolls sideways from a swipe that starts on an arrow.
    func testTheTerminalsKeyBarScrollsFromASwipeOnAnArrow() {
        app.swipeRight()
        guard let thread = row("Screenshot of the Landing Page") else { return XCTFail("no row") }
        thread.tap()
        app.buttons["Files and changes"].tap()
        guard let terminal = panelButton("Terminal") else { return XCTFail("no terminal") }
        terminal.tap()
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        let left = app.buttons["Left"]
        XCTAssertTrue(left.waitForExistence(timeout: 5))
        let start = left.frame.minX
        let from = left.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: -150, dy: 0)), withVelocity: .fast, thenHoldForDuration: 0.1)
        XCTAssertTrue(eventually { left.frame.minX < start - 50 }, "the key bar scrolls")
    }

    /// A code row scrolls sideways from anywhere in its box, its header too, which stays put.
    func testASwipeOnACodeRowsHeaderScrollsItsCodeSideways() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        let code = app.textViews.matching(NSPredicate(format: "value CONTAINS %@", "clientAddress(request)")).firstMatch
        let middle = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
        for _ in 0..<12 where !(code.exists && code.frame.minY > 250 && code.frame.minY < app.frame.height / 2) {
            let down = !code.exists || code.frame.minY < 250
            middle.press(forDuration: 0.05, thenDragTo: middle.withOffset(CGVector(dx: 0, dy: down ? 200 : -100)), withVelocity: .slow, thenHoldForDuration: 0)
        }
        guard code.exists else { return XCTFail("no code row") }
        _ = settled(code)
        guard let before = settle("the code before the swipe", { firstLine(of: code) }) else { return }
        let header = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.midX, dy: code.frame.minY - 12))
        header.press(forDuration: 0.05, thenDragTo: header.withOffset(CGVector(dx: -200, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0)
        // A screenshot that failed is no change. Once the code has started to move, what is asserted
        // is where it ends up, so a scroll that snaps back fails.
        _ = eventually { firstLine(of: code).map { $0 != before } ?? false }
        guard let after = settle("the code after the swipe", { firstLine(of: code) }) else { return }
        XCTAssertNotEqual(after, before, "the code scrolls")
        XCTAssertFalse(panelBack.exists)
    }

    /// A long command opens from its button, and a finger inside a long output scrolls the output, not the transcript.
    func testAnOpenedCommandShowsMoreAndItsOutputScrollsInItsBox() {
        openSidebar()
        newThread.tap()
        send("Try every tool")
        // A fold keeps what ran last in it as a hidden "Running …".
        let row = { (words: String) in
            self.app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@ AND NOT label BEGINSWITH 'Running'", words)).firstMatch
        }
        for words in ["Worked for", "Ran 5 commands", "cat > src/greeter.rs"] {
            XCTAssertTrue(shown(row(words)), words)
            row(words).tap()
        }
        let more = app.buttons["Show More"]
        XCTAssertTrue(shown(more))
        more.tap()
        XCTAssertTrue(shown(app.buttons["Show Less"]))
        app.buttons["Show Less"].tap()
        XCTAssertTrue(shown(more))
        row("cat > src/greeter.rs").tap()
        XCTAssertTrue(more.waitForNonExistence(timeout: 3))

        row("tail -60 greeter.log").tap()
        let log = app.textViews.matching(NSPredicate(format: "value CONTAINS %@", "greeted caller 59")).firstMatch
        XCTAssertTrue(log.waitForExistence(timeout: 5))
        let title = row("tail -60 greeter.log")
        let middle = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        middle.press(forDuration: 0.05, thenDragTo: middle.withOffset(CGVector(dx: 0, dy: -300)), withVelocity: .slow, thenHoldForDuration: 0.2)
        guard let before = settle("the output", { log.frame.minY }) else { return }
        let rowBefore = title.frame.minY
        let start = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.midX, dy: rowBefore + 200))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -120)), withVelocity: .slow, thenHoldForDuration: 0)
        guard let after = settle("the output after the swipe", { log.frame.minY }) else { return }
        XCTAssertLessThan(after, before - 60)
        XCTAssertEqual(title.frame.minY, rowBefore, accuracy: 1)
        deleteThread("Greet Loudly")
    }

    /// A picture of the first line of code an element shows.
    private func firstLine(of element: XCUIElement) -> Data? {
        guard let image = app.screenshot().image.cgImage else { return nil }
        let scale = CGFloat(image.width) / app.frame.width
        let line = CGRect(x: element.frame.minX, y: element.frame.minY, width: element.frame.width, height: 24)
        return image.cropping(to: line.applying(CGAffineTransform(scaleX: scale, y: scale))).flatMap { UIImage(cgImage: $0).pngData() }
    }

    /// Deletes the open thread from its title's menu.
    private func deleteThread(_ title: String) {
        let menu = app.buttons["Thread menu"]
        XCTAssertTrue(shown(menu))
        XCTAssertTrue(menu.label.contains(title) || app.staticTexts[title].exists, "\(title) isn't the open thread")
        menu.tap()
        for _ in 0..<2 {
            let delete = app.buttons["Delete"].firstMatch
            XCTAssertTrue(shown(delete))
            delete.tap()
        }
        XCTAssertTrue(app.staticTexts[title].waitForNonExistence(timeout: 5))
        // Its server only deletes it once the offer to undo it goes, before the next test stops the client.
        sleep(11)
    }

    /// Where the element's top is once the rows around it stop moving.
    private func settled(_ element: XCUIElement) -> CGFloat {
        var top = element.frame.minY
        for _ in 0..<10 {
            sleep(1)
            guard element.frame.minY != top else { break }
            top = element.frame.minY
        }
        return top
    }

    /// Types `text` into the field, which has the keyboard, in place of what an earlier test left in
    /// it, and again when the simulator lost a letter.
    private func type(_ text: String, into field: XCUIElement) {
        for _ in 0..<3 {
            if let left = field.value as? String, !left.isEmpty, left != field.placeholderValue {
                // The deletes only reach what is before the cursor, which goes to the end from a tap past it.
                field.coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.95)).tap()
                field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: left.count))
            }
            field.typeText(text)
            if eventually({ field.value as? String == text }) { return }
        }
        XCTFail("\(text) wasn't typed, but \(field.value ?? "nothing")")
    }

    /// Sends a message and waits for its reply, with the keyboard put away.
    private func send(_ message: String) {
        let text = app.textViews.firstMatch
        XCTAssertTrue(text.waitForExistence(timeout: 10))
        text.tap()
        type(message, into: text)
        app.buttons["Send"].tap()
        _ = app.buttons["Stop"].waitForExistence(timeout: 5)
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 30))
        text.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: -30)).tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 3))
        sleep(2)
    }

    /// The last of the elements that is on the screen, once one is.
    private func lastShown(_ query: XCUIElementQuery) -> XCUIElement? {
        for _ in 0..<30 {
            if let shown = query.allElementsBoundByIndex.last(where: { $0.isHittable }) { return shown }
            sleep(1)
        }
        return nil
    }

    /// A hold on a reply's word selects it, and the selection stays once the finger lifts.
    func testAHoldOnAReplySelectsAWordThatStaysOnceTheFingerLifts() {
        openSidebar()
        guard let thread = row("Add API Rate Limiting") else { return XCTFail("no row") }
        thread.tap()
        XCTAssertTrue(newThread.waitForNonExistence(timeout: 3) || !newThread.isHittable)
        let composer = app.textViews.firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        sleep(2)
        guard let reply = app.textViews.allElementsBoundByIndex.first(where: {
            $0.isHittable && $0.frame.height > 40 && $0.frame.maxY < composer.frame.minY - 40
        }) else { return XCTFail("no reply") }
        reply.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 40, dy: 10)).press(forDuration: 0.8)
        let copy = app.menuItems["Copy"]
        XCTAssertTrue(copy.waitForExistence(timeout: 3))
        sleep(1)
        XCTAssertTrue(copy.exists)
    }

    func testAHoldOnTheUsersMessageOffersCopyThenQuoteSideChatAndHighlight() {
        openSidebar()
        guard let thread = row("Screenshot of the Landing Page") else { return XCTFail("no row") }
        thread.tap()
        let message = app.textViews.containing(NSPredicate(format: "value BEGINSWITH 'Show the screenshot'")).firstMatch
        XCTAssertTrue(message.waitForExistence(timeout: 10))
        // Clear of the title's bar, under which it lies when the thread opens at its end.
        for _ in 0..<4 where message.frame.minY < app.frame.height * 0.15 { app.swipeDown() }
        sleep(2)
        message.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 40, dy: 10)).press(forDuration: 0.8)
        XCTAssertTrue(app.menuItems["Copy"].waitForExistence(timeout: 3))
        let shown = app.menuItems.allElementsBoundByIndex.filter(\.isHittable).sorted { $0.frame.minX < $1.frame.minX }
        XCTAssertEqual(shown.prefix(4).map(\.label), ["Copy", "Quote", "Side Chat", "Highlight"])
    }

    /// A tap on words the agent highlighted brings up their menu, whose Remove Highlight takes the
    /// highlight away, and a word held is highlighted again. In a thread of its own, deleted after.
    func testATapOnAHighlightOffersToRemoveItAndAHeldWordIsHighlighted() {
        addTeardownBlock { [self] in deleteThread("Deploy to Production") }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("Deploy it and highlight the version")
        let replies = app.textViews.containing(NSPredicate(format: "value BEGINSWITH 'All three services'"))
        guard let reply = lastShown(replies) else { return XCTFail("no reply") }
        settle("the reply") { reply.frame.minY }
        let words = reply.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 60, dy: 12))
        words.tap()
        pickOfWords("Remove Highlight")
        sleep(2)
        words.tap()
        sleep(1)
        XCTAssertFalse(app.menuItems["Copy"].exists)
        words.press(forDuration: 0.8)
        pickOfWords("Highlight")
        sleep(2)
        words.tap()
        XCTAssertTrue(app.menuItems["Remove Highlight"].waitForExistence(timeout: 3))
    }

    /// Taps what the menu of selected words offers, on the page of the menu that has it.
    private func pickOfWords(_ title: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(app.menuItems["Copy"].waitForExistence(timeout: 3), file: file, line: line)
        let item = app.menuItems[title]
        for _ in 0..<3 where !(item.exists && item.isHittable) { app.buttons["Forward"].firstMatch.tap() }
        pick(item, file: file, line: line)
    }

    /// With a word of a program selected, a drag on the program's text still scrolls the
    /// transcript, as on a reply's.
    func testADragOnAProgramsTextScrollsWithAWordOfItSelected() {
        addTeardownBlock { [self] in deleteThread("The Drone Photography Market") }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("show the ui drones")
        let caption = "Illustrative. Fixed costs cover insurance, gear, software and marketing; project costs cover editing and travel."
        guard let text = lastShown(app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", caption))) else {
            return XCTFail("no program")
        }
        text.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 30, dy: 10)).press(forDuration: 0.8)
        XCTAssertTrue(app.menuItems["Copy"].waitForExistence(timeout: 3))
        let top = settled(text)
        let start = text.coordinate(withNormalizedOffset: CGVector(dx: 0.7, dy: 0.5))
        start.press(forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: 0, dy: 160)), withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertGreaterThan(settled(text), top + 100)
    }

    /// A tap on a program's chart shows the tooltip of the column under it, beside the column, and a
    /// tap anywhere off the chart hides it. In a thread of its own, deleted after.
    func testATapOffAProgramsChartHidesItsTooltip() {
        addTeardownBlock { [self] in deleteThread("Drone Services Revenue") }
        // In the light the tooltip is as white as the chart under the point it is looked for at.
        let appearance = XCUIDevice.shared.appearance
        XCUIDevice.shared.appearance = .dark
        addTeardownBlock { XCUIDevice.shared.appearance = appearance }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("show the ui chart")
        let chart = app.images.matching(NSPredicate(format: "label BEGINSWITH %@", "bar chart")).firstMatch
        XCTAssertTrue(chart.waitForExistence(timeout: 10))
        for _ in 0..<4 where !chart.isHittable { app.swipeDown() }
        XCTAssertTrue(shown(chart))
        // Inside the tooltip of the last column, which lies left of it, where the chart is empty.
        let inTip = CGPoint(x: chart.frame.maxX - 97, y: chart.frame.minY + 65)
        let plain = pixel(at: inTip)
        XCTAssertFalse(plain.isEmpty, "no screenshot")
        chart.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)).tap()
        // A screenshot that failed is no change.
        XCTAssertTrue(eventually { let shown = pixel(at: inTip); return !shown.isEmpty && shown != plain }, "the tooltip shows")
        chart.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: -80)).tap()
        XCTAssertTrue(eventually { pixel(at: inTip) == plain }, "the tooltip is hidden")
    }

    /// The colour of the screen at a point of the app's, as red, green and blue.
    private func pixel(at point: CGPoint) -> [UInt8] {
        guard let image = app.screenshot().image.cgImage, let data = image.dataProvider?.data, let bytes = CFDataGetBytePtr(data) else { return [] }
        let scale = CGFloat(image.width) / app.frame.width
        let offset = Int(point.y * scale) * image.bytesPerRow + Int(point.x * scale) * image.bitsPerPixel / 8
        return (0..<3).map { bytes[offset + $0] }
    }

    /// A hold on Send while the agent works sends the message the other way: queued, as the settings steer.
    /// Edit takes it back into the composer, with the keyboard.
    func testAHoldOnSendWhileTheAgentWorksQueuesTheMessageAndEditTakesItBack() {
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        let composer = app.textViews.firstMatch
        XCTAssertTrue(shown(composer))
        composer.tap()
        type("look over greet.py slowly", into: composer)
        app.buttons["Send"].tap()
        addTeardownBlock { [self] in deleteThread("Look Over greet.py") }
        XCTAssertTrue(app.buttons["Stop"].waitForExistence(timeout: 5))
        type("then the README", into: composer)
        app.buttons["Send"].press(forDuration: 1.2)
        let queue = app.buttons["Queue"]
        XCTAssertTrue(shown(queue))
        queue.tap()
        XCTAssertTrue(app.staticTexts["Queued"].waitForExistence(timeout: 5))
        composer.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: -30)).tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 3))
        app.buttons["Edit"].tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
        app.typeText(" too")
        XCTAssertTrue(eventually { composer.value as? String == "then the README too" }, "the message is edited at its end")
        app.buttons["Stop"].tap()
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 10))
    }

    func testATapOnTheGoalOpensAllOfItAndClearStopsTheAgent() {
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        let composer = app.textViews.firstMatch
        XCTAssertTrue(shown(composer))
        composer.tap()
        composer.typeText("$goal ")
        XCTAssertTrue(eventually { composer.value as? String == "\u{FFFC} " }, "the skill is a chip")
        composer.typeText("look over greet.py slowly until I stop you")
        app.buttons["Send"].tap()
        addTeardownBlock { [self] in deleteThread("Look Over greet.py") }
        XCTAssertTrue(app.buttons["Stop"].waitForExistence(timeout: 5))
        composer.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: -30)).tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 3))
        let goal = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Pursuing goal'")).firstMatch
        XCTAssertTrue(goal.waitForExistence(timeout: 10))
        let reason = app.textViews.matching(NSPredicate(format: "value CONTAINS 'test_greet still fails'")).firstMatch
        XCTAssertTrue(eventually(timeout: 10) { goal.label.contains("test_greet still fails") })
        XCTAssertFalse(reason.exists)
        goal.tap()
        XCTAssertTrue(shown(reason))
        app.buttons["Clear"].tap()
        let question = app.alerts["Clear the Goal?"]
        XCTAssertTrue(shown(question))
        question.buttons["Cancel"].tap()
        XCTAssertTrue(question.waitForNonExistence(timeout: 5))
        XCTAssertTrue(goal.exists)
        app.buttons["Clear"].tap()
        XCTAssertTrue(shown(question))
        question.buttons["Clear"].tap()
        XCTAssertTrue(goal.waitForNonExistence(timeout: 10))
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 10))
    }

    /// The key bar over the screen's keyboard holds a modifier for the next key, then lets it go.
    func testTheScreensKeyBarHoldsAModifierForTheNextKey() {
        openBlankPanel()
        guard let screen = panelButton("Screen") else { return XCTFail("no screen tab") }
        screen.tap()
        guard let keyboard = panelButton("Keyboard") else { return XCTFail("no keyboard button") }
        keyboard.tap()
        let command = app.buttons["Cmd"]
        XCTAssertTrue(command.waitForExistence(timeout: 5))
        command.tap()
        XCTAssertTrue(eventually { command.isSelected }, "cmd holds")
        app.keyboards.keys["c"].tap()
        XCTAssertTrue(eventually { !command.isSelected }, "cmd lets go after the key")
    }

    /// On its side with the island on the left, the panel reaches the right edge, and the screen's
    /// buttons there still take taps, again after the full screen is left.
    func testTheScreenGoesFullScreenAgainAfterLeavingItOnItsSide() {
        openBlankPanel()
        guard let screen = panelButton("Screen") else { return XCTFail("no screen tab") }
        screen.tap()
        XCUIDevice.shared.orientation = .landscapeLeft
        addTeardownBlock { XCUIDevice.shared.orientation = .portrait }
        for time in 1...2 {
            guard let enter = panelButton("Full screen") else { return XCTFail("no full screen button") }
            enter.tap()
            let exit = app.buttons["Exit full screen"]
            XCTAssertTrue(shown(exit), "full screen \(time)")
            exit.tap()
            XCTAssertTrue(exit.waitForNonExistence(timeout: 3))
        }
    }

    /// A keyboard put away in the full screen on its side leaves the picture in the middle of the tab
    /// once the phone is upright again.
    func testTheScreenStaysInTheMiddleAfterItsKeyboardWasUsedOnItsSide() {
        openBlankPanel()
        guard let screen = panelButton("Screen") else { return XCTFail("no screen tab") }
        screen.tap()
        // Near the bottom of the fitted picture, and under it.
        let inside = CGPoint(x: app.frame.midX, y: app.frame.height * 0.67)
        let under = CGPoint(x: app.frame.midX, y: app.frame.height * 0.85)
        let centred = { [self] in
            let (picture, background) = (pixel(at: inside), pixel(at: under))
            return !picture.isEmpty && picture != background
        }
        XCTAssertTrue(eventually(timeout: 10, centred), "the picture shows")
        guard let enter = panelButton("Full screen") else { return XCTFail("no full screen button") }
        enter.tap()
        let exit = app.buttons["Exit full screen"]
        XCTAssertTrue(shown(app.buttons["Exit Full Screen"]))
        addTeardownBlock { XCUIDevice.shared.orientation = .portrait }
        XCUIDevice.shared.orientation = .landscapeLeft
        XCTAssertTrue(shown(exit))
        let keyboard = app.keyboards.firstMatch
        guard let keys = panelButton("Keyboard") else { return XCTFail("no keyboard button") }
        keys.tap()
        XCTAssertTrue(keyboard.waitForExistence(timeout: 3))
        keys.tap()
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 3))
        exit.tap()
        XCTAssertTrue(exit.waitForNonExistence(timeout: 3))
        XCUIDevice.shared.orientation = .portrait
        XCTAssertTrue(eventually(timeout: 5) { app.frame.height > app.frame.width })
        XCTAssertTrue(eventually(timeout: 5, centred), "the picture is in the middle")
    }

    func testATapBesideTheComposersTextBringsTheKeyboard() {
        let text = app.textViews.firstMatch
        XCTAssertTrue(text.waitForExistence(timeout: 10))
        text.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: -5)).tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
    }

    /// A tap on a file's chip in a reply shows the file in the panel, and a hold selects it as the
    /// words around it. A swipe across the reply after still shows the sidebar.
    func testAFilesChipOpensFromATapAndAHoldSelectsItAndTheSidebarStillSwipesIn() {
        addTeardownBlock { [self] in deleteThread("Split Out the Greeting") }
        app.buttons["Threads"].tap()
        XCTAssertTrue(shown(newThread))
        newThread.tap()
        send("point at the files")
        guard let chip = lastShown(app.links.matching(NSPredicate(format: "label CONTAINS %@", "greeting.py"))) else {
            return XCTFail("no chip")
        }
        let back = panelBack
        chip.tap()
        XCTAssertTrue(shown(back))
        back.tap()
        XCTAssertTrue(back.waitForNonExistence(timeout: 3))
        chip.press(forDuration: 1.2)
        let copy = app.menuItems["Copy"]
        XCTAssertTrue(copy.waitForExistence(timeout: 3))
        XCTAssertFalse(back.exists)
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.6)).tap()
        XCTAssertTrue(copy.waitForNonExistence(timeout: 3))
        let start = chip.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 250, dy: 0)), withVelocity: .fast, thenHoldForDuration: 0)
        XCTAssertTrue(shown(newThread))
        app.swipeLeft()
        XCTAssertTrue(newThread.waitForNonExistence(timeout: 3) || !newThread.isHittable)
    }
}
