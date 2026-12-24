//! Rendering: toolbar, tab bar and each tab's page.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{Page, PlannerApp};
use crate::results;

impl Render for PlannerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (background, foreground, danger) = {
            let t = cx.theme();
            (t.background, t.foreground, t.danger)
        };
        let page = self.page;
        let selected = Page::ALL.iter().position(|p| *p == page).unwrap_or(0);

        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(self.render_toolbar(cx))
            .child(
                TabBar::new("pages")
                    .underline()
                    .px_3()
                    .selected_index(selected)
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.page = Page::ALL[*ix];
                        cx.notify();
                    }))
                    .children(Page::ALL.iter().map(|p| Tab::new().label(p.title()))),
            )
            .when_some(self.data_error.clone(), |this, err| {
                this.child(
                    div()
                        .mx_4()
                        .mt_3()
                        .p_3()
                        .rounded_md()
                        .bg(danger.opacity(0.12))
                        .text_color(danger)
                        .child(format!("Could not load game data: {err}")),
                )
            })
            .map(|this| {
                if page == Page::Graph {
                    this.child(div().flex_1().min_h_0().child(self.render_graph(window, cx)))
                } else {
                    this.child(
                        div()
                            .id("page")
                            .flex_1()
                            .min_h_0()
                            .p_4()
                            .overflow_y_scrollbar()
                            .child(self.render_page(page, window, cx)),
                    )
                }
            })
            .child(
                div()
                    .px_4()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(self.data_status.clone()),
            )
    }
}

impl PlannerApp {
    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        h_flex()
            .w_full()
            .px_4()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .mr_4()
                    .child("Satisfactory Planner"),
            )
            .child(
                Button::new("run")
                    .primary()
                    .label(if self.solving {
                        "Solving…"
                    } else {
                        "Run Optimization"
                    })
                    .loading(self.solving)
                    .disabled(self.solving || self.data_error.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("save")
                    .outline()
                    .label("Save Settings")
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
            .child(
                Button::new("load")
                    .outline()
                    .label("Load Settings")
                    .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
            )
            .child(
                Button::new("reset")
                    .ghost()
                    .icon(IconName::Undo)
                    .label("Reset")
                    .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
            )
    }

    fn render_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match page {
            Page::Resources => self.render_resources(cx).into_any_element(),
            Page::Weights => self.render_weights(cx).into_any_element(),
            Page::Recipes => self.render_recipes(cx).into_any_element(),
            Page::Inputs => self.render_rows(true, window, cx).into_any_element(),
            Page::Outputs => self.render_outputs(window, cx).into_any_element(),
            Page::Machines => self.render_machines(cx).into_any_element(),
            Page::Results | Page::Graph => self.render_result_page(cx),
        }
    }

    fn render_resources(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        page(
            "Resources",
            "Limit: the most of each raw resource the factory may extract, per minute. \
             Weight: what each unit extracted costs under the Resources Scaled weight; \
             higher means the solver avoids that resource more.",
            cx,
        )
        .child(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_3()
                        .text_color(muted)
                        .child(div().w(px(180.)).child("Resource"))
                        .child(div().w(px(160.)).child("Limit / min"))
                        .child(div().w(px(120.)).child("Weight")),
                )
                .children(self.resources.iter().map(|row| {
                    h_flex()
                        .gap_3()
                        .child(div().w(px(180.)).child(self.data.name(&row.key).to_string()))
                        .child(div().w(px(160.)).child(Input::new(&row.limit).small()))
                        .child(div().w(px(120.)).child(Input::new(&row.weight).small()))
                })),
        )
    }

    fn render_weights(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        page(
            "Weights",
            "Penalties used when making the outputs at the lowest cost. Higher means the solver avoids it more.",
            cx,
        )
        .child(v_flex().gap_4().max_w(px(760.)).children(self.weights.iter().map(|(field, input)| {
            let field = *field;
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(180.)).font_weight(FontWeight::MEDIUM).child(field.label()))
                        .child(div().w(px(160.)).child(Input::new(input).small()))
                        .when(field == crate::app::WeightField::NuclearWaste, |row| {
                            row.child(
                                Checkbox::new("penalize-plutonium")
                                    .label("Penalize Plutonium Fuel Rods")
                                    .checked(self.penalize_plutonium)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.penalize_plutonium = *checked;
                                        cx.notify();
                                    })),
                            )
                        }),
                )
                .child(div().text_sm().text_color(muted).child(field.help()))
        })))
    }

    fn render_recipes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let filter = self.recipe_filter.read(cx).value().to_lowercase();
        let column = |alternates: bool, cx: &mut Context<Self>| {
            let keys = if alternates {
                &self.alternate_recipes
            } else {
                &self.regular_recipes
            };
            let shown: Vec<&String> = keys
                .iter()
                .filter(|k| filter.is_empty() || self.data.recipes[*k].name.to_lowercase().contains(&filter))
                .collect();
            let on = keys.iter().filter(|k| self.recipe_enabled[*k]).count();
            let title = if alternates {
                "Alternate Recipes"
            } else {
                "Regular Recipes"
            };
            let id = if alternates { "alt" } else { "reg" };
            v_flex()
                .flex_1()
                .min_w(px(260.))
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .pb_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{title} ({on}/{})", keys.len())),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new(SharedString::from(format!("{id}-all")))
                                .xsmall()
                                .outline()
                                .label("Enable all")
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.set_recipes(alternates, true, cx)),
                                ),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{id}-none")))
                                .xsmall()
                                .outline()
                                .label("Disable all")
                                .on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_recipes(alternates, false, cx)
                                    }),
                                ),
                        ),
                )
                .children(shown.into_iter().map(|key| {
                    let key = key.clone();
                    Checkbox::new(SharedString::from(format!("recipe-{key}")))
                        .label(self.data.recipes[&key].name.clone())
                        .checked(self.recipe_enabled[&key])
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            this.recipe_enabled.insert(key.clone(), *checked);
                            cx.notify();
                        }))
                }))
        };
        page(
            "Recipes",
            "Recipes the solver may use. Enable/Disable all applies to the recipes the filter shows.",
            cx,
        )
        .child(
            div()
                .w(px(320.))
                .child(Input::new(&self.recipe_filter).small().cleanable(true)),
        )
        .child(
            h_flex()
                .items_start()
                .gap_6()
                .child(column(false, cx))
                .child(column(true, cx)),
        )
    }

    fn render_machines(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        page(
            "Machines",
            "Turn a machine off to disable every recipe it runs; turn it on to enable them again. \
             Single recipes can still be changed on the Recipes tab.",
            cx,
        )
        .child(
            v_flex()
                .gap_2()
                .children(self.machines.iter().map(|(key, name, recipes)| {
                    let on = recipes.iter().filter(|r| self.recipe_enabled[*r]).count();
                    let key = key.clone();
                    h_flex()
                        .gap_3()
                        .child(
                            div().w(px(260.)).child(
                                Checkbox::new(SharedString::from(format!("machine-{key}")))
                                    .label(name.clone())
                                    .checked(on > 0)
                                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                        this.set_machine(&key, *checked, cx)
                                    })),
                            ),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(format!("{on} of {} recipes enabled", recipes.len())),
                        )
                })),
        )
    }

    fn render_rows(&self, input: bool, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let rows = if input { &self.inputs } else { &self.outputs };
        let (title, help) = if input {
            (
                "Inputs",
                "Items supplied to the factory from outside, per minute. World items (Wood, Leaves, Mycelia, \
                 creature remains, Power Slugs) are used only if they are listed here.",
            )
        } else {
            (
                "Outputs",
                "What the factory must deliver: a fixed amount per minute, or Maximize to make as much as \
                 the resource limits allow. Several maximized outputs rise together at the same rate; any \
                 that hit a limit stop there and the rest keep rising. The plan then meets every output at \
                 the lowest weighted cost.",
            )
        };
        let prefix = if input { "in" } else { "out" };
        let muted = cx.theme().muted_foreground;
        page(title, help, cx)
            .child(v_flex().gap_2().children(rows.iter().map(|row| {
                let id = row.id;
                let maximize = row.maximize;
                h_flex()
                    .gap_2()
                    .child(
                        div().w(px(340.)).child(
                            Select::new(&row.item)
                                .small()
                                .placeholder("Choose an item")
                                .search_placeholder("Search items"),
                        ),
                    )
                    .child(div().w(px(140.)).map(|cell| {
                        if maximize {
                            cell.px_2().text_sm().text_color(muted).child("Maximum")
                        } else {
                            cell.child(Input::new(&row.amount).small())
                        }
                    }))
                    .when(!input, |this| {
                        this.child(
                            Checkbox::new(SharedString::from(format!("out-max-{id}")))
                                .label("Maximize")
                                .checked(maximize)
                                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                    this.set_maximize(id, *checked, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-del-{id}")))
                            .ghost()
                            .small()
                            .icon(IconName::Delete)
                            .tooltip("Remove")
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_row(input, id, cx))),
                    )
            })))
            .child(
                h_flex().child(
                    Button::new(SharedString::from(format!("{prefix}-add")))
                        .outline()
                        .small()
                        .icon(IconName::Plus)
                        .label(if input { "Add Input" } else { "Add Output" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.push_row(input, None, 0.0, window, cx)
                        })),
                ),
            )
    }

    fn render_outputs(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_rows(false, window, cx)
    }

    fn render_result_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.result.clone() else {
            return page(Page::Results.title(), "", cx)
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Run the optimization to see a plan here."),
                )
                .into_any_element();
        };
        let text = view.results_text.clone();
        let body = results::render_results(&view, cx);
        page(Page::Results.title(), "", cx)
            .child(
                h_flex().child(
                    Button::new("copy")
                        .outline()
                        .small()
                        .icon(IconName::Copy)
                        .label("Copy as text")
                        .on_click(move |_, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            window.push_notification(Notification::info("Copied to the clipboard."), cx);
                        }),
                ),
            )
            .child(body)
            .into_any_element()
    }
}

/// A page heading with an optional description.
fn page(title: &str, help: &str, cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .gap_3()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(title.to_string()),
        )
        .when(!help.is_empty(), |this| {
            this.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .max_w(px(760.))
                    .child(help.to_string()),
            )
        })
}
