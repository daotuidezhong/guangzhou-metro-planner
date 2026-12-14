//! 出行标号、时间依赖代价模型与行程还原。
//!
//! ## 时间依赖（time-dependent）代价
//! 候车时间取决于“到站台的时刻”：高峰发车间隔短、平峰长；首班车前要等首班，
//! 末班车经过后就再也走不了。因此边权不是常数，而是到达时刻 τ 的函数。
//!
//! 期望上车时刻 D(τ) = min( τ + h(τ)/2 , 末班经过时刻 )，首班前取首班经过时刻。
//!
//! ### FIFO 修正（一个容易被忽视的破绽）
//! 若 7:29:59 到站（平峰间隔 6 分钟，期望 7:32:59 上车），而 7:30 到站（高峰 3 分钟，
//! 期望 7:31:30 上车）——**晚到反而早走**，违反 FIFO，Dijkstra 将不再正确。
//! 修正：乘客总可以在站台上多等一会儿，因此
//! D(τ) = min{ τ + h(τ)/2 , 每个之后的时段边界 B 的 B + h(B)/2 }，
//! 这样 D(τ) 单调不减，时间依赖 Dijkstra 重新变得精确。

use crate::model::Network;
use crate::transit::{TEdge, TKind, TNode, TransitGraph};
use std::collections::BTreeSet;

/// 封站 / 区间中断设置
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closures {
    /// 关闭的车站：不能进出、不能换乘，但列车可以通过
    pub stations: BTreeSet<usize>,
    /// 中断的区间：(线路, 区间序号)，双向都不能通行
    pub segments: BTreeSet<(usize, usize)>,
}

impl Closures {
    /// 是否没有任何封闭
    pub fn is_empty(&self) -> bool {
        self.stations.is_empty() && self.segments.is_empty()
    }

    /// 切换车站的封闭状态
    pub fn toggle_station(&mut self, s: usize) {
        if !self.stations.remove(&s) {
            self.stations.insert(s);
        }
    }

    /// 切换区间的中断状态
    pub fn toggle_segment(&mut self, r: usize, seg: usize) {
        if !self.segments.remove(&(r, seg)) {
            self.segments.insert((r, seg));
        }
    }
}

/// 优化目标
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Criterion {
    /// 时间最短（含候车、换乘步行）
    Time,
    /// 距离最短（题目基本要求）
    Distance,
    /// 换乘最少
    Transfers,
    /// 经过站数最少
    Stops,
}

impl Criterion {
    /// 中文名
    pub fn label(self) -> &'static str {
        match self {
            Self::Time => "时间最短",
            Self::Distance => "距离最短",
            Self::Transfers => "换乘最少",
            Self::Stops => "站数最少",
        }
    }

    /// 全部目标
    pub const ALL: [Criterion; 4] = [Self::Time, Self::Distance, Self::Transfers, Self::Stops];
}

/// 搜索标号：同时记录多个指标，再按目标组合成字典序键
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JLabel {
    /// 自出发起经过的秒数
    pub elapsed: u32,
    pub dist: u32,
    pub transfers: u16,
    pub stops: u16,
}

/// 按优化目标生成 **字典序键**：主目标相同则比较次目标，从而在多条
/// “同样最短”的路线中挑出更合理的一条（打破平局也是一种改进）。
pub fn key_of(c: Criterion, l: &JLabel) -> (u64, u64, u64) {
    let (t, d, x, s) = (l.elapsed as u64, l.dist as u64, l.transfers as u64, l.stops as u64);
    match c {
        Criterion::Time => (t, x, d),
        Criterion::Distance => (d, x, t),
        Criterion::Transfers => (x, t, d),
        Criterion::Stops => (s, t, x),
    }
}

/// 时间依赖代价模型
#[derive(Debug, Clone, Copy)]
pub struct TimeModel<'a> {
    pub net: &'a Network,
    /// 出发时刻（当天秒数）
    pub depart: u32,
    /// 是否考虑首末班车约束
    pub respect_service: bool,
    pub closures: &'a Closures,
}

impl<'a> TimeModel<'a> {
    /// 创建代价模型
    pub fn new(net: &'a Network, depart: u32, closures: &'a Closures) -> Self {
        Self { net, depart, respect_service: true, closures }
    }

    /// 在时刻 `clock` 到达线路 r 方向 dir 第 idx 站的站台，返回期望上车时刻。
    /// None 表示末班车已经开过。
    pub fn departure(&self, r: usize, dir: u8, idx: usize, clock: u32) -> Option<u32> {
        let (first, last) = self.net.service_window(r, dir, idx);
        if self.respect_service {
            if clock > last {
                return None;
            }
            if clock <= first {
                return Some(first);
            }
        }
        let mut best = clock + self.net.headway(r, clock) / 2;
        // FIFO 修正：考虑等到之后某个时段边界再上车
        for &(a, b) in &self.net.peaks {
            for boundary in [a, b] {
                if boundary > clock {
                    best = best.min(boundary + self.net.headway(r, boundary) / 2);
                }
            }
        }
        if self.respect_service {
            best = best.min(last);
        }
        Some(best)
    }

    /// 松弛一条边：由当前标号得到新标号；None 表示不可通行
    pub fn extend(&self, e: &TEdge, l: &JLabel) -> Option<JLabel> {
        let mut n = *l;
        let clock = self.depart + l.elapsed;
        match e.kind {
            TKind::Ride => {
                if self.closures.segments.contains(&(e.route, e.seg)) {
                    return None;
                }
                n.elapsed += e.base_s;
                n.dist += e.dist_m;
                n.stops += 1;
            }
            TKind::Board | TKind::Transfer => {
                if self.closures.stations.contains(&e.station) {
                    return None;
                }
                let at_platform = clock + e.base_s;
                let dep = self.departure(e.route, e.dir, e.idx, at_platform)?;
                n.elapsed = dep - self.depart;
                if e.kind == TKind::Transfer {
                    n.transfers += 1;
                }
            }
            TKind::Alight => {
                if self.closures.stations.contains(&e.station) {
                    return None;
                }
                n.elapsed += e.base_s;
            }
        }
        Some(n)
    }
}

/// 一段乘车
#[derive(Debug, Clone)]
pub struct Leg {
    pub route: usize,
    pub dir: u8,
    /// 本段依次经过的车站（含上下车站）
    pub stations: Vec<usize>,
    pub board_clock: u32,
    pub alight_clock: u32,
    /// 在站台的候车时间
    pub wait_s: u32,
    pub dist_m: u32,
    /// 距末班车的余量（秒）：上车时刻距本站末班车经过时刻还有多久
    pub last_train_margin_s: i64,
}

/// 一次换乘
#[derive(Debug, Clone)]
pub struct TransferStep {
    pub station: usize,
    pub from_route: usize,
    pub to_route: usize,
    pub walk_s: u32,
}

/// 完整行程
#[derive(Debug, Clone)]
pub struct Journey {
    pub origin: usize,
    pub dest: usize,
    pub depart_clock: u32,
    pub arrive_clock: u32,
    pub legs: Vec<Leg>,
    pub transfers: Vec<TransferStep>,
    pub total_s: u32,
    pub ride_s: u32,
    pub wait_s: u32,
    pub walk_s: u32,
    pub dist_m: u32,
    pub n_transfers: u32,
    pub n_stops: u32,
    /// 分层图中的边序列
    pub edges: Vec<usize>,
    /// 完整车站序列
    pub stations: Vec<usize>,
}

impl Journey {
    /// 行程“签名”：各段 (线路, 方向, 上车站, 下车站)，用于去重
    pub fn signature(&self) -> Vec<(usize, u8, usize, usize)> {
        self.legs
            .iter()
            .map(|l| (l.route, l.dir, l.stations[0], *l.stations.last().expect("段非空")))
            .collect()
    }

    /// 是否有某段距末班车不足 15 分钟
    pub fn near_last_train(&self) -> bool {
        self.legs.iter().any(|l| l.last_train_margin_s < 15 * 60)
    }

    /// 某目标下的指标值
    pub fn metric(&self, c: Criterion) -> u32 {
        match c {
            Criterion::Time => self.total_s,
            Criterion::Distance => self.dist_m,
            Criterion::Transfers => self.n_transfers,
            Criterion::Stops => self.n_stops,
        }
    }
}

/// 沿分层图的边序列重放代价模型，还原出可读的行程（分段、换乘、各时刻）
pub fn build_journey(tg: &TransitGraph, tm: &TimeModel, edges: &[usize]) -> Option<Journey> {
    let first = *edges.first()?;
    let last = *edges.last()?;
    let origin = tg.station_of(tg.g.edge(first).from);
    let dest = tg.station_of(tg.g.edge(last).to);
    let mut l = JLabel::default();
    let mut legs: Vec<Leg> = Vec::new();
    let mut transfers = Vec::new();
    let mut walk_s = 0;
    let mut wait_s = 0;
    for &eid in edges {
        let e = &tg.g.edge(eid).data;
        let nl = tm.extend(e, &l)?;
        match e.kind {
            TKind::Board | TKind::Transfer => {
                let w = nl.elapsed - l.elapsed - e.base_s;
                walk_s += e.base_s;
                wait_s += w;
                if e.kind == TKind::Transfer {
                    transfers.push(TransferStep {
                        station: e.station,
                        from_route: e.from_route,
                        to_route: e.route,
                        walk_s: e.base_s,
                    });
                }
                let board = tm.depart + nl.elapsed;
                let (_, last_pass) = tm.net.service_window(e.route, e.dir, e.idx);
                legs.push(Leg {
                    route: e.route,
                    dir: e.dir,
                    stations: vec![e.station],
                    board_clock: board,
                    alight_clock: board,
                    wait_s: w,
                    dist_m: 0,
                    last_train_margin_s: last_pass as i64 - board as i64,
                });
            }
            TKind::Ride => {
                let leg = legs.last_mut()?;
                let to = tg.station_of(tg.g.edge(eid).to);
                leg.stations.push(to);
                leg.dist_m += e.dist_m;
                leg.alight_clock = tm.depart + nl.elapsed;
            }
            TKind::Alight => walk_s += e.base_s,
        }
        l = nl;
    }
    let mut stations = Vec::new();
    for leg in &legs {
        for &s in &leg.stations {
            if stations.last() != Some(&s) {
                stations.push(s);
            }
        }
    }
    let total = l.elapsed;
    Some(Journey {
        origin,
        dest,
        depart_clock: tm.depart,
        arrive_clock: tm.depart + total,
        legs,
        transfers,
        total_s: total,
        ride_s: total - walk_s - wait_s,
        wait_s,
        walk_s,
        dist_m: l.dist,
        n_transfers: l.transfers as u32,
        n_stops: l.stops as u32,
        edges: edges.to_vec(),
        stations,
    })
}

/// 判断边序列是否是“合理行程”，用来过滤 Yen 算法偏离出来的怪路线：
/// 1. 站点简单：除在同一站内换乘外，不重复经过同一车站（不绕圈）；
/// 2. 不原地折腾：两条非乘车边（进站/换乘/出站）不能相邻，
///    例如“进站→换乘”“换乘→换乘”“换乘→出站”都等价于在站内白走一圈。
pub fn is_station_simple(tg: &TransitGraph, edges: &[usize]) -> bool {
    let mut seen = vec![false; tg.station_count()];
    let mut prev = usize::MAX;
    let mut prev_ride = true;
    for &eid in edges {
        let e = tg.g.edge(eid);
        let ride = e.data.kind == TKind::Ride;
        if !ride && !prev_ride {
            return false;
        }
        prev_ride = ride;
        let s = tg.station_of(e.to);
        let arrives = matches!(tg.nodes[e.to], TNode::Platform { .. } | TNode::HallOut(_));
        if arrives && s != prev {
            if seen[s] {
                return false;
            }
            seen[s] = true;
            prev = s;
        }
    }
    true
}
