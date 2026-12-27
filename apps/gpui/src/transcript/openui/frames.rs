//! Where each node of a program was laid out, for the test that compares the clients: a node's box
//! is wrapped in [`Framed`], which takes no room of its own and notes the box's bounds while a dump
//! is being recorded.

use std::cell::RefCell;

use gpui_kit::*;

/// Each node's id and bounds, in the order they were laid out.
type Frames = Vec<(String, Bounds<Pixels>)>;

thread_local! {
    static RECORDED: RefCell<Option<Frames>> = const { RefCell::new(None) };
}

/// Notes the bounds in the window of every node drawn from now, until [`recorded`] is asked.
pub fn record() {
    RECORDED.with_borrow_mut(|recorded| *recorded = Some(Vec::new()));
}

/// What was drawn since [`record`], each node by its id in the order it was laid out.
pub fn recorded() -> Vec<(String, Bounds<Pixels>)> {
    RECORDED.with_borrow_mut(|recorded| recorded.take()).unwrap_or_default()
}

pub struct Framed {
    id: String,
    child: AnyElement,
}

impl Framed {
    pub fn new(id: &str, child: impl IntoElement) -> Self {
        Self { id: id.to_string(), child: child.into_any_element() }
    }
}

impl IntoElement for Framed {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Framed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        RECORDED.with_borrow_mut(|recorded| {
            if let Some(recorded) = recorded {
                recorded.push((self.id.clone(), bounds));
            }
        });
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// How wide the window is that the trees are drawn in, as the Apple clients' frames have it.
#[cfg(test)]
const WINDOW_WIDTH: f32 = 1200.;

/// The tree drawn `width` wide in a headless window of `cx` `height` tall, dark on the transcript's
/// background, as the transcript draws it, once what it laid out off the main thread has arrived.
#[cfg(test)]
fn drawn(
    cx: &mut HeadlessAppContext,
    tree: motile_core::render::openui::tree::UiNode,
    width: f32,
    height: f32,
) -> AnyWindowHandle {
    use std::rc::Rc;

    struct Drawn {
        tree: motile_core::render::openui::tree::UiNode,
        width: f32,
    }

    impl Render for Drawn {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let ui_cx = super::UiCx {
                row: "dump".into(),
                key: 0,
                column: self.width,
                width: self.width,
                window_height: 800.,
                text_size: crate::theme::PROSE_SIZE,
                surface: crate::theme::Surface::Background,
                streaming: false,
                ground: None,
                in_control: false,
                measured: Rc::default(),
                sink: Rc::new(|_, _, _| {}),
                store: None,
                transcript: None,
            };
            let c = crate::theme::colors(cx);
            div()
                .w(px(self.width))
                .bg(c.background)
                .text_color(c.foreground)
                .font_family(crate::theme::UI_FONT)
                .child(super::root(&self.tree, &ui_cx, window, cx))
        }
    }

    let window = cx
        .open_window(size(px(WINDOW_WIDTH.max(width)), px(height)), |window, cx| {
            crate::theme::apply(true, window, cx);
            cx.new(|_| Drawn { tree, width })
        })
        .expect("a window");
    draw(cx, window.into());
    cx.run_until_parked();
    window.into()
}

#[cfg(test)]
fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .expect("a frame");
}

/// Closes the window, so that what it drew, a map's animation above all, no longer runs.
#[cfg(test)]
fn close(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, _| window.remove_window()).expect("a window");
    cx.run_until_parked();
}

/// Every node's frame `[x, y, width, height]` in points from the root's top left corner, by its
/// id, for the tree laid out `width` wide: `{"children/0": [0, 0, 720, 24], …}`. It draws the
/// tree in a headless window of `cx`, as the transcript draws it; a node drawn twice (a carousel's
/// copy, a popover's panel) keeps its first frame.
#[cfg(test)]
pub fn frame_dump(
    cx: &mut HeadlessAppContext,
    tree: motile_core::render::openui::tree::UiNode,
    width: f32,
) -> serde_json::Value {
    let window = drawn(cx, tree, width, 4000.);
    record();
    draw(cx, window);
    let recorded = recorded();
    close(cx, window);
    let origin = recorded.iter().find(|(id, _)| id.is_empty()).map_or(Point::default(), |(_, bounds)| bounds.origin);
    let mut frames = serde_json::Map::new();
    for (id, bounds) in recorded {
        if frames.contains_key(&id) {
            continue;
        }
        let at = bounds.origin - origin;
        let frame = [at.x, at.y, bounds.size.width, bounds.size.height].map(f32::from);
        frames.insert(id, serde_json::json!(frame));
    }
    serde_json::Value::Object(frames)
}

/// A picture of the tree drawn `width` wide and as tall as it lays out, for a `cx` with a renderer.
#[cfg(test)]
pub fn picture(
    cx: &mut HeadlessAppContext,
    tree: motile_core::render::openui::tree::UiNode,
    width: f32,
) -> image::RgbaImage {
    let height = frame_dump(cx, tree.clone(), width)[""][3].as_f64().unwrap_or(1.).max(1.).ceil() as f32;
    let window = drawn(cx, tree, width, height);
    draw(cx, window);
    let shot = cx.capture_screenshot(window).expect("a picture");
    close(cx, window);
    let shown = (shot.width() as f32 * width / WINDOW_WIDTH.max(width)).round() as u32;
    image::imageops::crop_imm(&shot, 0, 0, shown, shot.height()).to_image()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use motile_core::render::openui::tree::UiNode;
    use serde_json::{Value, json};

    use super::*;

    fn headless() -> Option<HeadlessAppContext> {
        let text = crate::transcript::canvas::tests::platform_text()?;
        let mut cx = HeadlessAppContext::new(text);
        let fonts = crate::assets::FONTS.iter().map(|bytes| std::borrow::Cow::Borrowed(*bytes)).collect();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.text_system().add_fonts(fonts)
        })
        .expect("the fonts");
        crate::fonts::load();
        Some(cx)
    }

    fn golden(name: &str) -> UiNode {
        let path = format!("{}/../../crates/core/fixtures/openui/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn goldens() -> Vec<String> {
        let goldens = format!("{}/../../crates/core/fixtures/openui", env!("CARGO_MANIFEST_DIR"));
        let mut names: Vec<String> = std::fs::read_dir(goldens)
            .unwrap()
            .filter_map(|entry| entry.ok()?.path().file_stem()?.to_str().map(str::to_string))
            .collect();
        names.sort();
        names
    }

    fn frame(frames: &Value, id: &str) -> [f32; 4] {
        let frame = frames[id].as_array().unwrap_or_else(|| panic!("no frame for {id:?}"));
        [0, 1, 2, 3].map(|index| frame[index].as_f64().unwrap() as f32)
    }

    #[test]
    fn every_node_lies_in_the_root_at_the_width_given() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        for name in ["text", "layout", "lists", "answer"] {
            for width in [390., 720.] {
                let frames = frame_dump(&mut cx, golden(name), width);
                let [x, y, root_width, height] = frame(&frames, "");
                assert_eq!((x, y, root_width), (0., 0., width), "{name} at {width}");
                assert!(height > 0.);
                for (id, _) in frames.as_object().unwrap() {
                    let [x, _, node_width, _] = frame(&frames, id);
                    assert!(x >= -0.5 && x + node_width <= width + 0.5, "{name}: {id} at {width} is outside the root");
                }
            }
        }
    }

    /// Lays out every golden tree at both widths, and writes each dump to build/frames/gpui as
    /// `<name>-<width>.json` for `scripts/compare-frames.sh`.
    #[test]
    fn every_golden_tree_lays_out() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        let out = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/frames/gpui");
        std::fs::create_dir_all(&out).unwrap();
        for name in goldens() {
            for width in [390., 720.] {
                let frames = frame_dump(&mut cx, golden(&name), width);
                assert!(frame(&frames, "")[3] > 0., "{name} at {width} has no height");
                std::fs::write(out.join(format!("{name}-{width}.json")), frames.to_string()).unwrap();
            }
        }
    }

    /// Every golden tree drawn dark at both widths, as build/programs/gpui/<name>-<width>.png for
    /// `scripts/compare-frames.sh`, where GPUI has a headless renderer. Drawn on several threads,
    /// each with a renderer of its own, as Linux's renderer is software and draws a tree on one core.
    #[test]
    fn every_golden_tree_is_pictured() {
        if crate::transcript::canvas::tests::platform_text().is_none() {
            return;
        }
        if !matches!(gpui_kit::platform::current_headless_renderer(), Ok(Some(_))) {
            eprintln!("skipped: GPUI has no headless renderer here");
            return;
        }
        crate::fonts::load();
        let out = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/programs/gpui");
        std::fs::create_dir_all(&out).unwrap();
        let names = goldens();
        let threads = std::thread::available_parallelism().map_or(1, usize::from).min(4);
        std::thread::scope(|scope| {
            for first in 0..threads {
                let (names, out) = (&names, &out);
                scope.spawn(move || {
                    let text = crate::transcript::canvas::tests::platform_text().expect("a text system");
                    let mut cx = HeadlessAppContext::with_platform(
                        text,
                        std::sync::Arc::new(crate::assets::Assets),
                        gpui_kit::platform::current_headless_renderer,
                    );
                    let fonts = crate::assets::FONTS.iter().map(|bytes| std::borrow::Cow::Borrowed(*bytes)).collect();
                    cx.update(|cx| {
                        gpui_kit::init(cx);
                        cx.text_system().add_fonts(fonts)
                    })
                    .expect("the fonts");
                    for name in names.iter().skip(first).step_by(threads) {
                        for width in [390., 720.] {
                            picture(&mut cx, golden(name), width)
                                .save(out.join(format!("{name}-{width}.png")))
                                .unwrap();
                        }
                    }
                });
            }
        });
    }

    #[test]
    fn a_canvas_is_measured_once_core_laid_it_out() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        let [_, _, _, height] = frame(&frame_dump(&mut cx, golden("bicycle"), 720.), "children/6/children/1");
        assert!(height > 100., "the drawing is {height} tall");
    }

    #[test]
    fn a_map_is_as_tall_as_its_node_asks_in_a_wide_window() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        for width in [390., 720.] {
            let [_, _, map_width, map_height] = frame(&frame_dump(&mut cx, golden("map"), width), "children/2");
            assert_eq!((map_width, map_height), (width, 400.));
        }
    }

    #[test]
    fn a_cards_content_is_inset_by_its_padding_at_any_width() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        for width in [720., 390.] {
            let frames = frame_dump(&mut cx, golden("text"), width);
            let [x, y, content, _] = frame(&frames, "children/0");
            assert_eq!((x, y, content), (16., 16., width - 32.));
        }
    }

    fn node(id: &str, component: &str, mut props: Value) -> Value {
        props["id"] = id.into();
        props["component"] = component.into();
        props
    }

    fn text(id: &str, text: &str) -> Value {
        let text = json!({"text": text, "runs": [], "links": []});
        node(
            id,
            "Text",
            json!({"text": text, "inlines": [], "style": "body", "color": "foreground", "weight": "regular", "italic": false,
                "strike": false, "digits": false, "max_lines": null}),
        )
    }

    fn table(id: &str) -> Value {
        let row = |row: usize, first: &str, second: &str| {
            json!([{"kind": "node", "node": text(&format!("{id}/{row}/0"), first)},
                {"kind": "node", "node": text(&format!("{id}/{row}/1"), second)}])
        };
        let columns = json!([{"title": "Plan", "numeric": false}, {"title": "For", "numeric": false}]);
        let rows = json!([row(0, "Starter", "Trying it out"), row(1, "Team", "Working together on it every day")]);
        node(id, "Table", json!({"columns": columns, "rows": rows, "radius": {"kind": "lg", "points": 12.}}))
    }

    fn svg(id: &str, width: &str) -> Value {
        let props = json!({"children": [], "viewBox": "0 0 100 40", "width": width});
        node(id, "Svg", json!({"canvas": {"kind": "Svg", "props": props}}))
    }

    fn carousel(id: &str) -> Value {
        let items: Vec<Value> = (0..3).map(|index| text(&format!("{id}/{index}"), "An item")).collect();
        node(id, "Carousel", json!({"children": items, "item_width": 200., "gap": 12., "fill": [false, false, false]}))
    }

    fn code(id: &str) -> Value {
        let radius = json!({"kind": "lg", "points": 12.});
        node(id, "Code", json!({"language": "sh", "code": "cargo build --release", "spans": null, "radius": radius}))
    }

    /// The child in a Box with these props.
    fn boxed(id: &str, child: Value, props: Value) -> Value {
        let mut own = json!({"children": [child], "direction": "col", "gap": 0., "spacing": [0.], "sizing": [], "padding": 0.,
            "background": null, "inner_surface": false, "radius": null, "border": false, "width": null, "height": null,
            "flex": null, "align": "stretch", "justify": "start", "wrap": false});
        own.as_object_mut().unwrap().extend(props.as_object().unwrap().clone());
        node(id, "Box", own)
    }

    /// The child in a Box with `flex`.
    fn flex(id: &str, flex: f32, child: Value) -> Value {
        boxed(id, child, json!({"flex": flex}))
    }

    fn row(children: Vec<Value>) -> UiNode {
        let sizing: Vec<Value> = children
            .iter()
            .map(|child| match (child["component"].as_str(), child["flex"].as_f64(), &child["width"]) {
                (_, Some(flex), _) => json!({"basis": "zero", "length": null, "grow": flex, "shrink": false}),
                (_, _, width @ Value::Object(_)) => {
                    json!({"basis": "length", "length": width, "grow": 0., "shrink": true})
                }
                (Some("Card"), ..) => json!({"basis": "row", "length": null, "grow": 0., "shrink": true}),
                _ => json!({"basis": "content", "length": null, "grow": 0., "shrink": true}),
            })
            .collect();
        let props = json!({"children": children, "gap": 0., "align": "start", "justify": "start", "wrap": false, "sizing": sizing});
        serde_json::from_value(node("", "Row", props)).unwrap()
    }

    /// Boxes with `flex` start at nothing in the row that holds them, but it is as wide as what they hold.
    #[test]
    fn a_row_of_flex_boxes_is_as_wide_as_what_they_hold_together() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        let words = |id: &str| [text(&format!("{id}/one"), "Some words here"), text(&format!("{id}/two"), "Two")];
        let frames = frame_dump(&mut cx, row(words("alone").to_vec()), 2000.);
        let own = frame(&frames, "alone/one")[2] + frame(&frames, "alone/two")[2] + 40.;
        let held = || {
            let [one, two] = words("held");
            let boxed = |id: &str, child: Value| boxed(id, child, json!({"flex": 1., "padding": 10.}));
            let mut held = serde_json::to_value(row(vec![boxed("a", one), boxed("b", two)])).unwrap();
            held["id"] = "held".into();
            held
        };
        let column = |child: Value, align: &str| {
            serde_json::from_value(node("", "Col", json!({"children": [child], "align": align, "spacing": [0.]})))
                .unwrap()
        };
        let mut around = serde_json::to_value(row(vec![held(), text("after", "After")])).unwrap();
        around["id"] = "around".into();
        let form = node("form", "Form", json!({"children": [held()], "spacing": [0.]}));
        let places = [
            ("a row", column(around, "stretch")),
            ("a centred column", column(held(), "center")),
            ("a form in a centred column", column(form, "center")),
        ];
        for (name, tree) in places {
            let frames = frame_dump(&mut cx, tree, 390.);
            assert!((frame(&frames, "held")[2] - own).abs() <= 1., "{} of {own} in {name}", frame(&frames, "held")[2]);
            assert_eq!(frame(&frames, "a")[2], frame(&frames, "b")[2], "in {name}");
        }
    }

    /// A centred row is narrower than its column, and so is the share a table in it is drawn for.
    #[test]
    fn a_table_in_a_centred_row_of_flex_boxes_is_as_wide_as_its_box() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        let held = serde_json::to_value(row(vec![flex("a", 1., table("table")), flex("b", 1., text("b/0", "Two"))]));
        let column = node("", "Col", json!({"children": [held.unwrap()], "align": "center", "spacing": [0.]}));
        let frames = frame_dump(&mut cx, serde_json::from_value(column).unwrap(), 390.);
        let [last, held] = ["table/0/1", "a"].map(|id| frame(&frames, id)).map(|frame| frame[0] + frame[2]);
        assert!(held < 390. / 2. + 1. && (last - held).abs() <= 1., "the table ends at {last}, its box at {held}");
    }

    /// The row gave the box its share, or its `flex` did: what it holds is as wide as the box, not a share of it again.
    #[test]
    fn a_box_with_a_width_in_a_row_lays_out_what_it_holds_as_wide_as_itself() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        let half = json!({"unit": "fraction", "value": 0.5});
        for (props, width) in [(json!({"width": half}), 195.), (json!({"width": half, "flex": 1.}), 390.)] {
            let cells = json!([text("held/0", "One"), text("held/1", "Two")]);
            let held =
                node("held", "Grid", json!({"children": cells, "columns": 2, "min_child_width": null, "gap": 0.}));
            let frames = frame_dump(&mut cx, row(vec![boxed("box", held, props)]), 390.);
            let [box_width, first, second] = ["box", "held/0", "held/1"].map(|id| frame(&frames, id)[2]);
            assert_eq!((box_width, first, second), (width, width / 2., width / 2.));
        }
    }

    /// The drawing has the row measure its children, which must find the box as wide as it is drawn.
    #[test]
    fn a_box_with_a_share_of_the_columns_width_keeps_it_over_a_drawing() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        let half = boxed("half", text("half/0", "Half"), json!({"width": {"unit": "column", "value": 0.5}}));
        let held = node(
            "held",
            "Col",
            json!({"children": [half, svg("drawing", "40")], "align": "stretch", "spacing": [0., 0.]}),
        );
        let frames = frame_dump(&mut cx, row(vec![held, text("beside", "Beside")]), 390.);
        assert_eq!((frame(&frames, "held")[2], frame(&frames, "half")[2]), (195., 195.));
    }

    #[test]
    fn a_drawing_with_a_share_of_the_rows_width_takes_it_once() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        for width in ["50%", "50vw"] {
            let frames = frame_dump(&mut cx, row(vec![svg("drawing", width), text("beside", "Beside")]), 390.);
            let [_, _, drawn, height] = frame(&frames, "drawing");
            assert_eq!((drawn, height), (195., 78.), "{width}");
        }
    }

    #[test]
    fn boxes_with_flex_share_a_row_by_weight_whatever_they_hold() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        for held in [table("b/held"), carousel("b/held")] {
            let tree = row(vec![flex("a", 1., text("a/text", "Hi")), flex("b", 2., held)]);
            let frames = frame_dump(&mut cx, tree, 390.);
            let [[_, _, first, _], [x, _, second, _]] = [frame(&frames, "a"), frame(&frames, "b")];
            assert_eq!((first, x, second), (130., 130., 260.));
            assert_eq!(frame(&frames, "b/held")[2], 260.);
        }
    }

    #[test]
    fn a_wide_component_in_a_row_takes_its_widest_line_and_shrinks_as_its_neighbour_does() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        for held in [table("held"), carousel("held"), code("held")] {
            let children = || vec![text("text", "A few words"), held.clone()];
            let frames = frame_dump(&mut cx, row(children()), 2000.);
            let [own_text, own] = ["text", "held"].map(|id| frame(&frames, id)[2]);
            assert!(own < 1000., "it has a width of its own, not {own}");
            let room = ((own_text + own) * 0.75).round();
            let frames = frame_dump(&mut cx, row(children()), room);
            let [shrunk_text, shrunk] = ["text", "held"].map(|id| frame(&frames, id)[2]);
            assert!((shrunk_text - own_text * 0.75).abs() < 1., "the text is {shrunk_text} of {own_text}");
            assert!((shrunk - own * 0.75).abs() < 1., "it is {shrunk} of {own}");
        }
    }

    #[test]
    fn a_table_in_a_card_of_a_row_is_laid_out_for_the_card() {
        let Some(mut cx) = headless() else {
            eprintln!("skipped: GPUI has no text system here");
            return;
        };
        let card = |id: &str, child: Value| {
            let radius = json!({"kind": "lg", "points": 12.});
            node(
                id,
                "Card",
                json!({"children": [child], "soft": false, "nested": false, "padding": null, "spacing": [0.], "radius": radius}),
            )
        };
        let tree = row(vec![card("a", text("a/text", "Hi")), card("b", table("b/held"))]);
        let frames = frame_dump(&mut cx, tree, 390.);
        let [x, _, width, _] = frame(&frames, "b/held");
        let [cell_x, _, cell_width, _] = frame(&frames, "b/held/1/1");
        assert_eq!((x, width), (211., 163.));
        assert!(cell_x + cell_width <= x + width, "the cell ends at {} of {}", cell_x + cell_width, x + width);
    }
}
