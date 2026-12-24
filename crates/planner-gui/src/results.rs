//! A solved plan, prepared for display on the Results tab.

use std::time::Duration;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use planner_core::report::{self, num, num1};
use planner_core::settings::POINTS;
use planner_core::{GameData, Plan, Settings};

/// (label, value) rows under one heading.
pub struct Section {
    pub title: SharedString,
    pub rows: Vec<(SharedString, SharedString)>,
}

pub struct PlanView {
    pub headline: Vec<(SharedString, SharedString)>,
    pub sections: Vec<Section>,
    pub results_text: String,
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
        for (key, made) in &plan.maximized {
            let label = if key == POINTS {
                "Sink points / min".to_string()
            } else {
                format!("{} / min", data.name(key))
            };
            headline.push((s(label), s(num1(*made))));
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
            title: s("Machines To Build"),
            rows: report::machine_rows(data, &plan)
                .into_iter()
                .map(|(n, count)| (s(n.to_string()), s(count.to_string())))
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

        let graph = std::rc::Rc::new(planner_core::graph::build(data, &settings, &plan));
        Self {
            graph,
            headline,
            sections,
            results_text: report::results_text(data, &settings, &plan),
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
