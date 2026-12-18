//! The Graph tab: a pannable, zoomable flow diagram of the plan. Recipes are
//! boxed into subfactories, anything can be dragged to a new place, and
//! clicking a node or a subfactory's title shows its stats.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use planner_core::graph::{
    ARROW_LENGTH, DetailRow, Details, GROUP_HEADER, Graph, Layout, Link, NodeKind, Rect,
};

use crate::app::PlannerApp;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 2.0;
const ZOOM_STEP: f32 = 1.2;
/// Pointer travel (in pixels) below which a press counts as a click, not a drag.
const CLICK_SLOP: f32 = 4.0;
const DETAILS_WIDTH: f32 = 360.0;

const BACKGROUND: u32 = 0x2b3a4a;
const EDGE: u32 = 0x8496aa;
const EDGE_HOT: u32 = 0xffc857;
const SELECTED: u32 = 0x7cc4ff;
const LABEL: u32 = 0xe8eef4;
const LABEL_MUTED: u32 = 0xb4c2d0;
const GROUP_FILL: u32 = 0x3a4e64;
const GROUP_BORDER: u32 = 0x5d7590;

fn node_color(kind: NodeKind) -> u32 {
    match kind {
        NodeKind::Resource => 0x4d5d6e,
        NodeKind::Input => 0x3f6f96,
        NodeKind::Recipe => 0xc4560f,
        NodeKind::Product => 0x3f8f3f,
        NodeKind::Byproduct => 0x7d6c2e,
        NodeKind::Sink => 0x7a4fa0,
        NodeKind::Power => 0xb3870d,
    }
}

const LEGEND: [NodeKind; 7] = [
    NodeKind::Resource,
    NodeKind::Input,
    NodeKind::Recipe,
    NodeKind::Product,
    NodeKind::Byproduct,
    NodeKind::Sink,
    NodeKind::Power,
];

enum Drag {
    /// Panning the view by dragging the background.
    Pan {
        start: Point<Pixels>,
        offset: Point<Pixels>,
    },
    /// Moving a node or a whole subfactory.
    Move {
        target: Link,
        last: Point<Pixels>,
        travelled: f32,
    },
}

/// View state for the Graph tab.
pub struct GraphState {
    pub zoom: f32,
    pub scroll: ScrollHandle,
    details_scroll: ScrollHandle,
    drag: Option<Drag>,
    hover: Option<usize>,
    /// Fit the plan to the view when it is next shown.
    fit_pending: bool,
    /// Show subfactories.
    pub grouped: bool,
    selected: Option<Link>,
    /// Layouts of the plan on show, flat and grouped, each with the user's changes.
    layouts: [Option<Layout>; 2],
}

impl Default for GraphState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            scroll: ScrollHandle::new(),
            details_scroll: ScrollHandle::new(),
            drag: None,
            hover: None,
            fit_pending: true,
            grouped: true,
            selected: None,
            layouts: [None, None],
        }
    }
}

impl GraphState {
    /// Forgets everything tied to the previous plan.
    pub fn reset(&mut self) {
        self.layouts = [None, None];
        self.selected = None;
        self.hover = None;
        self.drag = None;
        self.fit_pending = true;
    }

    fn layout(&mut self, graph: &Graph) -> &mut Layout {
        let grouped = self.grouped && !graph.groups.is_empty();
        self.layouts[usize::from(grouped)].get_or_insert_with(|| graph.layout(grouped))
    }

    fn max_offset(&self, size: (f64, f64), zoom: f32) -> Point<Pixels> {
        let view = self.scroll.bounds().size;
        point(
            px((size.0 as f32 * zoom - f32::from(view.width)).max(0.0)),
            px((size.1 as f32 * zoom - f32::from(view.height)).max(0.0)),
        )
    }

    fn set_offset(&mut self, offset: Point<Pixels>, size: (f64, f64)) {
        let max = self.max_offset(size, self.zoom);
        self.scroll.set_offset(point(
            offset.x.clamp(-max.x, px(0.0)),
            offset.y.clamp(-max.y, px(0.0)),
        ));
    }

    /// Sets the zoom, keeping the diagram point under `anchor` (viewport coordinates) in place.
    fn zoom_to(&mut self, zoom: f32, anchor: Option<Point<Pixels>>, size: (f64, f64)) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let view = self.scroll.bounds();
        let anchor = anchor.unwrap_or_else(|| point(view.size.width / 2.0, view.size.height / 2.0));
        let offset = self.scroll.offset();
        let ratio = zoom / self.zoom;
        self.zoom = zoom;
        self.set_offset(
            point(
                anchor.x - (anchor.x - offset.x) * ratio,
                anchor.y - (anchor.y - offset.y) * ratio,
            ),
            size,
        );
    }

    fn fit(&mut self, size: (f64, f64)) {
        let view = self.scroll.bounds();
        if view.size.width <= px(0.0) || size.0 <= 0.0 {
            return;
        }
        let zx = f32::from(view.size.width) / size.0 as f32;
        let zy = f32::from(view.size.height) / size.1 as f32;
        self.zoom = zx.min(zy).clamp(MIN_ZOOM, 1.0);
        self.scroll.set_offset(point(px(0.0), px(0.0)));
    }

    /// Scrolls so `rect` (diagram coordinates) is in the middle of the view.
    fn center_on(&mut self, rect: Rect, size: (f64, f64)) {
        let view = self.scroll.bounds().size;
        let z = self.zoom;
        let cx = (rect.x + rect.w / 2.0) as f32 * z;
        let cy = (rect.y + rect.h / 2.0) as f32 * z;
        self.set_offset(
            point(
                px(f32::from(view.width) / 2.0 - cx),
                px(f32::from(view.height) / 2.0 - cy),
            ),
            size,
        );
    }
}

/// The nodes a selection or drag acts on.
fn members(graph: &Graph, target: Link) -> Vec<usize> {
    match target {
        Link::Node(i) => vec![i],
        Link::Group(gi) => graph.groups[gi].members.clone(),
    }
}

fn details_of(graph: &Graph, target: Link) -> &Details {
    match target {
        Link::Node(i) => &graph.nodes[i].details,
        Link::Group(gi) => &graph.groups[gi].details,
    }
}

impl PlannerApp {
    pub fn render_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.result.clone() else {
            return div()
                .p_4()
                .text_color(cx.theme().muted_foreground)
                .child("Run the optimization to see a plan here.")
                .into_any_element();
        };
        let graph = view.graph.clone();
        let layout = Rc::new(self.graph.layout(&graph).clone());
        let size = layout.size(&graph);
        if self.graph.fit_pending && self.graph.scroll.bounds().size.width > px(0.0) {
            self.graph.fit_pending = false;
            self.graph.fit(size);
        } else if self.graph.fit_pending {
            // The viewport is measured on the first frame; fit on the next one.
            window.request_animation_frame();
        }
        let z = self.graph.zoom;
        let selected = self.graph.selected;
        // Hovering traces a node's flows; otherwise the selected node's.
        let focus = self.graph.hover.or(match selected {
            Some(Link::Node(i)) => Some(i),
            _ => None,
        });

        let toolbar = self.graph_toolbar(&graph, size, cx);
        let surface = div()
            .relative()
            .w(px(size.0 as f32 * z))
            .h(px(size.1 as f32 * z))
            .children(self.group_boxes(&graph, &layout, cx))
            .child(edge_canvas(graph.clone(), layout.clone(), z, focus))
            .children(edge_labels(&graph, &layout, z, focus))
            .children(self.node_boxes(&graph, &layout, focus, cx));

        let viewport = div()
            .id("graph-viewport")
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(BACKGROUND))
            .overflow_scroll()
            .track_scroll(&self.graph.scroll)
            .cursor(match self.graph.drag {
                Some(Drag::Pan { .. }) => CursorStyle::ClosedHand,
                Some(Drag::Move { .. }) => CursorStyle::PointingHand,
                None => CursorStyle::OpenHand,
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.graph.drag = Some(Drag::Pan {
                        start: e.position,
                        offset: this.graph.scroll.offset(),
                    });
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| {
                    match this.graph.drag.take() {
                        // A click on the background clears the selection.
                        Some(Drag::Pan { start, .. }) if distance(e.position - start) < CLICK_SLOP => {
                            this.graph.selected = None;
                        }
                        Some(Drag::Move {
                            target, travelled, ..
                        }) if travelled < CLICK_SLOP => {
                            this.graph.selected = Some(target);
                            this.graph.details_scroll.set_offset(point(px(0.0), px(0.0)));
                        }
                        _ => {}
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.graph.drag.is_none() {
                    return;
                }
                if e.pressed_button != Some(MouseButton::Left) {
                    this.graph.drag = None;
                    cx.notify();
                    return;
                }
                let Some(view) = this.result.clone() else {
                    return;
                };
                let graph = &view.graph;
                let z = this.graph.zoom;
                match this.graph.drag {
                    Some(Drag::Pan { start, offset }) => {
                        let size = this.graph.layout(graph).size(graph);
                        this.graph.set_offset(offset + (e.position - start), size);
                    }
                    Some(Drag::Move {
                        target,
                        ref mut last,
                        ref mut travelled,
                    }) => {
                        let delta = e.position - *last;
                        *last = e.position;
                        *travelled += distance(delta);
                        if *travelled >= CLICK_SLOP {
                            let nodes = members(graph, target);
                            let (dx, dy) = (f32::from(delta.x) / z, f32::from(delta.y) / z);
                            this.graph
                                .layout(graph)
                                .translate(graph, &nodes, dx.into(), dy.into());
                        }
                    }
                    None => {}
                }
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                if !(e.modifiers.control || e.modifiers.platform) {
                    return;
                }
                let dy = f32::from(e.delta.pixel_delta(px(20.)).y);
                if dy == 0.0 {
                    return;
                }
                let anchor = e.position - this.graph.scroll.bounds().origin;
                this.zoom_by(
                    if dy > 0.0 { ZOOM_STEP } else { 1.0 / ZOOM_STEP },
                    Some(anchor),
                    cx,
                );
                cx.stop_propagation();
            }))
            .child(surface);

        v_flex()
            .size_full()
            .child(toolbar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_start()
                    .child(viewport)
                    .when_some(selected, |row, target| {
                        row.child(self.details_panel(&graph, target, cx))
                    }),
            )
            .into_any_element()
    }

    fn graph_toolbar(
        &self,
        graph: &Graph,
        size: (f64, f64),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let has_groups = !graph.groups.is_empty();
        let z = self.graph.zoom;
        h_flex()
            .px_4()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(border)
            .children(
                LEGEND
                    .into_iter()
                    .filter(|k| graph.nodes.iter().any(|n| n.kind == *k))
                    .map(|kind| {
                        h_flex()
                            .gap_1()
                            .mr_2()
                            .child(div().size(px(12.)).rounded_sm().bg(rgb(node_color(kind))))
                            .child(div().text_sm().child(kind.label()))
                    }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child("Click for details · drag to move · Ctrl+wheel to zoom"),
            )
            .when(has_groups, |bar| {
                bar.child(
                    Checkbox::new("graph-grouped")
                        .label("Subfactories")
                        .checked(self.graph.grouped)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.graph.grouped = *checked;
                            if !*checked && matches!(this.graph.selected, Some(Link::Group(_))) {
                                this.graph.selected = None;
                            }
                            this.graph.fit_pending = true;
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("graph-reset")
                    .outline()
                    .small()
                    .label("Reset layout")
                    .tooltip("Put everything back where the planner placed it")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let grouped = this.graph.grouped;
                        if let Some(view) = this.result.clone() {
                            let i = usize::from(grouped && !view.graph.groups.is_empty());
                            this.graph.layouts[i] = None;
                            this.graph.fit_pending = true;
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("zoom-out")
                    .outline()
                    .small()
                    .label("−")
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.0 / ZOOM_STEP, None, cx))),
            )
            .child(
                div()
                    .w(px(48.))
                    .text_sm()
                    .text_center()
                    .child(format!("{:.0}%", z * 100.0)),
            )
            .child(
                Button::new("zoom-in")
                    .outline()
                    .small()
                    .label("+")
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, None, cx))),
            )
            .child(
                Button::new("zoom-fit")
                    .outline()
                    .small()
                    .label("Fit")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.graph.fit(size);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("zoom-100")
                    .outline()
                    .small()
                    .label("100%")
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.0 / this.graph.zoom, None, cx))),
            )
    }

    fn group_boxes(&self, graph: &Graph, layout: &Layout, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let z = self.graph.zoom;
        (0..graph.groups.len())
            .filter_map(|gi| {
                let r = layout.group_rect(graph, gi)?;
                let group = &graph.groups[gi];
                let selected = self.graph.selected == Some(Link::Group(gi));
                let header = v_flex()
                    .id(("group-header", gi))
                    .w_full()
                    .h(px(GROUP_HEADER as f32 * z))
                    .px(px(12. * z))
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            this.graph.drag = Some(Drag::Move {
                                target: Link::Group(gi),
                                last: e.position,
                                travelled: 0.0,
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(15. * z))
                            .line_height(px(20. * z))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(LABEL))
                            .child(group.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12. * z))
                            .line_height(px(16. * z))
                            .text_color(rgb(LABEL_MUTED))
                            .child(group.summary.clone()),
                    );
                Some(
                    div()
                        .absolute()
                        .left(px(r.x as f32 * z))
                        .top(px(r.y as f32 * z))
                        .w(px(r.w as f32 * z))
                        .h(px(r.h as f32 * z))
                        .rounded(px(10. * z))
                        .bg(rgba(GROUP_FILL << 8 | 0xf5))
                        .border(px(if selected { 2.5 } else { 1.5 }))
                        .border_color(rgb(if selected { SELECTED } else { GROUP_BORDER }))
                        .child(header)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn node_boxes(
        &self,
        graph: &Graph,
        layout: &Layout,
        focus: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let z = self.graph.zoom;
        let hover = self.graph.hover;
        let related = |i: usize| {
            focus.is_none_or(|h| {
                h == i
                    || graph
                        .edges
                        .iter()
                        .any(|e| (e.from == h && e.to == i) || (e.to == h && e.from == i))
            })
        };
        graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let r = layout.node_rect(graph, i);
                let selected = self.graph.selected == Some(Link::Node(i));
                v_flex()
                    .id(("graph-node", i))
                    .absolute()
                    .left(px(r.x as f32 * z))
                    .top(px(r.y as f32 * z))
                    .w(px(r.w as f32 * z))
                    .h(px(r.h as f32 * z))
                    .px(px(10. * z))
                    .justify_center()
                    .items_center()
                    .rounded(px(6. * z))
                    .bg(rgb(node_color(n.kind)))
                    .text_color(rgb(0xffffff))
                    .shadow_md()
                    .cursor(CursorStyle::PointingHand)
                    .when(hover == Some(i) && !selected, |d| {
                        d.border(px(2.)).border_color(rgb(EDGE_HOT))
                    })
                    .when(selected, |d| d.border(px(3.)).border_color(rgb(SELECTED)))
                    .when(!related(i), |d| d.opacity(0.35))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.graph.hover = Some(i);
                        } else if this.graph.hover == Some(i) {
                            this.graph.hover = None;
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            this.graph.drag = Some(Drag::Move {
                                target: Link::Node(i),
                                last: e.position,
                                travelled: 0.0,
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .truncate()
                            .text_size(px(14. * z))
                            .line_height(px(20. * z))
                            .font_weight(FontWeight::BOLD)
                            .child(n.title.clone()),
                    )
                    .children(n.lines.iter().map(|line| {
                        div()
                            .text_size(px(12. * z))
                            .line_height(px(19. * z))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(line.clone())
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn details_panel(&self, graph: &Graph, target: Link, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (border, muted, link_color, hover_bg, background) = (
            theme.border,
            theme.muted_foreground,
            theme.link,
            theme.secondary,
            theme.background,
        );
        let details = details_of(graph, target);
        let row = |id: usize, r: &DetailRow| {
            let link = r.link;
            h_flex()
                .id(("detail-row", id))
                .w_full()
                .justify_between()
                .gap_3()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .when(r.indent, |d| d.pl_5())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .when(r.indent, |d| d.text_color(muted))
                        .when(link.is_some(), |d| d.text_color(link_color))
                        .child(r.label.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_sm()
                        .font_family("monospace")
                        .when(r.indent, |d| d.text_color(muted))
                        .child(r.value.clone()),
                )
                .when_some(link, |d, link| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(cx.listener(move |this, _, _, cx| this.select(link, cx)))
                })
        };
        let mut id = 0;
        let sections = details.sections.iter().map(|section| {
            v_flex()
                .gap_0p5()
                .child(
                    div()
                        .px_2()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(section.title.to_uppercase()),
                )
                .children(section.rows.iter().map(|r| {
                    id += 1;
                    row(id, r)
                }))
                .into_any_element()
        });
        let sections: Vec<AnyElement> = sections.collect();

        v_flex()
            .flex_none()
            .w(px(DETAILS_WIDTH))
            .h_full()
            .border_l_1()
            .border_color(border)
            .bg(background)
            .child(
                h_flex()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .items_start()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(details.title.clone()),
                            )
                            .child(div().text_sm().text_color(muted).child(details.subtitle.clone())),
                    )
                    .child(
                        Button::new("details-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.graph.selected = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .id("graph-details")
                        .size_full()
                        .px_2()
                        .py_3()
                        .gap_4()
                        .track_scroll(&self.graph.details_scroll)
                        .overflow_y_scrollbar()
                        .children(sections),
                ),
            )
    }

    /// Selects a node or subfactory from the details panel and brings it into view.
    fn select(&mut self, target: Link, cx: &mut Context<Self>) {
        let Some(view) = self.result.clone() else {
            return;
        };
        let graph = &view.graph;
        if matches!(target, Link::Group(_)) && !self.graph.grouped {
            self.graph.grouped = true;
        }
        let layout = self.graph.layout(graph);
        let rect = match target {
            Link::Node(i) => Some(layout.node_rect(graph, i)),
            Link::Group(gi) => layout.group_rect(graph, gi),
        };
        let size = layout.size(graph);
        if let Some(rect) = rect {
            self.graph.center_on(rect, size);
        }
        self.graph.selected = Some(target);
        self.graph.details_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    fn zoom_by(&mut self, factor: f32, anchor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if let Some(view) = self.result.clone() {
            let size = self.graph.layout(&view.graph).size(&view.graph);
            let zoom = self.graph.zoom * factor;
            self.graph.zoom_to(zoom, anchor, size);
            cx.notify();
        }
    }
}

fn distance(d: Point<Pixels>) -> f32 {
    f32::from(d.x).hypot(f32::from(d.y))
}

/// Flow edges with arrowheads, highlighted around the focused node.
fn edge_canvas(graph: Rc<Graph>, layout: Rc<Layout>, z: f32, focus: Option<usize>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let o = bounds.origin;
            let p = |(x, y): (f64, f64)| point(o.x + px(x as f32 * z), o.y + px(y as f32 * z));
            let hot = |e: usize| focus.is_some_and(|h| graph.edges[e].from == h || graph.edges[e].to == h);
            // Unrelated edges first, highlighted ones on top.
            let mut order: Vec<usize> = (0..graph.edges.len()).collect();
            order.sort_by_key(|&e| hot(e));
            for e in order {
                let color = if hot(e) {
                    rgb(EDGE_HOT)
                } else if focus.is_some() {
                    rgba(EDGE << 8 | 0x40)
                } else {
                    rgb(EDGE)
                };
                let segments = layout.path(&graph, e);
                let mut path = PathBuilder::stroke(px(if hot(e) { 2.5 } else { 1.6 } * z.max(0.6)));
                path.move_to(p(segments[0][0]));
                for [_, b, c, d] in segments {
                    path.cubic_bezier_to(p(d), p(b), p(c));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
                let (x2, y2) = layout.end(&graph, e);
                let arrow = ARROW_LENGTH;
                let mut head = PathBuilder::fill();
                head.move_to(p((x2, y2)));
                head.line_to(p((x2 - arrow, y2 - arrow * 0.55)));
                head.line_to(p((x2 - arrow, y2 + arrow * 0.55)));
                head.close();
                if let Ok(head) = head.build() {
                    window.paint_path(head, color);
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn edge_labels(graph: &Graph, layout: &Layout, z: f32, focus: Option<usize>) -> Vec<AnyElement> {
    graph
        .edges
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let (mx, my) = layout.label_position(graph, i);
            let w = 150.0;
            let dim = focus.is_some_and(|h| e.from != h && e.to != h);
            v_flex()
                .absolute()
                .left(px((mx - w / 2.0) as f32 * z))
                .top(px((my - 17.0) as f32 * z))
                .w(px(w as f32 * z))
                .items_center()
                .when(dim, |d| d.opacity(0.3))
                .child(
                    v_flex()
                        .items_center()
                        .px(px(4. * z))
                        .rounded(px(3. * z))
                        .bg(rgba(BACKGROUND << 8 | 0xd0))
                        .child(
                            div()
                                .text_size(px(12. * z))
                                .line_height(px(15. * z))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(LABEL))
                                .whitespace_nowrap()
                                .child(e.item_name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11. * z))
                                .line_height(px(14. * z))
                                .text_color(rgb(LABEL_MUTED))
                                .whitespace_nowrap()
                                .child(e.rate_text.clone()),
                        ),
                )
                .into_any_element()
        })
        .collect()
}
