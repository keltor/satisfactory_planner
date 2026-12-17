//! The Graph tab: a pannable, zoomable flow diagram of the plan.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use planner_core::graph::{ARROW_LENGTH, Edge, Graph, NodeKind};

use crate::app::PlannerApp;

pub const MIN_ZOOM: f32 = 0.2;
pub const MAX_ZOOM: f32 = 2.0;
const ZOOM_STEP: f32 = 1.2;

const BACKGROUND: u32 = 0x2b3a4a;
const EDGE: u32 = 0x8496aa;
const EDGE_HOT: u32 = 0xffc857;
const LABEL: u32 = 0xe8eef4;
const LABEL_MUTED: u32 = 0xb4c2d0;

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

fn legend() -> [(NodeKind, &'static str); 7] {
    [
        (NodeKind::Resource, "Resource"),
        (NodeKind::Input, "Input"),
        (NodeKind::Recipe, "Recipe"),
        (NodeKind::Product, "Product"),
        (NodeKind::Byproduct, "Byproduct"),
        (NodeKind::Sink, "Sink"),
        (NodeKind::Power, "Power"),
    ]
}

/// Pan, zoom and hover state for the Graph tab.
pub struct GraphState {
    pub zoom: f32,
    pub scroll: ScrollHandle,
    pub drag: Option<(Point<Pixels>, Point<Pixels>)>,
    pub hover: Option<usize>,
    /// Fit the next plan to the view when it is first shown.
    pub fit_pending: bool,
}

impl Default for GraphState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            scroll: ScrollHandle::new(),
            drag: None,
            hover: None,
            fit_pending: true,
        }
    }
}

impl GraphState {
    /// Sets the zoom, keeping the diagram point under `anchor` (viewport coordinates) in place.
    fn zoom_to(&mut self, zoom: f32, anchor: Option<Point<Pixels>>, graph: &Graph) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let view = self.scroll.bounds();
        let anchor = anchor.unwrap_or_else(|| point(view.size.width / 2.0, view.size.height / 2.0));
        let offset = self.scroll.offset();
        let ratio = zoom / self.zoom;
        let mut new = point(
            anchor.x - (anchor.x - offset.x) * ratio,
            anchor.y - (anchor.y - offset.y) * ratio,
        );
        let max_x = (graph.width as f32 * zoom - f32::from(view.size.width)).max(0.0);
        let max_y = (graph.height as f32 * zoom - f32::from(view.size.height)).max(0.0);
        new.x = new.x.clamp(px(-max_x), px(0.0));
        new.y = new.y.clamp(px(-max_y), px(0.0));
        self.zoom = zoom;
        self.scroll.set_offset(new);
    }

    fn fit(&mut self, graph: &Graph) {
        let view = self.scroll.bounds();
        if view.size.width <= px(0.0) || graph.width <= 0.0 {
            return;
        }
        let zx = f32::from(view.size.width) / graph.width as f32;
        let zy = f32::from(view.size.height) / graph.height as f32;
        self.zoom = zx.min(zy).clamp(MIN_ZOOM, 1.0);
        self.scroll.set_offset(point(px(0.0), px(0.0)));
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
        if self.graph.fit_pending && self.graph.scroll.bounds().size.width > px(0.0) {
            self.graph.fit_pending = false;
            self.graph.fit(&graph);
        } else if self.graph.fit_pending {
            // The viewport is measured on the first frame; fit on the next one.
            window.request_animation_frame();
        }
        let z = self.graph.zoom;
        let hover = self.graph.hover;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;

        let toolbar =
            h_flex()
                .px_4()
                .py_2()
                .gap_2()
                .border_b_1()
                .border_color(border)
                .children(
                    legend()
                        .into_iter()
                        .filter(|(k, _)| graph.nodes.iter().any(|n| n.kind == *k))
                        .map(|(kind, label)| {
                            h_flex()
                                .gap_1()
                                .mr_2()
                                .child(div().size(px(12.)).rounded_sm().bg(rgb(node_color(kind))))
                                .child(div().text_sm().child(label))
                        }),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Drag to pan · Ctrl+wheel to zoom · hover to trace"),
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
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(view) = this.result.clone() {
                                this.graph.fit(&view.graph);
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Button::new("zoom-100").outline().small().label("100%").on_click(
                        cx.listener(|this, _, _, cx| this.zoom_by(1.0 / this.graph.zoom, None, cx)),
                    ),
                );

        let edges = Rc::new(graph.edges.clone());
        let nodes = Rc::new(graph.nodes.clone());
        let related = |e: &Edge| hover.is_some_and(|h| e.from == h || e.to == h);
        let node_related = |i: usize| {
            hover.is_none_or(|h| {
                h == i
                    || graph
                        .edges
                        .iter()
                        .any(|e| (e.from == h && e.to == i) || (e.to == h && e.from == i))
            })
        };

        let canvas_el = {
            let edges = edges.clone();
            let nodes = nodes.clone();
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let o = bounds.origin;
                    let p = |x: f64, y: f64| point(o.x + px(x as f32 * z), o.y + px(y as f32 * z));
                    // Unrelated edges first, highlighted ones on top.
                    let mut order: Vec<&Edge> = edges.iter().collect();
                    order.sort_by_key(|e| hover.is_some_and(|h| e.from == h || e.to == h));
                    for e in order {
                        let hot = hover.is_some_and(|h| e.from == h || e.to == h);
                        let color = if hot {
                            rgb(EDGE_HOT)
                        } else if hover.is_some() {
                            rgba(EDGE << 8 | 0x40)
                        } else {
                            rgb(EDGE)
                        };
                        let [a, b, c, d] = e.curve(&nodes);
                        let (x2, y2) = e.end(&nodes);
                        let arrow = ARROW_LENGTH;
                        let mut path = PathBuilder::stroke(px(if hot { 2.5 } else { 1.6 } * z.max(0.6)));
                        path.move_to(p(a.0, a.1));
                        path.cubic_bezier_to(p(d.0, d.1), p(b.0, b.1), p(c.0, c.1));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                        let mut head = PathBuilder::fill();
                        head.move_to(p(x2, y2));
                        head.line_to(p(x2 - arrow, y2 - arrow * 0.55));
                        head.line_to(p(x2 - arrow, y2 + arrow * 0.55));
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
        };

        let labels = graph.edges.iter().map(|e| {
            let (mx, my) = e.label_position(&graph.nodes);
            let w = 150.0;
            let dim = hover.is_some() && !related(e);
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
        });

        let node_els = graph.nodes.iter().enumerate().map(|(i, n)| {
            let dim = !node_related(i);
            v_flex()
                .id(("graph-node", i))
                .absolute()
                .left(px(n.x as f32 * z))
                .top(px(n.y as f32 * z))
                .w(px(n.width as f32 * z))
                .h(px(n.height as f32 * z))
                .px(px(10. * z))
                .justify_center()
                .items_center()
                .rounded(px(6. * z))
                .bg(rgb(node_color(n.kind)))
                .text_color(rgb(0xffffff))
                .shadow_md()
                .when(hover == Some(i), |d| d.border(px(2.)).border_color(rgb(EDGE_HOT)))
                .when(dim, |d| d.opacity(0.35))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.graph.hover = Some(i);
                    } else if this.graph.hover == Some(i) {
                        this.graph.hover = None;
                    }
                    cx.notify();
                }))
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
        });

        let surface = div()
            .relative()
            .w(px(graph.width as f32 * z))
            .h(px(graph.height as f32 * z))
            .child(canvas_el)
            .children(labels)
            .children(node_els);

        v_flex()
            .size_full()
            .child(toolbar)
            .child(
                div()
                    .id("graph-viewport")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(rgb(BACKGROUND))
                    .overflow_scroll()
                    .track_scroll(&self.graph.scroll)
                    .cursor(if self.graph.drag.is_some() {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            this.graph.drag = Some((e.position, this.graph.scroll.offset()));
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            this.graph.drag = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let Some((start, offset)) = this.graph.drag else {
                            return;
                        };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.graph.drag = None;
                            cx.notify();
                            return;
                        }
                        let max = this.graph.scroll.max_offset();
                        let mut next = offset + (e.position - start);
                        next.x = next.x.clamp(-max.x, px(0.0));
                        next.y = next.y.clamp(-max.y, px(0.0));
                        this.graph.scroll.set_offset(next);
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
                    .child(surface),
            )
            .into_any_element()
    }

    fn zoom_by(&mut self, factor: f32, anchor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if let Some(view) = self.result.clone() {
            let zoom = self.graph.zoom * factor;
            self.graph.zoom_to(zoom, anchor, &view.graph);
            cx.notify();
        }
    }
}
