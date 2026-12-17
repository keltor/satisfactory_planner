//! A solved plan, prepared for display, and the three result tabs.

use std::time::Duration;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use planner_core::report::{self, num, num1};
use planner_core::{GameData, Objective, Plan, Settings};

/// (label, value) rows under one heading.
pub struct Section {
    pub title: SharedString,
    pub rows: Vec<(SharedString, SharedString)>,
}

/// A heading with a total and a list of flows.
pub struct FlowCard {
    pub title: SharedString,
    pub badge: SharedString,
    pub rows: Vec<(SharedString, SharedString)>,
}

pub struct PlanView {
    pub headline: Vec<(SharedString, SharedString)>,
    pub sections: Vec<Section>,
    pub products: Vec<FlowCard>,
    pub ingredients: Vec<FlowCard>,
    pub results_text: String,
    pub products_text: String,
    pub ingredients_text: String,
    pub footnote: SharedString,
    pub graph: std::rc::Rc<planner_core::graph::Graph>,
}

fn s(text: impl Into<SharedString>) -> SharedString {
    text.into()
}

impl PlanView {
    pub fn new(data: &GameData, settings: Settings, plan: Plan, elapsed: Duration) -> Self {
        let rows = |list: &[(String, f64)]| -> Vec<(SharedString, SharedString)> {
            report::named(data, list)
                .into_iter()
                .map(|(n, v)| (s(n.to_string()), s(num(v))))
                .collect()
        };

        let mut headline = Vec::new();
        match &plan.objective {
            Objective::MaximizeSinkPoints => {
                headline.push((s("Sink points / min"), s(num1(plan.sink_points))))
            }
            Objective::MaximizeItem(item) => {
                let made = plan
                    .items_output
                    .iter()
                    .find(|(k, _)| k == item)
                    .map_or(0.0, |(_, v)| *v);
                headline.push((s(format!("{} / min", data.name(item))), s(num(made))));
            }
            Objective::MinimizeCost => {}
        }
        if plan.power_produced > 0.01 {
            headline.push((s("Net power (MW)"), s(num(plan.net_power()))));
        }
        headline.push((s("Power used (MW)"), s(num1(plan.power_use))));
        headline.push((s("Machines"), s(num1(plan.buildings))));
        headline.push((s("Raw resources / min"), s(num1(plan.resources))));

        let mut sections = Vec::new();
        if !plan.items_input.is_empty() {
            sections.push(Section {
                title: s("Items Given"),
                rows: rows(&plan.items_input),
            });
        }
        sections.push(Section {
            title: s("Items Returned"),
            rows: rows(&plan.items_output),
        });
        sections.push(Section {
            title: s("Resources"),
            rows: report::resource_rows(data, &settings, &plan)
                .into_iter()
                .map(|(n, v, pct)| {
                    let value = match pct {
                        Some(p) => format!("{}  ({}%)", num(v), num1(p)),
                        None => num(v),
                    };
                    (s(n.to_string()), s(value))
                })
                .collect(),
        });
        sections.push(Section {
            title: s("Recipes  [machines at 100%]"),
            rows: report::named(data, &plan.recipes_used)
                .into_iter()
                .map(|(n, v)| (s(n.to_string()), s(num(v))))
                .collect(),
        });
        sections.push(Section {
            title: s("Items In Production Chain"),
            rows: rows(&plan.items_needed),
        });
        let mut totals: Vec<(SharedString, SharedString)> = report::summary(&plan)
            .into_iter()
            .map(|(l, v)| (s(l), s(num1(v))))
            .collect();
        if plan.power_produced > 0.01 && plan.net_power().abs() > 0.001 {
            totals.push((
                s("Resource*/Power Ratio"),
                s(num(plan.resources_scaled / plan.net_power())),
            ));
        }
        sections.push(Section {
            title: s("Totals"),
            rows: totals,
        });

        let mut products: Vec<FlowCard> = plan
            .consumers
            .iter()
            .map(|flow| {
                let mut rows: Vec<_> = flow
                    .consumers
                    .iter()
                    .map(|(recipe, rate)| {
                        (
                            s(format!(
                                "→ {}  [{}]",
                                data.name(recipe),
                                num(plan.machines(recipe))
                            )),
                            s(num(*rate)),
                        )
                    })
                    .collect();
                rows.sort_by(|a, b| a.0.cmp(&b.0));
                FlowCard {
                    title: s(data.name(&flow.item).to_string()),
                    badge: s(num(flow.total)),
                    rows,
                }
            })
            .collect();
        products.sort_by(|a, b| a.title.cmp(&b.title));

        let mut ingredients: Vec<FlowCard> = plan
            .ingredients
            .iter()
            .map(|flow| {
                let mut rows: Vec<_> = flow
                    .ingredients
                    .iter()
                    .map(|(item, rate)| (s(format!("← {}", data.name(item))), s(num(*rate))))
                    .collect();
                rows.sort_by(|a, b| a.0.cmp(&b.0));
                FlowCard {
                    title: s(data.name(&flow.recipe).to_string()),
                    badge: s(format!("{} machines", num(flow.machines))),
                    rows,
                }
            })
            .collect();
        ingredients.sort_by(|a, b| a.title.cmp(&b.title));

        let graph = std::rc::Rc::new(planner_core::graph::build(data, &settings, &plan));
        Self {
            graph,
            headline,
            sections,
            products,
            ingredients,
            results_text: report::results_text(data, &settings, &plan),
            products_text: report::products_text(data, &plan),
            ingredients_text: report::ingredients_text(data, &plan),
            footnote: s(format!(
                "Solved with {} in {} ms. Rates are per minute.",
                planner_core::Backend::default().name(),
                elapsed.as_millis()
            )),
        }
    }
}

fn row(label: &SharedString, value: &SharedString, cx: &App) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_between()
        .gap_4()
        .py_0p5()
        .border_b_1()
        .border_color(cx.theme().border.opacity(0.5))
        .child(div().text_sm().child(label.clone()))
        .child(div().text_sm().font_family("monospace").child(value.clone()))
}

pub fn render_results(view: &PlanView, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .gap_5()
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .children(view.headline.iter().map(|(label, value)| {
                    v_flex()
                        .min_w(px(150.))
                        .px_4()
                        .py_3()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.secondary)
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .text_xl()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(value.clone()),
                        )
                })),
        )
        .children(
            view.sections
                .iter()
                .filter(|s| !s.rows.is_empty())
                .map(|section| {
                    v_flex()
                        .max_w(px(720.))
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(section.title.clone()),
                        )
                        .children(section.rows.iter().map(|(l, v)| row(l, v, cx)))
                }),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(view.footnote.clone()),
        )
}

pub fn render_flows(cards: &[FlowCard], cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .gap_3()
        .max_w(px(720.))
        .children(cards.iter().map(|card| {
            v_flex()
                .p_3()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(card.title.clone()))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(card.badge.clone()),
                        ),
                )
                .children(card.rows.iter().map(|(l, v)| row(l, v, cx)))
        }))
}
