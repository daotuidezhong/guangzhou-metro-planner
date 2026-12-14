//! 图形界面（eframe / egui）。布局：顶部导航 · 左侧操作面板 · 中间线路图 · 右侧详情 · 底部状态栏。

mod fonts;
mod map;
mod tabs;
mod widgets;

use crate::common::{load, Loaded};
use eframe::egui::{self, RichText, Ui};
use map::{MapView, Overlay};
use metro_core::clock::{beijing_now, fmt_hhmm};
use metro_core::engine::{ImpactReport, MeetCandidate};
use metro_core::lab::{Algo, BenchRow};
use metro_core::shortest::PathResult;
use metro_core::{Closures, Journey, PlanError, Recommendation};
use widgets::StationInput;

/// 启动图形界面
pub fn run() -> Result<(), String> {
    let mut data = None;
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--data") {
        data = args.get(i + 1).map(std::path::PathBuf::from);
    }
    let loaded = load(data.as_deref());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("广州地铁路线规划系统 · 数据结构与算法综合实验")
            .with_inner_size([1500.0, 930.0])
            .with_min_inner_size([1120.0, 680.0])
            .with_icon(fonts::icon()),
        ..Default::default()
    };
    eframe::run_native(
        "metro-planner",
        options,
        Box::new(move |cc| Ok(Box::new(MetroApp::new(cc, loaded, data)))),
    )
    .map_err(|e| e.to_string())
}

/// 功能页
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Route,
    Iso,
    Meet,
    Closure,
    Analysis,
    Lab,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Route, Tab::Iso, Tab::Meet, Tab::Closure, Tab::Analysis, Tab::Lab];
    fn label(self) -> &'static str {
        match self {
            Tab::Route => "🚇 路线规划",
            Tab::Iso => "⏱ 等时圈",
            Tab::Meet => "👥 聚会地点",
            Tab::Closure => "🚧 封站模拟",
            Tab::Analysis => "📊 网络分析",
            Tab::Lab => "🔬 算法实验室",
        }
    }
}

/// 网络分析的着色指标
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Betweenness,
    Closeness,
    Cut,
}

/// 应用状态
pub struct MetroApp {
    loaded: Loaded,
    data_path: Option<std::path::PathBuf>,
    font_used: Option<String>,
    tab: Tab,
    view: MapView,
    closures: Closures,
    show_about: bool,
    show_notice: bool,
    menu_station: Option<usize>,
    last_hovered: Option<usize>,
    toast: Option<(String, f64)>,
    // 路线规划
    from: StationInput,
    to: StationInput,
    time_text: String,
    depart: u32,
    penalty_min: f32,
    k_alt: usize,
    rec: Option<Result<Recommendation, PlanError>>,
    rec_key: Option<(usize, usize, u32, Closures, usize)>,
    sel_plan: usize,
    // 等时圈
    iso_from: StationInput,
    iso_max: f32,
    iso: Option<Vec<Option<u32>>>,
    iso_key: Option<(usize, u32, Closures)>,
    // 聚会地点
    people: Vec<StationInput>,
    meet_fair: bool,
    meet: Vec<MeetCandidate>,
    meet_sel: usize,
    meet_journeys: Vec<Journey>,
    meet_key: Option<(Vec<usize>, bool, u32, Closures, usize)>,
    // 封站模拟
    impact: Option<ImpactReport>,
    impact_key: Option<Closures>,
    // 网络分析
    metric: Metric,
    info_station: Option<usize>,
    // 算法实验室
    lab_from: StationInput,
    lab_to: StationInput,
    lab_algo: Algo,
    lab_runs: Vec<(Algo, PathResult)>,
    lab_key: Option<(usize, usize)>,
    bench: Option<Vec<BenchRow>>,
}

impl MetroApp {
    fn new(cc: &eframe::CreationContext<'_>, loaded: Loaded, data_path: Option<std::path::PathBuf>) -> Self {
        let font_used = fonts::install(&cc.egui_ctx);
        fonts::style(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Light);
        let depart = beijing_now();
        let show_notice = loaded.notice.is_some();
        let e = &loaded.engine;
        let mut from = StationInput::default();
        let mut to = StationInput::default();
        let mut iso_from = StationInput::default();
        let mut people = vec![StationInput::default(), StationInput::default(), StationInput::default()];
        let mut lab_from = StationInput::default();
        let mut lab_to = StationInput::default();
        // 预置一组演示数据，打开即可看到效果
        let pick = |name: &str| e.net.station_id(name);
        if let (Some(a), Some(b)) = (pick("西塱"), pick("机场北")) {
            from.set(e, a);
            to.set(e, b);
            lab_from.set(e, a);
            lab_to.set(e, b);
        }
        if let Some(a) = pick("公园前") {
            iso_from.set(e, a);
        }
        for (inp, name) in people.iter_mut().zip(["西塱", "天河客运站", "广州南站"]) {
            if let Some(s) = pick(name) {
                inp.set(e, s);
            }
        }
        Self {
            loaded,
            data_path,
            font_used,
            tab: Tab::Route,
            view: MapView::default(),
            closures: Closures::default(),
            show_about: false,
            show_notice,
            menu_station: None,
            last_hovered: None,
            toast: None,
            from,
            to,
            time_text: fmt_hhmm(depart),
            depart,
            penalty_min: 5.0,
            k_alt: 2,
            rec: None,
            rec_key: None,
            sel_plan: 0,
            iso_from,
            iso_max: 40.0,
            iso: None,
            iso_key: None,
            people,
            meet_fair: true,
            meet: Vec::new(),
            meet_sel: 0,
            meet_journeys: Vec::new(),
            meet_key: None,
            impact: None,
            impact_key: None,
            metric: Metric::Betweenness,
            info_station: None,
            lab_from,
            lab_to,
            lab_algo: Algo::Alt,
            lab_runs: Vec::new(),
            lab_key: None,
            bench: None,
        }
    }

    /// 重新读取数据文件并重置依赖它的状态
    fn reload(&mut self) {
        let keep = (self.from.id, self.to.id);
        self.loaded = load(self.data_path.as_deref());
        self.show_notice = self.loaded.notice.is_some();
        self.closures = Closures::default();
        self.rec_key = None;
        self.iso_key = None;
        self.meet_key = None;
        self.impact_key = None;
        self.lab_key = None;
        self.bench = None;
        self.info_station = None;
        let n = self.loaded.engine.net.stations.len();
        let e = &self.loaded.engine;
        for (inp, id) in [(&mut self.from, keep.0), (&mut self.to, keep.1)] {
            match id.filter(|&i| i < n) {
                Some(i) => inp.set(e, i),
                None => inp.clear(),
            }
        }
        self.toast("已重新载入数据文件");
    }

    fn toast(&mut self, text: &str) {
        self.toast = Some((text.to_string(), 0.0));
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("广州地铁路线规划").size(19.0).strong().color(fonts::ACCENT));
            ui.add_space(14.0);
            for t in Tab::ALL {
                if ui.selectable_label(self.tab == t, RichText::new(t.label()).size(14.5)).clicked() {
                    self.tab = t;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("ℹ 关于").clicked() {
                    self.show_about = true;
                }
                let dark = ui.visuals().dark_mode;
                if ui.button(if dark { "☀ 浅色" } else { "🌙 深色" }).clicked() {
                    ui.ctx().set_theme(if dark { egui::Theme::Light } else { egui::Theme::Dark });
                }
                if ui.button("⟳ 重新载入数据").on_hover_text("修改 data/guangzhou.metro 后点此生效").clicked() {
                    self.reload();
                }
            });
        });
        ui.add_space(3.0);
    }

    fn status_bar(&self, ui: &mut Ui, hovered: Option<usize>) {
        let e = &self.loaded.engine;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "数据：{}　|　{} 站 · {} 条运营交路 · {} 个区间 · 线网 {:.1} km",
                    self.loaded.source,
                    e.net.stations.len(),
                    e.net.routes.len(),
                    e.net.segment_count(),
                    e.net.total_length_m() as f64 / 1000.0
                ))
                .small(),
            );
            if !self.closures.is_empty() {
                ui.label(
                    RichText::new(format!("　|　🚧 封闭 {} 处", self.closures.stations.len() + self.closures.segments.len()))
                        .small()
                        .color(egui::Color32::from_rgb(220, 38, 38)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = match hovered {
                    Some(s) => format!("{}　左键：{}　右键：更多操作", e.net.name(s), self.click_hint()),
                    None => "拖动平移 · 滚轮缩放 · 左键点击车站 · 右键菜单".to_string(),
                };
                ui.label(RichText::new(hint).small().weak());
            });
        });
    }

    fn click_hint(&self) -> &'static str {
        match self.tab {
            Tab::Route => "设为起点/终点",
            Tab::Iso => "设为出发站",
            Tab::Meet => "加入聚会成员",
            Tab::Closure => "关闭/恢复车站",
            Tab::Analysis => "查看车站信息",
            Tab::Lab => "设为起点/终点",
        }
    }

    /// 地图面板
    fn map_panel(&mut self, ui: &mut Ui) -> Option<usize> {
        let mut view = std::mem::take(&mut self.view);
        let out = {
            let ov = self.overlay();
            map::show(ui, &mut view, &self.loaded.engine, &self.closures, &ov, self.tab == Tab::Closure)
        };
        map::zoom_buttons(ui, out.response.rect, &mut view);
        self.view = view;
        if let Some(s) = out.clicked {
            self.on_map_click(s);
        }
        if let Some((r, k)) = out.clicked_seg {
            self.closures.toggle_segment(r, k);
        }
        if out.response.secondary_clicked() {
            self.menu_station = out.hovered;
        }
        if let Some(s) = out.hovered {
            out.response.clone().on_hover_ui_at_pointer(|ui| self.station_tooltip(ui, s));
        } else if let Some((r, k)) = out.hovered_seg {
            let e = &self.loaded.engine;
            let route = &e.net.routes[r];
            let on = self.closures.segments.contains(&(r, k));
            out.response.clone().on_hover_text(format!(
                "{} {} — {}（{:.2} km）\n点击{}此区间",
                route.name,
                e.net.name(route.stations[k]),
                e.net.name(route.stations[k + 1]),
                route.seg_m[k] as f64 / 1000.0,
                if on { "恢复" } else { "中断" }
            ));
        }
        out.response.context_menu(|ui| self.context_menu(ui));
        out.hovered
    }

    fn context_menu(&mut self, ui: &mut Ui) {
        let Some(s) = self.menu_station else {
            if ui.button("适应窗口").clicked() {
                self.view = MapView { show_labels: self.view.show_labels, ..MapView::default() };
                ui.close();
            }
            return;
        };
        let e = &self.loaded.engine;
        ui.label(RichText::new(e.net.name(s)).strong());
        ui.separator();
        let mut act = None;
        for (i, label) in ["从这里出发", "到这里去", "以此为中心看等时圈", "加入聚会成员", "关闭 / 恢复此站", "查看车站信息"].iter().enumerate() {
            if ui.button(*label).clicked() {
                act = Some(i);
            }
        }
        if let Some(a) = act {
            match a {
                0 => {
                    self.from.set(e, s);
                    self.tab = Tab::Route;
                }
                1 => {
                    self.to.set(e, s);
                    self.tab = Tab::Route;
                }
                2 => {
                    self.iso_from.set(e, s);
                    self.tab = Tab::Iso;
                }
                3 => {
                    self.add_person(s);
                    self.tab = Tab::Meet;
                }
                4 => self.closures.toggle_station(s),
                _ => {
                    self.info_station = Some(s);
                    self.tab = Tab::Analysis;
                }
            }
            ui.close();
        }
    }

    fn add_person(&mut self, s: usize) {
        let e = &self.loaded.engine;
        if let Some(slot) = self.people.iter_mut().find(|p| p.id.is_none()) {
            slot.set(e, s);
        } else if self.people.len() < 6 {
            let mut p = StationInput::default();
            p.set(e, s);
            self.people.push(p);
        }
    }

    fn on_map_click(&mut self, s: usize) {
        let e = &self.loaded.engine;
        match self.tab {
            Tab::Route | Tab::Lab => {
                let (a, b) = if self.tab == Tab::Route { (&mut self.from, &mut self.to) } else { (&mut self.lab_from, &mut self.lab_to) };
                if a.id.is_none() || (a.id.is_some() && b.id.is_some()) {
                    a.set(e, s);
                    b.clear();
                } else {
                    b.set(e, s);
                }
            }
            Tab::Iso => self.iso_from.set(e, s),
            Tab::Meet => self.add_person(s),
            Tab::Closure => self.closures.toggle_station(s),
            Tab::Analysis => self.info_station = Some(s),
        }
    }

    fn station_tooltip(&self, ui: &mut Ui, s: usize) {
        let e = &self.loaded.engine;
        let st = &e.net.stations[s];
        ui.horizontal(|ui| {
            ui.label(RichText::new(&st.name).strong().size(15.0));
            for &(r, _) in &st.routes {
                widgets::route_chip(ui, e, r, false);
            }
        });
        ui.label(RichText::new(&st.pinyin).small().weak());
        if self.closures.stations.contains(&s) {
            ui.label(RichText::new("🚧 已关闭（列车通过不停车）").color(egui::Color32::from_rgb(220, 38, 38)));
        }
        match self.tab {
            Tab::Iso => {
                if let Some(Some(t)) = self.iso.as_ref().map(|v| v[s]) {
                    ui.label(format!("最快 {} 到达", metro_core::clock::fmt_duration(t)));
                }
            }
            Tab::Analysis => {
                let r = &e.report;
                ui.label(format!("介数中心性 {:.3} · 接近中心性 {:.3}", r.betweenness[s], r.closeness[s]));
            }
            Tab::Closure => {
                if let Some(imp) = &self.impact {
                    if imp.station_delay[s] > 0.0 {
                        ui.label(format!("由此出发平均多花 {:.1} 分钟", imp.station_delay[s] / 60.0));
                    }
                }
            }
            _ => {}
        }
        ui.label(RichText::new(format!("左键：{}", self.click_hint())).small().weak());
    }
}

impl eframe::App for MetroApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.recompute();
        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui, self.last_hovered));
        egui::Panel::left("left").resizable(true).default_size(360.0).size_range(300.0..=420.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(6.0);
                self.left_panel(ui);
                ui.add_space(12.0);
            });
        });
        egui::Panel::right("right").resizable(true).default_size(360.0).size_range(300.0..=440.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(6.0);
                self.right_panel(ui);
                ui.add_space(12.0);
            });
        });
        self.last_hovered = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.map_panel(ui)).inner;
        self.windows(ui);
    }
}

impl MetroApp {
    fn windows(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.show_notice {
            let msg = self.loaded.notice.clone().unwrap_or_default();
            let mut open = true;
            egui::Window::new("数据载入提示").open(&mut open).collapsible(false).default_width(420.0).show(&ctx, |ui| {
                widgets::notice(ui, 1, &msg);
                ui.label(RichText::new(format!("当前数据来源：{}", self.loaded.source)).small());
            });
            self.show_notice = open;
        }
        if self.show_about {
            let mut open = true;
            egui::Window::new("关于本系统").open(&mut open).default_width(560.0).show(&ctx, |ui| {
                tabs::about(ui, self.font_used.as_deref());
            });
            self.show_about = open;
        }
        if let Some((text, t0)) = &mut self.toast {
            let now = ctx.input(|i| i.time);
            if *t0 == 0.0 {
                *t0 = now;
            }
            if now - *t0 > 2.5 {
                self.toast = None;
            } else {
                let text = text.clone();
                egui::Area::new(egui::Id::unique("toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -48.0))
                    .show(&ctx, |ui| widgets::notice(ui, 0, &text));
                ctx.request_repaint();
            }
        }
    }

    /// 根据当前页构造地图叠加层
    fn overlay(&self) -> Overlay<'_> {
        tabs::overlay(self)
    }
}
