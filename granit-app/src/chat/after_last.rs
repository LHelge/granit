//! The working status right below the last entry of the transcript.
//!
//! The transcript is one GPUI Kit `TextView` over a Markdown document,
//! drawn as a virtualized `gpui::list` with one row per top-level block.
//! The Kit has no way to add a row of our own after its blocks, and a block
//! in the document itself would have to be taken out again whenever the
//! status hides (text arrives, the reply ends): that is a full replacement
//! of the view's text, which parses the whole conversation again, clears
//! the selection and resets the list (to the top when it is not following
//! the bottom). So the status is not part of the document: it keeps its own
//! slot under the transcript, between it and the cards and the composer,
//! and [`AfterLast`] draws it moved up to the last entry when the
//! conversation is shorter than the panel.
//!
//! - A conversation longer than the panel: the list follows the bottom
//!   (`ListState`'s follow-tail mode, which the slot does not touch: the
//!   list only gets shorter by the slot's height and stays at its end), so
//!   its last entry ends right above the slot, and the status shows there.
//!   Scrolled back, the status stays in its slot, above the composer, like a
//!   terminal agent's spinner.
//! - A shorter one: the slot is still reserved at the bottom (the list's
//!   empty space above it is the room the status moves into), and the status
//!   is drawn [`GAP`] below the last entry instead.
//!
//! The move happens in GPUI's prepaint phase, after the transcript's list
//! has laid out its rows for this frame (the panel prepaints its children in
//! order, and the transcript comes first), so the status follows the list
//! in the same frame, without a frame's lag.

use gpui::{
    point, px, AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, ListState, Pixels, Window,
};

/// The space between the last entry and the status.
pub const GAP: Pixels = px(4.);

/// `child`, laid out in its own place in the flow and drawn moved up to
/// [`GAP`] below the last row of `list` when that row ends higher up.
pub struct AfterLast {
    list: ListState,
    child: AnyElement,
}

impl AfterLast {
    /// `child` drawn after the last row of `list` (the transcript view's
    /// `TextViewState::list_state`).
    pub fn new(list: ListState, child: impl IntoElement) -> Self {
        Self {
            list,
            child: child.into_any_element(),
        }
    }

    /// How far up from `slot_top` the child is drawn: to [`GAP`] below the
    /// list's last row (its top when it has none yet), never down.
    fn lift(&self, slot_top: Pixels) -> Pixels {
        let viewport = self.list.viewport_bounds();
        // A list that was never laid out has no position to go by.
        if viewport.size.height <= px(0.) {
            return px(0.);
        }
        let content_bottom = match self.list.item_count().checked_sub(1) {
            // `None` while the last row is not laid out: the user scrolled
            // back a long conversation, and the status stays in its slot.
            Some(last) => match self.list.bounds_for_item(last) {
                Some(row) => row.bottom(),
                None => return px(0.),
            },
            None => viewport.top(),
        };
        (slot_top - (content_bottom + GAP)).max(px(0.))
    }
}

impl IntoElement for AfterLast {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for AfterLast {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    /// The child's own layout: the slot keeps its size in the flow.
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    /// Prepaint the child moved up by [`Self::lift`]: GPUI places an
    /// element, its hitboxes included, at its layout bounds plus the
    /// window's element offset, and paints it where prepaint put it.
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let lift = self.lift(bounds.top());
        window.with_element_offset(point(px(0.), -lift), |window| {
            self.child.prepaint(window, cx)
        });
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
