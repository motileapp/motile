//! An area with the composer over its bottom: the composer is laid out first, so that what lies
//! behind it (the transcript) and what floats over it are built in the same frame with the room it
//! takes, and never with the room of the frame before.

use gpui_kit::prelude::*;
use gpui_kit::*;

/// Builds a layer of the area, filling it, from the size of the composer's room.
type Layer = Box<dyn FnOnce(Size<Pixels>, &mut Window, &mut App) -> AnyElement>;

pub struct ComposerRoom {
    composer: AnyElement,
    behind: Option<Layer>,
    over: Option<Layer>,
}

impl ComposerRoom {
    /// `composer` is the composer in its room, placed at the area's bottom.
    pub fn new(
        composer: impl IntoElement,
        behind: impl FnOnce(Size<Pixels>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self { composer: composer.into_any_element(), behind: Some(Box::new(behind)), over: None }
    }

    pub fn over(mut self, over: impl FnOnce(Size<Pixels>, &mut Window, &mut App) -> AnyElement + 'static) -> Self {
        self.over = Some(Box::new(over));
        self
    }
}

impl IntoElement for ComposerRoom {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ComposerRoom {
    type RequestLayoutState = LayoutId;
    type PrepaintState = [Option<AnyElement>; 2];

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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let composer = self.composer.request_layout(window, cx);
        let style = Style { size: Size::full(), ..Style::default() };
        (window.request_layout(style, [composer], cx), composer)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        composer: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let room = window.layout_bounds(*composer).size;
        let layer = |layer: Option<Layer>, window: &mut Window, cx: &mut App| {
            let mut element = layer?(room, window, cx);
            element.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            Some(element)
        };
        let behind = layer(self.behind.take(), window, cx);
        self.composer.prepaint(window, cx);
        [behind, layer(self.over.take(), window, cx)]
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        [behind, over]: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(behind) = behind {
            behind.paint(window, cx);
        }
        self.composer.paint(window, cx);
        if let Some(over) = over {
            over.paint(window, cx);
        }
    }
}
