//! 可复用的小部件：带联想的车站输入框、彩色标签、卡片、时刻输入。

use super::map::{route_color, text_on};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Ui};
use metro_core::clock::{fmt_hhmm, parse_hhmm};
use metro_core::engine::Badge;
use metro_core::search::{Hit, MatchKind};
use metro_core::Engine;

/// 车站输入框（支持中文、全拼、首字母、纠错联想）
#[derive(Debug, Clone, Default)]
pub struct StationInput {
    pub text: String,
    pub id: Option<usize>,
    hits: Vec<Hit>,
}

impl StationInput {
    /// 直接设为某站（如地图点击）
    pub fn set(&mut self, e: &Engine, id: usize) {
        self.text = e.net.name(id).to_string();
        self.id = Some(id);
        self.hits.clear();
    }

    /// 清空
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// 绘制；返回选中的车站是否发生变化
    pub fn ui(&mut self, ui: &mut Ui, e: &Engine, label: &str, hint: &str, dot: Color32) -> bool {
        self.ui_ex(ui, e, label, hint, dot, false).0
    }

    /// 绘制（可带“移除”按钮）；返回 (选择是否变化, 是否点击了移除)
    pub fn ui_ex(&mut self, ui: &mut Ui, e: &Engine, label: &str, hint: &str, dot: Color32, removable: bool) -> (bool, bool) {
        let before = self.id;
        let mut removed = false;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 5.5, dot);
            ui.label(RichText::new(label).strong());
            // 从右往左排：先放“移除”按钮，输入框再占满剩余宽度，保证不会撑出面板
            let resp = ui
                .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if removable && ui.small_button("✖").on_hover_text("移除").clicked() {
                        removed = true;
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.text).hint_text(hint).desired_width(f32::INFINITY))
                })
                .inner;
            if resp.changed() {
                match e.index.resolve(&self.text) {
                    Ok(id) => {
                        self.id = Some(id);
                        self.hits.clear();
                    }
                    Err(h) => {
                        self.id = None;
                        self.hits = h;
                    }
                }
            }
        });
        if let Some(id) = self.id {
            if self.text != e.net.name(id) {
                ui.label(RichText::new(format!("      ↳ 已识别为：{}", e.net.name(id))).small().color(super::fonts::ACCENT));
            }
        } else if !self.text.trim().is_empty() {
            if self.hits.is_empty() {
                ui.label(RichText::new("      未找到该车站").small().color(Color32::from_rgb(220, 38, 38)));
            } else {
                let fuzzy = matches!(self.hits[0].kind, MatchKind::Fuzzy(_));
                ui.label(RichText::new(if fuzzy { "      您是不是要找：" } else { "      请选择：" }).small().weak());
                let mut pick = None;
                for h in self.hits.iter().take(6) {
                    let st = &e.net.stations[h.id];
                    ui.horizontal(|ui| {
                        ui.add_space(22.0);
                        if ui.selectable_label(false, RichText::new(&st.name).strong()).clicked() {
                            pick = Some(h.id);
                        }
                        for &(r, _) in &st.routes {
                            route_chip(ui, e, r, true);
                        }
                        ui.label(RichText::new(&st.pinyin).small().weak());
                    });
                }
                if let Some(id) = pick {
                    self.set(e, id);
                }
            }
        }
        (before != self.id, removed)
    }
}

/// 彩色小标签
pub fn chip(ui: &mut Ui, text: &str, fill: Color32) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(7, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(text_on(fill)).size(12.0));
        });
}

/// 线路标签；short=true 时只显示线路代码
pub fn route_chip(ui: &mut Ui, e: &Engine, r: usize, short: bool) {
    let route = &e.net.routes[r];
    let text = if short {
        if route.code.ends_with('N') {
            format!("{}北", route.code.trim_end_matches('N'))
        } else {
            route.code.clone()
        }
    } else {
        route.name.clone()
    };
    chip(ui, &text, route_color(e, r));
}

/// 方案标签颜色
pub fn badge_color(b: Badge) -> Color32 {
    match b {
        Badge::Recommended => Color32::from_rgb(5, 150, 105),
        Badge::Fastest => Color32::from_rgb(37, 99, 235),
        Badge::FewestTransfers => Color32::from_rgb(124, 58, 237),
        Badge::Shortest => Color32::from_rgb(217, 119, 6),
        Badge::FewestStops => Color32::from_rgb(219, 39, 119),
        Badge::Alternative => Color32::from_rgb(107, 114, 128),
    }
}

/// 卡片容器
pub fn card<R>(ui: &mut Ui, selected: bool, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let v = ui.visuals();
    let stroke = if selected {
        egui::Stroke::new(2.0, super::fonts::ACCENT)
    } else {
        egui::Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color)
    };
    let fill = if selected { v.selection.bg_fill.gamma_multiply(0.45) } else { v.faint_bg_color };
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
}

/// 提示框（info / warn / error）
pub fn notice(ui: &mut Ui, level: u8, text: &str) {
    let (fill, ink) = match level {
        0 => (Color32::from_rgb(224, 242, 254), Color32::from_rgb(12, 74, 110)),
        1 => (Color32::from_rgb(254, 243, 199), Color32::from_rgb(120, 53, 15)),
        _ => (Color32::from_rgb(254, 226, 226), Color32::from_rgb(153, 27, 27)),
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).color(ink));
        });
}

/// 出发时刻输入：文本框 + 快捷按钮。返回是否改变
pub fn time_input(ui: &mut Ui, text: &mut String, value: &mut u32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("出发时刻").strong());
        let ok = parse_hhmm(text).is_some();
        let resp = ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(58.0)
                .text_color(if ok { ui.visuals().text_color() } else { Color32::from_rgb(220, 38, 38) }),
        );
        if resp.changed() {
            if let Some(t) = parse_hhmm(text) {
                *value = t;
                changed = true;
            }
        }
        for (label, t) in [("现在", None), ("08:00", Some(8 * 3600)), ("14:00", Some(14 * 3600)), ("22:45", Some(22 * 3600 + 2700))] {
            if ui.small_button(label).clicked() {
                *value = t.unwrap_or_else(metro_core::clock::beijing_now);
                *text = fmt_hhmm(*value);
                changed = true;
            }
        }
    });
    changed
}

/// 小节标题
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).size(15.5).strong());
    ui.add_space(2.0);
}
