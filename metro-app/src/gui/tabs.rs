//! 各功能页的左侧面板、右侧详情、地图叠加层，以及按需重算逻辑。

use super::map::{heat, Overlay};
use super::widgets::{badge_color, card, chip, notice, route_chip, section, time_input, StationInput};
use super::{fonts::ACCENT, Metric, MetroApp, Tab};
use crate::common::{journey_text, station_chain, steps, StepKind};
use eframe::egui::{self, Color32, RichText, Sense, Ui};
use metro_core::clock::{fmt_duration, fmt_hhmm};
use metro_core::lab::{benchmark, run_timed, Algo};
use metro_core::{Criterion, PlanError, Query};

const GREEN: Color32 = Color32::from_rgb(22, 163, 74);
const RED: Color32 = Color32::from_rgb(220, 38, 38);
const PEOPLE: [&str; 6] = ["A", "B", "C", "D", "E", "F"];
const PEOPLE_COLORS: [Color32; 6] = [
    Color32::from_rgb(37, 99, 235),
    Color32::from_rgb(219, 39, 119),
    Color32::from_rgb(5, 150, 105),
    Color32::from_rgb(217, 119, 6),
    Color32::from_rgb(124, 58, 237),
    Color32::from_rgb(8, 145, 178),
];

/// 等时圈色带：(上限分钟, 颜色)
const BANDS: [(u32, Color32); 7] = [
    (10, Color32::from_rgb(26, 152, 80)),
    (20, Color32::from_rgb(102, 189, 99)),
    (30, Color32::from_rgb(166, 217, 106)),
    (45, Color32::from_rgb(254, 224, 139)),
    (60, Color32::from_rgb(253, 174, 97)),
    (90, Color32::from_rgb(244, 109, 67)),
    (u32::MAX, Color32::from_rgb(215, 48, 39)),
];

fn band_color(secs: u32) -> Color32 {
    let m = secs.div_ceil(60);
    BANDS.iter().find(|(lim, _)| m <= *lim).map(|b| b.1).unwrap_or(BANDS[6].1)
}

fn km(m: u32) -> String {
    format!("{:.1} km", m as f64 / 1000.0)
}

impl MetroApp {
    /// 输入变化时重新计算（各项计算都在微秒~毫秒级，可直接在界面线程完成）
    pub(super) fn recompute(&mut self) {
        let e = &self.loaded.engine;
        match self.tab {
            Tab::Route => match (self.from.id, self.to.id) {
                (Some(o), Some(d)) => {
                    let key = (o, d, self.depart, self.closures.clone(), self.k_alt);
                    if self.rec_key.as_ref() != Some(&key) {
                        let q = Query { origin: o, dest: d, depart: self.depart, closures: &self.closures };
                        self.rec = Some(e.recommend(&q, (self.penalty_min * 60.0) as u32, self.k_alt));
                        self.rec_key = Some(key);
                        self.sel_plan = 0;
                    }
                }
                _ => {
                    self.rec = None;
                    self.rec_key = None;
                }
            },
            Tab::Iso => {
                if let Some(o) = self.iso_from.id {
                    let key = (o, self.depart, self.closures.clone());
                    if self.iso_key.as_ref() != Some(&key) {
                        self.iso = Some(e.isochrone(o, self.depart, &self.closures));
                        self.iso_key = Some(key);
                    }
                } else {
                    self.iso = None;
                    self.iso_key = None;
                }
            }
            Tab::Meet => {
                let ids: Vec<usize> = self.people.iter().filter_map(|p| p.id).collect();
                let key = (ids.clone(), self.meet_fair, self.depart, self.closures.clone(), self.meet_sel);
                if self.meet_key.as_ref() != Some(&key) {
                    let list_changed = self.meet_key.as_ref().is_none_or(|k| (&k.0, k.1, k.2, &k.3) != (&ids, self.meet_fair, self.depart, &self.closures));
                    if list_changed {
                        self.meet = if ids.len() >= 2 { e.meeting(&ids, self.depart, &self.closures, self.meet_fair) } else { Vec::new() };
                        self.meet_sel = 0;
                    }
                    self.meet_journeys.clear();
                    if let Some(c) = self.meet.get(self.meet_sel) {
                        for &p in &ids {
                            if p != c.station {
                                let q = Query { origin: p, dest: c.station, depart: self.depart, closures: &self.closures };
                                if let Ok((j, _)) = e.plan(&q, Criterion::Time) {
                                    self.meet_journeys.push(j);
                                }
                            }
                        }
                    }
                    self.meet_key = Some((ids, self.meet_fair, self.depart, self.closures.clone(), self.meet_sel));
                }
            }
            Tab::Closure => {
                if self.closures.is_empty() {
                    self.impact = None;
                    self.impact_key = None;
                } else if self.impact_key.as_ref() != Some(&self.closures) {
                    self.impact = Some(e.impact(&self.closures, 10 * 3600));
                    self.impact_key = Some(self.closures.clone());
                }
            }
            Tab::Lab => {
                if let (Some(s), Some(t)) = (self.lab_from.id, self.lab_to.id) {
                    if self.lab_key != Some((s, t)) {
                        self.lab_runs = Algo::ALL.iter().map(|&a| (a, run_timed(e, a, s, t, 50))).collect();
                        self.lab_key = Some((s, t));
                    }
                } else {
                    self.lab_runs.clear();
                    self.lab_key = None;
                }
            }
            Tab::Analysis => {}
        }
    }

    pub(super) fn left_panel(&mut self, ui: &mut Ui) {
        match self.tab {
            Tab::Route => self.route_left(ui),
            Tab::Iso => self.iso_left(ui),
            Tab::Meet => self.meet_left(ui),
            Tab::Closure => self.closure_left(ui),
            Tab::Analysis => self.analysis_left(ui),
            Tab::Lab => self.lab_left(ui),
        }
    }

    pub(super) fn right_panel(&mut self, ui: &mut Ui) {
        match self.tab {
            Tab::Route => self.route_right(ui),
            Tab::Iso => self.iso_right(ui),
            Tab::Meet => self.meet_right(ui),
            Tab::Closure => self.closure_right(ui),
            Tab::Analysis => self.analysis_right(ui),
            Tab::Lab => self.lab_right(ui),
        }
    }

    // ======================= 路线规划 =======================

    fn route_left(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "选择起点与终点");
        self.from.ui(ui, e, "起点", "站名/拼音/首字母，如 xl", GREEN);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            if ui.small_button("⇅ 交换起终点").clicked() {
                std::mem::swap(&mut self.from, &mut self.to);
            }
        });
        self.to.ui(ui, e, "终点", "如 机场北 / jcb", RED);
        ui.add_space(4.0);
        time_input(ui, &mut self.time_text, &mut self.depart);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("换乘厌恶度").strong());
            let r = ui.add(egui::Slider::new(&mut self.penalty_min, 0.0..=20.0).step_by(1.0).suffix(" 分钟/次"));
            if r.changed() {
                if let Some(Ok(rec)) = &mut self.rec {
                    rec.rerank((self.penalty_min * 60.0) as u32);
                    self.sel_plan = 0;
                }
            }
        });
        ui.label(RichText::new("每多换乘一次，视为多花这么多分钟；越大越偏向少换乘（拖动即时重排，无需重算）").small().weak());
        ui.horizontal(|ui| {
            ui.label(RichText::new("备选路线").strong());
            ui.add(egui::Slider::new(&mut self.k_alt, 0..=4).suffix(" 条（Yen K短路）"));
        });
        if !self.closures.is_empty() {
            notice(
                ui,
                1,
                &format!("🚧 当前有 {} 处封站/区间中断，规划已自动避开", self.closures.stations.len() + self.closures.segments.len()),
            );
        }
        ui.separator();
        let mut new_depart = None;
        match &self.rec {
            None => notice(ui, 0, "在上方输入站名，或直接在地图上点击车站：第一次点击设为起点，第二次设为终点。"),
            Some(Err(err)) => {
                notice(ui, 2, &format!("✖ {err}"));
                if *err == PlanError::NoService && ui.button("改为明早 06:30 出发").clicked() {
                    new_depart = Some(6 * 3600 + 1800);
                }
            }
            Some(Ok(rec)) => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("¥{}", rec.fare.yuan)).size(26.0).strong().color(ACCENT));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("单程票价").strong());
                        ui.label(RichText::new(format!("按两站最短里程 {} 计费", km(rec.fare.dist_m))).small().weak());
                    });
                });
                ui.label(
                    RichText::new(format!("共 {} 个方案，其中 Pareto 最优（时间×换乘）{} 个", rec.plans.len(), rec.pareto_count))
                        .small()
                        .weak(),
                );
                ui.add_space(4.0);
                for (i, p) in rec.plans.iter().enumerate() {
                    let j = &p.journey;
                    let resp = card(ui, i == self.sel_plan, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for b in &p.badges {
                                chip(ui, b.label(), badge_color(*b));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(fmt_duration(j.total_s)).size(21.0).strong());
                            ui.label(RichText::new(format!("{} → {}", fmt_hhmm(j.depart_clock), fmt_hhmm(j.arrive_clock))).weak());
                        });
                        ui.label(
                            RichText::new(format!(
                                "换乘 {} 次 · {} 站 · {} · 候车 {} · 步行 {}",
                                j.n_transfers,
                                j.n_stops,
                                km(j.dist_m),
                                fmt_duration(j.wait_s),
                                fmt_duration(j.walk_s)
                            ))
                            .small(),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for (k, leg) in j.legs.iter().enumerate() {
                                if k > 0 {
                                    ui.label(RichText::new("›").weak());
                                }
                                route_chip(ui, e, leg.route, false);
                            }
                        });
                    });
                    if resp.response.interact(Sense::click()).clicked() {
                        self.sel_plan = i;
                    }
                    ui.add_space(4.0);
                }
                egui::CollapsingHeader::new("算法运行统计").show(ui, |ui| {
                    for (name, st) in &rec.stats {
                        ui.label(
                            RichText::new(format!("{name}：出堆/标号 {} · 检查边 {} · {:.0} µs", st.settled, st.relaxed, st.micros))
                                .small(),
                        );
                    }
                });
            }
        }
        if let Some(t) = new_depart {
            self.depart = t;
            self.time_text = fmt_hhmm(t);
        }
    }

    fn route_right(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        let Some(Ok(rec)) = &self.rec else {
            section(ui, "使用说明");
            notice(ui, 0, "· 支持中文站名、全拼（gongyuanqian）、首字母（gyq），输错字也会给出纠错建议\n· 推荐结果同时给出：综合推荐 / 时间最短 / 换乘最少 / 距离最短 / 站数最少\n· 考虑高峰平峰发车间隔、换乘步行、首末班车\n· 右键地图上的车站可快速设置");
            return;
        };
        let Some(plan) = rec.plans.get(self.sel_plan) else { return };
        let j = &plan.journey;
        section(ui, "行程详情");
        ui.label(RichText::new(format!("{} → {}", e.net.name(j.origin), e.net.name(j.dest))).size(18.0).strong());
        ui.horizontal_wrapped(|ui| {
            for b in &plan.badges {
                chip(ui, b.label(), badge_color(*b));
            }
        });
        ui.label(
            RichText::new(format!(
                "全程 {} · {} 出发 · {} 到达",
                fmt_duration(j.total_s),
                fmt_hhmm(j.depart_clock),
                fmt_hhmm(j.arrive_clock)
            ))
            .strong(),
        );
        // 时间构成条
        let (w, h) = (ui.available_width(), 12.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
        let total = j.total_s.max(1) as f32;
        let parts = [
            (j.ride_s, Color32::from_rgb(14, 116, 144), "乘车"),
            (j.wait_s, Color32::from_rgb(245, 158, 11), "候车"),
            (j.walk_s, Color32::from_rgb(148, 163, 184), "步行"),
        ];
        let mut x = rect.left();
        for (s, c, _) in parts {
            let wpart = rect.width() * s as f32 / total;
            ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(wpart, h)), 2.0, c);
            x += wpart;
        }
        ui.horizontal(|ui| {
            for (s, c, name) in parts {
                chip(ui, &format!("{name} {}", fmt_duration(s)), c);
            }
        });
        ui.add_space(6.0);
        for step in steps(e, j) {
            if step.kind == StepKind::Warning {
                notice(ui, 1, &format!("⚠ {}：{}", step.title, step.detail));
                continue;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(fmt_hhmm(step.clock)).monospace().strong());
                match (step.kind, step.route) {
                    (StepKind::Ride, Some(r)) => route_chip(ui, e, r, true),
                    (StepKind::Transfer, _) => chip(ui, "换乘", Color32::from_rgb(100, 116, 139)),
                    (StepKind::Enter, _) => chip(ui, "进站", GREEN),
                    _ => chip(ui, "出站", RED),
                }
                ui.label(RichText::new(&step.title).strong());
            });
            ui.horizontal(|ui| {
                ui.add_space(52.0);
                ui.label(RichText::new(&step.detail).small().weak());
            });
            if step.kind == StepKind::Ride {
                ui.horizontal(|ui| {
                    ui.add_space(52.0);
                    egui::CollapsingHeader::new(RichText::new(format!("途经 {} 站", step.stations.len())).small())
                        .id_salt(("via", step.clock, step.stations[0]))
                        .show(ui, |ui| {
                            ui.label(RichText::new(station_chain(e, &step.stations, 99)).small());
                        });
                });
            }
            ui.add_space(3.0);
        }
        ui.add_space(4.0);
        if ui.button("📋 复制行程文字").clicked() {
            ui.ctx().copy_text(journey_text(e, j));
            self.toast = Some(("行程已复制到剪贴板".to_string(), 0.0));
        }
        // 与其他方案对比
        if rec.plans.len() > 1 {
            section(ui, "方案对比");
            for (i, p) in rec.plans.iter().enumerate() {
                if i == self.sel_plan {
                    continue;
                }
                let o = &p.journey;
                let dt = o.total_s as i64 - j.total_s as i64;
                let dx = o.n_transfers as i64 - j.n_transfers as i64;
                let dd = o.dist_m as i64 - j.dist_m as i64;
                let time = match (dt as f64 / 60.0).round() as i64 {
                    0 => "用时相当".to_string(),
                    m if m > 0 => format!("慢 {m} 分钟"),
                    m => format!("快 {} 分钟", -m),
                };
                let xfer = match dx {
                    0 => "换乘相同".to_string(),
                    x if x > 0 => format!("换乘多 {x} 次"),
                    x => format!("换乘少 {} 次", -x),
                };
                let dist = if dd.abs() < 50 {
                    "里程相同".to_string()
                } else {
                    format!("里程{} {:.1} km", if dd > 0 { "多" } else { "少" }, dd.abs() as f64 / 1000.0)
                };
                ui.label(RichText::new(format!("【{}】{time}，{xfer}，{dist}", p.badges[0].label())).small());
            }
        }
    }

    // ======================= 等时圈 =======================

    fn iso_left(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "等时圈（可达性分析）");
        ui.label(RichText::new("从一个车站出发，在给定时间内能到达哪些车站？对出发站运行一次不设终点的时间依赖 Dijkstra，得到到全网的最早到达时间。").small().weak());
        self.iso_from.ui(ui, e, "出发站", "如 公园前", GREEN);
        time_input(ui, &mut self.time_text, &mut self.depart);
        ui.horizontal(|ui| {
            ui.label(RichText::new("时间上限").strong());
            ui.add(egui::Slider::new(&mut self.iso_max, 10.0..=120.0).step_by(5.0).suffix(" 分钟"));
        });
        if let Some(times) = &self.iso {
            ui.separator();
            let mut prev = 0;
            for (lim, c) in BANDS {
                let cnt = times.iter().filter(|t| t.is_some_and(|t| t > prev * 60 && t <= lim.saturating_mul(60))).count();
                ui.horizontal(|ui| {
                    let label = if lim == u32::MAX { format!("{prev} 分钟以上") } else { format!("{prev}～{lim} 分钟") };
                    chip(ui, &label, c);
                    ui.label(format!("{cnt} 站"));
                });
                prev = lim;
            }
            let within = times.iter().filter(|t| t.is_some_and(|t| t <= self.iso_max as u32 * 60)).count();
            notice(ui, 0, &format!("{:.0} 分钟内可到达 {} 个车站（含出发站）", self.iso_max, within));
            let unreachable = times.iter().filter(|t| t.is_none()).count();
            if unreachable > 0 {
                notice(ui, 1, &format!("{unreachable} 个车站当前不可达（封站或末班车已过）"));
            }
        }
    }

    fn iso_right(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "到达时间一览");
        let Some(times) = &self.iso else { return };
        let mut v: Vec<(u32, usize)> = times.iter().enumerate().filter_map(|(i, t)| t.map(|t| (t, i))).collect();
        v.sort();
        let mut pick = None;
        egui::Grid::new("iso_grid").striped(true).num_columns(3).show(ui, |ui| {
            for (t, s) in v.into_iter().filter(|(t, _)| *t <= self.iso_max as u32 * 60) {
                chip(ui, &format!("{:>3} 分", t.div_ceil(60)), band_color(t));
                if ui.link(e.net.name(s)).on_hover_text("规划到此站的路线").clicked() {
                    pick = Some(s);
                }
                ui.horizontal(|ui| {
                    for &(r, _) in &e.net.stations[s].routes {
                        route_chip(ui, e, r, true);
                    }
                });
                ui.end_row();
            }
        });
        if let Some(s) = pick {
            if let Some(o) = self.iso_from.id {
                self.from.set(e, o);
                self.to.set(e, s);
                self.tab = Tab::Route;
            }
        }
    }

    // ======================= 聚会地点 =======================

    fn meet_left(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "聚会地点推荐");
        ui.label(RichText::new("几位朋友分别从不同车站出发，在哪一站碰头最合适？对每个人各跑一次全网 Dijkstra，再在所有车站中按目标挑选。").small().weak());
        let mut remove = None;
        for (i, p) in self.people.iter_mut().enumerate() {
            if p.ui_ex(ui, e, &format!("成员 {}", PEOPLE[i]), "所在车站", PEOPLE_COLORS[i], true).1 {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            self.people.remove(i);
        }
        if self.people.len() < 6 && ui.button("➕ 添加成员").clicked() {
            self.people.push(StationInput::default());
        }
        ui.add_space(4.0);
        time_input(ui, &mut self.time_text, &mut self.depart);
        ui.label(RichText::new("优化目标").strong());
        ui.radio_value(&mut self.meet_fair, true, "公平优先：让最晚到的人尽早到（min-max）");
        ui.radio_value(&mut self.meet_fair, false, "效率优先：所有人总时间最少（min-sum）");
        if self.people.iter().filter(|p| p.id.is_some()).count() < 2 {
            notice(ui, 0, "至少需要两位成员。也可以在地图上点击车站直接添加。");
        }
    }

    fn meet_right(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "推荐的聚会车站");
        let ids: Vec<usize> = self.people.iter().filter_map(|p| p.id).collect();
        let mut sel = None;
        for (k, c) in self.meet.iter().enumerate() {
            let resp = card(ui, k == self.meet_sel, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}. {}", k + 1, e.net.name(c.station))).size(16.0).strong());
                    for &(r, _) in &e.net.stations[c.station].routes {
                        route_chip(ui, e, r, true);
                    }
                });
                ui.label(RichText::new(format!("最晚到达 {} · 合计 {}", fmt_duration(c.max_s), fmt_duration(c.sum_s))).small());
                ui.horizontal_wrapped(|ui| {
                    for (i, t) in c.times.iter().enumerate() {
                        chip(ui, &format!("{} {}", PEOPLE[i.min(5)], fmt_duration(*t)), PEOPLE_COLORS[i.min(5)]);
                    }
                });
            });
            if resp.response.interact(Sense::click()).clicked() {
                sel = Some(k);
            }
            ui.add_space(3.0);
        }
        if let Some(k) = sel {
            self.meet_sel = k;
        }
        if self.meet.is_empty() && ids.len() >= 2 {
            notice(ui, 1, "没有所有成员都能到达的车站（请检查封站设置或出发时刻）");
        }
    }

    // ======================= 封站模拟 =======================

    fn closure_left(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "封站 / 区间中断模拟");
        notice(ui, 0, "在地图上点击车站：关闭/恢复该站（列车通过不停车，不能进出与换乘）\n点击两站之间的线路：中断/恢复该区间（列车无法通行）");
        ui.label(RichText::new("快速场景").strong());
        let mut scenario: Option<Vec<(&str, Option<&str>)>> = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("体育西路封站").clicked() {
                scenario = Some(vec![("体育西路", None)]);
            }
            if ui.button("公园前封站").clicked() {
                scenario = Some(vec![("公园前", None)]);
            }
            if ui.button("嘉禾望岗封站").clicked() {
                scenario = Some(vec![("嘉禾望岗", None)]);
            }
            if ui.button("杨箕—体育西路中断").clicked() {
                scenario = Some(vec![("杨箕", Some("体育西路"))]);
            }
            if ui.button("机场南—机场北中断").clicked() {
                scenario = Some(vec![("机场南", Some("机场北"))]);
            }
        });
        if let Some(list) = scenario {
            self.closures = Default::default();
            for (a, b) in list {
                match (e.net.station_id(a), b.and_then(|b| e.net.station_id(b))) {
                    (Some(x), Some(y)) => {
                        if let Some((r, k)) = e.net.segment_between(x, y) {
                            self.closures.toggle_segment(r, k);
                        }
                    }
                    (Some(x), None) => self.closures.toggle_station(x),
                    _ => {}
                }
            }
        }
        ui.separator();
        ui.label(RichText::new("当前封闭").strong());
        if self.closures.is_empty() {
            ui.label(RichText::new("（无）").weak());
        }
        let mut drop_station = None;
        let mut drop_seg = None;
        for &s in &self.closures.stations {
            ui.horizontal(|ui| {
                chip(ui, "封站", RED);
                ui.label(e.net.name(s));
                if ui.small_button("✖").clicked() {
                    drop_station = Some(s);
                }
            });
        }
        for &(r, k) in &self.closures.segments {
            let route = &e.net.routes[r];
            ui.horizontal(|ui| {
                chip(ui, "中断", Color32::from_rgb(120, 113, 108));
                route_chip(ui, e, r, true);
                ui.label(format!("{} — {}", e.net.name(route.stations[k]), e.net.name(route.stations[k + 1])));
                if ui.small_button("✖").clicked() {
                    drop_seg = Some((r, k));
                }
            });
        }
        if let Some(s) = drop_station {
            self.closures.toggle_station(s);
        }
        if let Some((r, k)) = drop_seg {
            self.closures.toggle_segment(r, k);
        }
        if !self.closures.is_empty() && ui.button("🗑 全部恢复").clicked() {
            self.closures = Default::default();
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new("说明：封闭设置对“路线规划 / 等时圈 / 聚会地点”全部生效。普通站点图无法表达“列车通过但不停车”，这正是换乘分层图的优势。")
                .small()
                .weak(),
        );
    }

    fn closure_right(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "影响评估（全网 OD 对比）");
        let Some(r) = &self.impact else {
            notice(ui, 0, "设置封闭后，这里会对全网所有起终点对比较封闭前后的最短时间（平峰 10:00），地图上按“由此出发的平均延误”着色。");
            return;
        };
        egui::Grid::new("impact").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
            ui.label("统计的起终点对");
            ui.label(RichText::new(format!("{}", r.pairs)).strong());
            ui.end_row();
            ui.label("起/终点被关闭");
            ui.label(format!("{}", r.closed_pairs));
            ui.end_row();
            ui.label("变为不可达");
            ui.label(RichText::new(format!("{}", r.unreachable)).strong().color(if r.unreachable > 0 { RED } else { GREEN }));
            ui.end_row();
            ui.label("出行变慢");
            ui.label(RichText::new(format!("{}", r.delayed)).strong());
            ui.end_row();
            ui.label("变慢者平均多花");
            ui.label(fmt_duration(r.avg_delay_s as u32));
            ui.end_row();
        });
        let mut goto = None;
        if let Some((o, d, x)) = r.max_delay {
            ui.add_space(4.0);
            notice(ui, 1, &format!("影响最大：{} → {}，多花 {}", e.net.name(o), e.net.name(d), fmt_duration(x)));
            if ui.button("查看这条绕行路线").clicked() {
                goto = Some((o, d));
            }
        }
        if !r.unreachable_examples.is_empty() {
            section(ui, "不可达示例");
            for (o, d) in &r.unreachable_examples {
                ui.label(format!("{} ↔ {}", e.net.name(*o), e.net.name(*d)));
            }
        }
        let mut worst: Vec<(f64, usize)> = r.station_delay.iter().enumerate().map(|(i, d)| (*d, i)).filter(|x| x.0 > 0.0).collect();
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        if !worst.is_empty() {
            section(ui, "受影响最大的出发站");
            for (d, s) in worst.into_iter().take(8) {
                ui.label(format!("{}：平均多花 {:.1} 分钟", e.net.name(s), d / 60.0));
            }
        }
        if let Some((o, d)) = goto {
            self.from.set(e, o);
            self.to.set(e, d);
            self.tab = Tab::Route;
        }
    }

    // ======================= 网络分析 =======================

    fn analysis_left(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        let r = &e.report;
        section(ui, "路网概况");
        egui::Grid::new("stats").num_columns(2).spacing([16.0, 5.0]).striped(true).show(ui, |ui| {
            let rows = [
                ("车站 / 换乘站", format!("{} / {}", r.n_stations, e.net.interchange_count())),
                ("区间 / 运营交路", format!("{} / {}", r.n_segments, e.net.routes.len())),
                ("线网总长", km(e.net.total_length_m())),
                ("连通分量（并查集）", format!("{}", r.components)),
                (
                    "直径（最远两站）",
                    format!("{} ↔ {} {}", e.net.name(r.diameter.1), e.net.name(r.diameter.2), km(r.diameter.0 as u32)),
                ),
                (
                    "图中心（离心率最小）",
                    format!(
                        "{}（{}）",
                        r.center.iter().map(|&c| e.net.name(c)).collect::<Vec<_>>().join("、"),
                        km(r.radius as u32)
                    ),
                ),
                ("平均站间最短距离", format!("{:.2} km", r.avg_dist / 1000.0)),
                ("割点 / 桥（Tarjan）", format!("{} / {}", r.articulation.len(), r.bridges.len())),
                ("分析耗时", format!("{:.1} ms", r.micros / 1000.0)),
            ];
            for (k, v) in rows {
                ui.label(k);
                ui.label(RichText::new(v).strong());
                ui.end_row();
            }
        });
        section(ui, "地图着色指标");
        ui.radio_value(&mut self.metric, Metric::Betweenness, "介数中心性（Brandes）——经过该站的最短路比例");
        ui.radio_value(&mut self.metric, Metric::Closeness, "接近中心性——到全网平均有多近");
        ui.radio_value(&mut self.metric, Metric::Cut, "割点与桥（Tarjan）——一旦中断就会分割路网");
        let (vals, title): (&Vec<f64>, &str) = match self.metric {
            Metric::Closeness => (&r.closeness, "接近中心性 Top 10"),
            _ => (&r.betweenness, "介数中心性 Top 10"),
        };
        if self.metric == Metric::Cut {
            section(ui, "割点（红圈）");
            let names: Vec<&str> = r.articulation.iter().map(|&s| e.net.name(s)).collect();
            ui.label(RichText::new(names.join("、")).small());
            ui.label(
                RichText::new("位于“1号线—3号线北延段—2号线”大环上的车站不是割点：任一站中断都还能绕行。支线上的区间几乎都是桥（红线）。")
                    .small()
                    .weak(),
            );
        } else {
            section(ui, title);
            let mut order: Vec<usize> = (0..vals.len()).collect();
            order.sort_by(|&a, &b| vals[b].total_cmp(&vals[a]));
            let max = vals[order[0]].max(1e-9);
            let mut pick = None;
            egui::Grid::new("top10").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                for &s in order.iter().take(10) {
                    if ui.link(e.net.name(s)).clicked() {
                        pick = Some(s);
                    }
                    let w = 140.0 * (vals[s] / max) as f32;
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(140.0, 10.0), Sense::hover());
                    let bar = egui::Rect::from_min_size(rect.min, egui::vec2(w, 10.0));
                    ui.painter().rect_filled(bar, 2.0, heat((vals[s] / max) as f32));
                    ui.label(RichText::new(format!("{:.3}", vals[s])).small());
                    ui.end_row();
                }
            });
            if let Some(s) = pick {
                self.info_station = Some(s);
            }
        }
    }

    fn analysis_right(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "车站信息");
        let Some(s) = self.info_station else {
            notice(ui, 0, "点击地图上的车站查看：所属线路、各方向首末班车、中心性指标等。");
            return;
        };
        let st = &e.net.stations[s];
        ui.horizontal(|ui| {
            ui.label(RichText::new(&st.name).size(20.0).strong());
            if st.is_interchange() {
                chip(ui, "换乘站", ACCENT);
            }
        });
        ui.label(RichText::new(&st.pinyin).weak());
        for &(r, idx) in &st.routes {
            let route = &e.net.routes[r];
            ui.horizontal(|ui| {
                route_chip(ui, e, r, false);
                ui.label(RichText::new(format!("第 {} 站 / 共 {} 站", idx + 1, route.stations.len())).small());
            });
            for dir in 0..2u8 {
                let can = if dir == 0 { idx + 1 < route.stations.len() } else { idx > 0 };
                if can {
                    let (f, l) = e.net.service_window(r, dir, idx);
                    ui.label(
                        RichText::new(format!("    {}：首班 {} · 末班 {}", e.net.direction_text(r, dir), fmt_hhmm(f), fmt_hhmm(l)))
                            .small(),
                    );
                }
            }
        }
        let rep = &e.report;
        let rank = |v: &Vec<f64>| {
            let mut o: Vec<usize> = (0..v.len()).collect();
            o.sort_by(|&a, &b| v[b].total_cmp(&v[a]));
            o.iter().position(|&x| x == s).unwrap_or(0) + 1
        };
        section(ui, "网络指标");
        egui::Grid::new("st_metrics").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
            ui.label("介数中心性");
            ui.label(format!("{:.3}（第 {} 名）", rep.betweenness[s], rank(&rep.betweenness)));
            ui.end_row();
            ui.label("接近中心性");
            ui.label(format!("{:.3}（第 {} 名）", rep.closeness[s], rank(&rep.closeness)));
            ui.end_row();
            ui.label("离心率");
            ui.label(km(rep.eccentricity[s] as u32));
            ui.end_row();
            ui.label("度（相邻车站数）");
            ui.label(format!("{}", rep.degree[s]));
            ui.end_row();
            ui.label("是否割点");
            ui.label(if rep.articulation.contains(&s) { "是：完全中断会分割路网" } else { "否：中断后仍可绕行" });
            ui.end_row();
        });
    }

    // ======================= 算法实验室 =======================

    fn lab_left(&mut self, ui: &mut Ui) {
        let e = &self.loaded.engine;
        section(ui, "算法实验室");
        ui.label(RichText::new("在题目要求的“站点带权无向图”上，对比不同最短路算法的结果与搜索空间。蓝色光晕 = 被搜索过的车站，颜色越深越早出堆。").small().weak());
        self.lab_from.ui(ui, e, "起点", "如 西塱", GREEN);
        self.lab_to.ui(ui, e, "终点", "如 机场北", RED);
        ui.separator();
        ui.label(RichText::new("在地图上显示哪种算法的搜索空间：").strong());
        for a in Algo::ALL {
            ui.radio_value(&mut self.lab_algo, a, a.label());
        }
        if !self.lab_runs.is_empty() {
            section(ui, "单次对比");
            egui::Grid::new("lab").striped(true).num_columns(5).spacing([10.0, 4.0]).show(ui, |ui| {
                for h in ["算法", "结果", "出堆", "检查边", "µs"] {
                    ui.label(RichText::new(h).strong().small());
                }
                ui.end_row();
                for (a, r) in &self.lab_runs {
                    ui.label(RichText::new(a.short()).small());
                    let cost = match (a, r.cost) {
                        (_, None) => "不可达".to_string(),
                        (Algo::Bfs, Some(c)) => format!("{c} 站"),
                        (_, Some(c)) => format!("{:.2} km", c as f64 / 1000.0),
                    };
                    ui.label(RichText::new(cost).small());
                    ui.label(RichText::new(format!("{}", r.stats.settled)).small());
                    ui.label(RichText::new(format!("{}", r.stats.relaxed)).small());
                    ui.label(RichText::new(format!("{:.1}", r.stats.micros)).small());
                    ui.end_row();
                }
            });
        }
        ui.add_space(6.0);
        if ui.button("▶ 全网对拍：所有站对 × 全部算法").clicked() {
            self.bench = Some(benchmark(e));
        }
        if let Some(rows) = &self.bench {
            ui.label(RichText::new(format!("共 {} 个有序站对，结果与 Floyd 逐一比对：", rows[0].pairs)).small());
            let max = rows.iter().map(|r| r.avg_relaxed).fold(1.0, f64::max);
            for r in rows {
                ui.horizontal(|ui| {
                    ui.add_sized([92.0, 16.0], egui::Label::new(RichText::new(r.algo.short()).small()));
                    let w = 120.0 * (r.avg_relaxed / max) as f32;
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 10.0), Sense::hover());
                    ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(w.max(1.0), 10.0)), 2.0, ACCENT);
                    ui.label(
                        RichText::new(format!(
                            "检查边 {:.1} · 出堆 {:.1} · {:.2}ms · {}",
                            r.avg_relaxed,
                            r.avg_settled,
                            r.total_us / 1000.0,
                            if r.mismatches == 0 { "✔ 全部一致".to_string() } else { format!("✖ {} 处不一致", r.mismatches) }
                        ))
                        .small(),
                    );
                });
            }
        }
    }

    fn lab_right(&mut self, ui: &mut Ui) {
        section(ui, self.lab_algo.label());
        let (what, why) = algo_text(self.lab_algo);
        ui.label(RichText::new("原理").strong());
        ui.label(RichText::new(what).small());
        ui.add_space(4.0);
        ui.label(RichText::new("破绽与改进").strong());
        ui.label(RichText::new(why).small());
        if let Some((_, r)) = self.lab_runs.iter().find(|(a, _)| *a == self.lab_algo) {
            ui.add_space(6.0);
            let e = &self.loaded.engine;
            notice(
                ui,
                0,
                &format!("本次搜索了 {} 个车站，路径：{}", r.explored.len(), station_chain(e, &r.nodes, 12)),
            );
        }
    }
}

/// 算法说明（原理, 破绽与改进）
fn algo_text(a: Algo) -> (&'static str, &'static str) {
    match a {
        Algo::Matrix => (
            "教材写法：邻接矩阵存图，每轮线性扫描 n 个顶点找出距离最小者，再用整行矩阵松弛。时间 O(n²)，空间 O(n²)。",
            "地铁图非常稀疏（每站平均只有约 2 个邻站），矩阵绝大部分是 ∞，每次松弛都要扫一整行——全网对拍中它“检查边”的次数是邻接表版本的 30 倍以上。",
        ),
        Algo::Heap => (
            "压缩邻接表（CSR）+ 手写索引二叉堆：堆中保存“顶点→位置”索引，距离变小时原地上浮（decrease-key），每个顶点在堆中至多出现一次；弹出终点即提前结束。O((n+m) log n)。",
            "相比 STL priority_queue 的“懒删除”，堆规模恒 ≤ n；CSR 让同一顶点的边在内存中连续，遍历更快。它仍是“向四面八方均匀扩散”，会搜索许多背离终点的车站。",
        ),
        Algo::Bidirectional => (
            "从起点和终点同时做 Dijkstra，每次扩展堆顶较小的一侧；当两侧堆顶之和 ≥ 当前最优 μ 时即可停止。",
            "两个半径为 r/2 的“圆”面积之和约为一个半径 r 的圆的一半，因此搜索空间明显缩小，且不需要任何预处理。",
        ),
        Algo::Alt => (
            "A* 搜索 + ALT 启发函数：预先选 4 个“地标”（最远点选取法，落在线网末端），算好地标到各站的距离；由三角不等式 h(v)=max|d(L,t)−d(L,v)| 得到到终点距离的下界。",
            "示意图坐标与真实距离不成比例，无法用直线距离做启发；ALT 只依赖图本身的距离，保证可采纳且一致，结果与 Dijkstra 完全相同，但只搜索“朝向终点”的少量车站——平均出堆数约为 Dijkstra 的 1/3。",
        ),
        Algo::Bfs => (
            "广度优先搜索（手写环形队列）：无权图上第一次到达即为最少边数，即“经过站数最少”。O(n+m)。",
            "站数最少 ≠ 距离最短 ≠ 时间最短。在出行规划中，“站数最少”在换乘分层图上以字典序（站数, 时间）求解，同样站数时取更快者。",
        ),
        Algo::Floyd => (
            "动态规划：dist[i][j] = min(dist[i][j], dist[i][k] + dist[k][j])，一次 O(n³) 求出全部站对最短路，之后 O(1) 查表。",
            "66 站的 O(n³) 只需不到 1 毫秒，适合预计算：本系统用它计算票价（按最短里程计费）、做网络分析（直径、中心、离心率），并作为对拍其他算法正确性的“标准答案”。",
        ),
    }
}

/// 构造地图叠加层
pub(super) fn overlay(app: &MetroApp) -> Overlay<'_> {
    let e = &app.loaded.engine;
    let n = e.net.stations.len();
    let mut ov = Overlay::default();
    let pin = |ov: &mut Overlay, inp: &StationInput, text: &str, c: Color32| {
        if let Some(s) = inp.id {
            ov.markers.push((s, text.to_string(), c));
        }
    };
    match app.tab {
        Tab::Route => {
            if let Some(Ok(rec)) = &app.rec {
                ov.journeys = rec.plans.iter().map(|p| &p.journey).collect();
                ov.primary = Some(app.sel_plan.min(rec.plans.len().saturating_sub(1)));
                ov.dim = true;
            }
            pin(&mut ov, &app.from, "起", GREEN);
            pin(&mut ov, &app.to, "终", RED);
        }
        Tab::Iso => {
            if let Some(times) = &app.iso {
                let max = app.iso_max as u32 * 60;
                ov.station_fill = Some(times.iter().map(|t| t.filter(|&t| t <= max).map(band_color)).collect());
                ov.sublabels =
                    Some(times.iter().map(|t| t.filter(|&t| t <= max && t > 0).map(|t| format!("{}′", t.div_ceil(60)))).collect());
                ov.legend_title = "到达时间（分钟）".to_string();
                let mut prev = 0;
                for (lim, c) in BANDS {
                    if prev * 60 >= max {
                        break;
                    }
                    ov.legend.push((c, if lim == u32::MAX { format!("> {prev}") } else { format!("{prev}～{lim}") }));
                    prev = lim;
                }
            }
            pin(&mut ov, &app.iso_from, "起", GREEN);
        }
        Tab::Meet => {
            for (i, p) in app.people.iter().enumerate() {
                pin(&mut ov, p, PEOPLE[i.min(5)], PEOPLE_COLORS[i.min(5)]);
            }
            if let Some(c) = app.meet.get(app.meet_sel) {
                ov.markers.push((c.station, "★".to_string(), Color32::from_rgb(234, 179, 8)));
            }
            ov.journeys = app.meet_journeys.iter().collect();
            ov.bold_all = true;
            ov.dim = !ov.journeys.is_empty();
        }
        Tab::Closure => {
            if let Some(imp) = &app.impact {
                let max = imp.station_delay.iter().cloned().fold(0.0, f64::max);
                if max > 0.0 {
                    ov.station_fill =
                        Some(imp.station_delay.iter().map(|&d| (d > 0.0).then(|| heat((d / max) as f32))).collect());
                    ov.legend_title = "由此出发的平均延误".to_string();
                    ov.legend.push((heat(0.1), "较小".to_string()));
                    ov.legend.push((heat(0.55), "中等".to_string()));
                    ov.legend.push((heat(1.0), format!("最大 {:.1} 分钟", max / 60.0)));
                }
            }
        }
        Tab::Analysis => {
            let r = &e.report;
            match app.metric {
                Metric::Betweenness | Metric::Closeness => {
                    let v = if app.metric == Metric::Betweenness { &r.betweenness } else { &r.closeness };
                    let (lo, hi) = v.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
                    let norm: Vec<f32> = v.iter().map(|&x| ((x - lo) / (hi - lo).max(1e-9)) as f32).collect();
                    ov.station_fill = Some(norm.iter().map(|&t| Some(heat(t))).collect());
                    if app.metric == Metric::Betweenness {
                        ov.station_scale = Some(norm.iter().map(|&t| 1.0 + 1.8 * t).collect());
                    }
                    ov.legend_title = if app.metric == Metric::Betweenness { "介数中心性" } else { "接近中心性" }.to_string();
                    ov.legend.push((heat(0.0), "低".to_string()));
                    ov.legend.push((heat(0.5), "中".to_string()));
                    ov.legend.push((heat(1.0), "高".to_string()));
                }
                Metric::Cut => {
                    for &s in &r.articulation {
                        ov.rings.push((s, RED));
                    }
                    for &(uid, a, b) in &r.bridges {
                        let _ = uid;
                        if let Some((rt, k)) = e.net.segment_between(a, b) {
                            ov.seg_highlight.push((rt, k, RED));
                        }
                    }
                    ov.legend_title = "Tarjan 分析".to_string();
                    ov.legend.push((RED, format!("割点 {} / 桥 {}", r.articulation.len(), r.bridges.len())));
                }
            }
            if let Some(s) = app.info_station {
                ov.markers.push((s, "i".to_string(), ACCENT));
            }
        }
        Tab::Lab => {
            if let Some((_, r)) = app.lab_runs.iter().find(|(a, _)| *a == app.lab_algo) {
                ov.explored = r.explored.clone();
                ov.lab_path = r.nodes.clone();
                ov.legend_title = format!("搜索了 {} / {} 站", r.explored.len(), n);
                ov.legend.push((Color32::from_rgb(59, 130, 246), "被搜索的车站".to_string()));
                ov.legend.push((Color32::from_rgb(124, 58, 237), "最短路径".to_string()));
            }
            pin(&mut ov, &app.lab_from, "起", GREEN);
            pin(&mut ov, &app.lab_to, "终", RED);
        }
    }
    ov
}

/// “关于”窗口
pub(super) fn about(ui: &mut Ui, font: Option<&str>) {
    ui.label(RichText::new("广州地铁路线规划系统").size(18.0).strong());
    ui.label("《数据结构与算法》综合实验 3 · Rust 实现");
    ui.separator();
    let items = [
        ("基本要求", "带权无向图（66 站、67 区间）存于文本文件，启动自动读取建图；输入两站给出距离最短路线与长度；不可达时给出提示。"),
        ("零依赖算法库", "metro-core 不依赖任何第三方库：索引堆、CSR 邻接表、环形队列、Trie、并查集与全部图算法均为手写，共 30 余个单元/集成测试全网对拍。"),
        ("改进① 换乘分层图", "按（车站, 线路, 方向）拆点，换乘成为显式的边：能计算真实耗时、换乘次数，并表达“封站但列车可通过”。"),
        ("改进② 时间依赖", "高峰/平峰发车间隔不同、首末班车约束；并对候车函数做 FIFO 修正，保证时间依赖 Dijkstra 的正确性。"),
        ("改进③ 多目标", "Pareto 标号算法一次求出“时间×换乘”全部最优折中方案；拖动换乘厌恶度即时重排（加权和最优解必在 Pareto 前沿上）。"),
        ("改进④ 加速", "双向 Dijkstra、ALT 启发式 A*（地标 + 三角不等式），平均搜索空间降至约 1/3。"),
        ("附加功能", "Yen K 短路备选路线、计程票价、等时圈、聚会地点（min-max/min-sum）、封站模拟与影响评估、网络分析（Brandes 介数、Tarjan 割点与桥、图中心）、拼音/首字母/纠错检索、终端版。"),
    ];
    egui::Grid::new("about").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
        for (k, v) in items {
            ui.label(RichText::new(k).strong().color(ACCENT));
            ui.add(egui::Label::new(v).wrap());
            ui.end_row();
        }
    });
    ui.separator();
    ui.label(RichText::new(format!("界面字体：{}", font.unwrap_or("系统回退字体"))).small().weak());
    ui.label(RichText::new("数据文件：程序目录下 data/guangzhou.metro，可用记事本修改后点击“重新载入数据”。").small().weak());
}
