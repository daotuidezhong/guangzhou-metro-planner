//! 规划引擎：把路网、两种图结构与全部算法组装成面向界面的高层接口。

use crate::analysis::{analyze, NetworkReport, SEdge};
use crate::fare::{guangzhou_fare, Fare};
use crate::graph::{Csr, Edge};
use crate::journey::{build_journey, key_of, Closures, Criterion, JLabel, Journey, TimeModel};
use crate::model::Network;
use crate::parser::{parse_network, ParseError};
use crate::pareto::pareto_search;
use crate::search::SearchIndex;
use crate::shortest::{dijkstra, floyd, zero_one_bfs, Floyd, Landmarks, Stats, INF};
use crate::transit::{TKind, TransitGraph};
use crate::yen::k_shortest;
use std::fmt;

/// 一次查询
#[derive(Debug, Clone, Copy)]
pub struct Query<'a> {
    pub origin: usize,
    pub dest: usize,
    /// 出发时刻（当天秒数）
    pub depart: u32,
    pub closures: &'a Closures,
}

/// 规划失败的原因
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    SameStation,
    /// 起点或终点车站已关闭
    StationClosed(String),
    /// 线路存在，但此刻已没有列车（末班车已过）
    NoService,
    /// 两站不可达；by_closure 表示是否由封站/中断造成
    Unreachable { by_closure: bool },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SameStation => write!(f, "起点与终点相同，无需乘车"),
            Self::StationClosed(s) => write!(f, "车站“{s}”已关闭，无法在此进出站"),
            Self::NoService => write!(f, "末班车已过：此刻出发已没有能到达终点的列车，请调整为首班车（06:00）之后出发"),
            Self::Unreachable { by_closure: true } => {
                write!(f, "两景点不可达：受封站 / 区间中断影响，两站之间已没有可通行的线路")
            }
            Self::Unreachable { by_closure: false } => write!(f, "两景点不可达：两站之间没有任何线路相连"),
        }
    }
}

/// 方案标签
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Badge {
    Recommended,
    Fastest,
    FewestTransfers,
    Shortest,
    FewestStops,
    Alternative,
}

impl Badge {
    /// 中文名
    pub fn label(self) -> &'static str {
        match self {
            Self::Recommended => "综合推荐",
            Self::Fastest => "时间最短",
            Self::FewestTransfers => "换乘最少",
            Self::Shortest => "距离最短",
            Self::FewestStops => "站数最少",
            Self::Alternative => "备选路线",
        }
    }
}

/// 推荐结果中的一个方案
#[derive(Debug, Clone)]
pub struct Plan {
    pub journey: Journey,
    pub badges: Vec<Badge>,
    /// 广义代价 = 时间 + 换乘惩罚 × 换乘次数（秒）
    pub score_s: u32,
}

/// 推荐结果
#[derive(Debug, Clone)]
pub struct Recommendation {
    pub plans: Vec<Plan>,
    pub fare: Fare,
    /// Pareto 前沿上的方案数
    pub pareto_count: usize,
    /// 各子算法的统计
    pub stats: Vec<(&'static str, Stats)>,
}

impl Recommendation {
    /// 换乘惩罚改变后重新打标签、排序（无需重新搜索——加权和最优解必在 Pareto 前沿上）
    pub fn rerank(&mut self, penalty_s: u32) {
        for p in &mut self.plans {
            p.score_s = p.journey.total_s + penalty_s * p.journey.n_transfers;
            p.badges.clear();
        }
        // 各标签对应的“越小越好”的字典序键
        type KeyFn = fn(&Plan) -> (u32, u32, u32);
        let marks: [(Badge, KeyFn); 5] = [
            (Badge::Recommended, |p| (p.score_s, p.journey.total_s, p.journey.dist_m)),
            (Badge::Fastest, |p| (p.journey.total_s, p.journey.n_transfers, p.journey.dist_m)),
            (Badge::FewestTransfers, |p| (p.journey.n_transfers, p.journey.total_s, p.journey.dist_m)),
            (Badge::Shortest, |p| (p.journey.dist_m, p.journey.n_transfers, p.journey.total_s)),
            (Badge::FewestStops, |p| (p.journey.n_stops, p.journey.total_s, p.journey.n_transfers)),
        ];
        for (badge, key) in marks {
            if let Some(i) = (0..self.plans.len()).min_by_key(|&i| key(&self.plans[i])) {
                self.plans[i].badges.push(badge);
            }
        }
        for p in &mut self.plans {
            if p.badges.is_empty() {
                p.badges.push(Badge::Alternative);
            }
        }
        self.plans.sort_by_key(|p| (p.badges[0], p.score_s, p.journey.total_s));
    }
}

/// 聚会地点候选
#[derive(Debug, Clone)]
pub struct MeetCandidate {
    pub station: usize,
    /// 每个人到达该站所需时间（秒）
    pub times: Vec<u32>,
    pub max_s: u32,
    pub sum_s: u32,
}

/// 封站影响评估
#[derive(Debug, Clone, Default)]
pub struct ImpactReport {
    /// 参与统计的 OD 对数（不含起终点本身被关闭的）
    pub pairs: usize,
    /// 起点或终点被关闭的 OD 对数
    pub closed_pairs: usize,
    /// 变为不可达的 OD 对数
    pub unreachable: usize,
    /// 时间变长的 OD 对数
    pub delayed: usize,
    /// 受影响 OD 对的平均延误（秒）
    pub avg_delay_s: f64,
    /// 最大延误：(起点, 终点, 秒)
    pub max_delay: Option<(usize, usize, u32)>,
    /// 每个车站作为起点时的平均延误（秒），用于地图热力着色
    pub station_delay: Vec<f64>,
    /// 部分不可达的 OD 示例
    pub unreachable_examples: Vec<(usize, usize)>,
}

/// 规划引擎
#[derive(Debug, Clone)]
pub struct Engine {
    pub net: Network,
    /// 换乘分层图（出行规划）
    pub tg: TransitGraph,
    /// 站点图（题目要求的带权无向图；用于算法对比与网络分析）
    pub sg: Csr<SEdge>,
    pub landmarks: Landmarks,
    pub index: SearchIndex,
    /// 按距离的全源最短路（票价计算、网络分析、对拍）
    pub floyd: Floyd,
    pub report: NetworkReport,
}

/// 由路网建立站点图：每个区间对应两条方向相反的有向边
pub fn station_graph(net: &Network) -> Csr<SEdge> {
    let mut list = Vec::new();
    let mut uid = 0;
    for r in &net.routes {
        for i in 0..r.seg_m.len() {
            let (a, b) = (r.stations[i], r.stations[i + 1]);
            let data = SEdge { route: r.id, seg: i, uid, dist_m: r.seg_m[i], time_s: r.ride_s[i] };
            list.push(Edge { from: a, to: b, data });
            list.push(Edge { from: b, to: a, data });
            uid += 1;
        }
    }
    Csr::from_edges(net.stations.len(), list)
}

impl Engine {
    /// 由路网建立引擎（建图、选地标、建索引、预计算 Floyd 与网络分析）
    pub fn new(net: Network) -> Self {
        let tg = TransitGraph::build(&net);
        let sg = station_graph(&net);
        let landmarks = Landmarks::select(&sg, 4, |e| e.dist_m as u64);
        let index = SearchIndex::build(&net);
        let floyd = floyd(&sg, |e| e.dist_m as u64);
        let report = analyze(&sg, &floyd);
        Self { net, tg, sg, landmarks, index, floyd, report }
    }

    /// 由数据文件文本建立
    pub fn from_text(text: &str) -> Result<Self, ParseError> {
        Ok(Self::new(parse_network(text)?))
    }

    /// 由数据文件路径建立
    pub fn load_file(path: &std::path::Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("无法读取数据文件 {}：{e}", path.display()))?;
        let text = String::from_utf8(bytes).map_err(|_| {
            format!("数据文件 {} 不是 UTF-8 编码：请用记事本打开后“另存为”，编码选择 UTF-8", path.display())
        })?;
        Self::from_text(&text).map_err(|e| format!("数据文件 {} 有误：{e}", path.display()))
    }

    /// 票价（按两站最短路径里程）
    pub fn fare(&self, o: usize, d: usize) -> Fare {
        let dm = self.floyd.dist[o][d];
        let dist_m = if dm >= INF { 0 } else { dm as u32 };
        Fare { dist_m, yuan: guangzhou_fare(dist_m) }
    }

    /// 在分层图上运行一次单目标搜索，返回边序列与统计
    fn search(&self, q: &Query, crit: Criterion, respect_service: bool, closures: &Closures) -> (Option<Vec<usize>>, Stats) {
        let mut tm = TimeModel::new(&self.net, q.depart, closures);
        tm.respect_service = respect_service;
        let target = self.tg.hall_out(q.dest);
        let tree = dijkstra(
            &self.tg.g,
            &[(self.tg.hall_in(q.origin), JLabel::default())],
            |l| key_of(crit, l),
            |_, e, l| tm.extend(&e.data, l),
            |v| v == target,
        );
        let path = if tree.reached == Some(target) { tree.edge_path(&self.tg.g, target) } else { None };
        (path, tree.stats)
    }

    /// 前置检查：同站、起终点关闭
    fn precheck(&self, q: &Query) -> Result<(), PlanError> {
        if q.origin == q.dest {
            return Err(PlanError::SameStation);
        }
        for s in [q.origin, q.dest] {
            if q.closures.stations.contains(&s) {
                return Err(PlanError::StationClosed(self.net.name(s).to_string()));
            }
        }
        Ok(())
    }

    /// 搜索失败时诊断原因：末班车已过？封站造成？本就不连通？
    pub fn diagnose(&self, q: &Query) -> PlanError {
        if let Err(e) = self.precheck(q) {
            return e;
        }
        if self.search(q, Criterion::Time, false, q.closures).0.is_some() {
            return PlanError::NoService;
        }
        let none = Closures::default();
        let by_closure = !q.closures.is_empty() && self.search(q, Criterion::Time, false, &none).0.is_some();
        PlanError::Unreachable { by_closure }
    }

    /// 单目标规划
    pub fn plan(&self, q: &Query, crit: Criterion) -> Result<(Journey, Stats), PlanError> {
        self.precheck(q)?;
        let (path, stats) = self.search(q, crit, true, q.closures);
        let tm = TimeModel::new(&self.net, q.depart, q.closures);
        match path.and_then(|p| build_journey(&self.tg, &tm, &p)) {
            Some(j) => Ok((j, stats)),
            None => Err(self.diagnose(q)),
        }
    }

    /// Pareto 最优方案集（时间, 换乘）
    pub fn pareto(&self, q: &Query) -> Result<(Vec<Journey>, Stats), PlanError> {
        self.precheck(q)?;
        let tm = TimeModel::new(&self.net, q.depart, q.closures);
        let (paths, stats) = pareto_search(&self.tg, &tm, q.origin, q.dest, 6);
        let js: Vec<Journey> = paths.iter().filter_map(|p| build_journey(&self.tg, &tm, p)).collect();
        if js.is_empty() {
            return Err(self.diagnose(q));
        }
        Ok((js, stats))
    }

    /// Yen K 短路（按时间）
    pub fn alternatives(&self, q: &Query, k: usize) -> Result<Vec<Journey>, PlanError> {
        self.precheck(q)?;
        let tm = TimeModel::new(&self.net, q.depart, q.closures);
        let paths = k_shortest(&self.tg, &tm, q.origin, q.dest, k, Criterion::Time);
        let js: Vec<Journey> = paths.iter().filter_map(|p| build_journey(&self.tg, &tm, p)).collect();
        if js.is_empty() {
            return Err(self.diagnose(q));
        }
        Ok(js)
    }

    /// 综合推荐：Pareto 前沿 + 距离最短 + 站数最少 + Yen 备选，去重后打标签排序
    pub fn recommend(&self, q: &Query, penalty_s: u32, k_alt: usize) -> Result<Recommendation, PlanError> {
        let (front, pstats) = self.pareto(q)?;
        let pareto_count = front.len();
        let mut stats = vec![("Pareto 多目标搜索", pstats)];
        let mut pool: Vec<Journey> = front;
        for crit in [Criterion::Distance, Criterion::Stops] {
            if let Ok((j, s)) = self.plan(q, crit) {
                stats.push((if crit == Criterion::Distance { "Dijkstra·距离" } else { "Dijkstra·站数" }, s));
                pool.push(j);
            }
        }
        if k_alt > 0 {
            let t0 = std::time::Instant::now();
            if let Ok(alts) = self.alternatives(q, k_alt + 1) {
                let best = alts.first().map(|j| j.total_s).unwrap_or(0);
                // 过滤明显绕远的备选（比最优慢 50% 且多 10 分钟以上）
                pool.extend(alts.into_iter().filter(|j| j.total_s <= best + (best / 2).max(600)));
            }
            stats.push(("Yen K短路", Stats { micros: t0.elapsed().as_secs_f64() * 1e6, ..Stats::default() }));
        }
        let mut plans: Vec<Plan> = Vec::new();
        for j in pool {
            if plans.iter().any(|p| p.journey.signature() == j.signature()) {
                continue;
            }
            plans.push(Plan { journey: j, badges: Vec::new(), score_s: 0 });
        }
        let mut rec = Recommendation { plans, fare: self.fare(q.origin, q.dest), pareto_count, stats };
        rec.rerank(penalty_s);
        Ok(rec)
    }

    /// 从某站出发、到达每个车站的最早时间（秒）；用于等时圈
    pub fn isochrone(&self, origin: usize, depart: u32, closures: &Closures) -> Vec<Option<u32>> {
        let tm = TimeModel::new(&self.net, depart, closures);
        let tree = dijkstra(
            &self.tg.g,
            &[(self.tg.hall_in(origin), JLabel::default())],
            |l| key_of(Criterion::Time, l),
            |_, e, l| tm.extend(&e.data, l),
            |_| false,
        );
        (0..self.net.stations.len())
            .map(|s| if s == origin { Some(0) } else { tree.label[self.tg.hall_out(s)].map(|l| l.elapsed) })
            .collect()
    }

    /// 聚会地点推荐：fair=true 时最小化“最晚到达者的时间”（公平），否则最小化总时间
    pub fn meeting(&self, people: &[usize], depart: u32, closures: &Closures, fair: bool) -> Vec<MeetCandidate> {
        let all: Vec<Vec<Option<u32>>> = people.iter().map(|&p| self.isochrone(p, depart, closures)).collect();
        let mut out = Vec::new();
        for s in 0..self.net.stations.len() {
            if closures.stations.contains(&s) {
                continue;
            }
            let times: Option<Vec<u32>> = all.iter().map(|v| v[s]).collect();
            if let Some(times) = times {
                let max_s = *times.iter().max().unwrap_or(&0);
                let sum_s = times.iter().sum();
                out.push(MeetCandidate { station: s, times, max_s, sum_s });
            }
        }
        if fair {
            out.sort_by_key(|c| (c.max_s, c.sum_s));
        } else {
            out.sort_by_key(|c| (c.sum_s, c.max_s));
        }
        out.truncate(10);
        out
    }

    /// 封站影响评估：对所有 OD 对比较封闭前后的最短时间（不考虑首末班，只看结构影响）
    pub fn impact(&self, closures: &Closures, depart: u32) -> ImpactReport {
        let n = self.net.stations.len();
        let none = Closures::default();
        let run = |c: &Closures, o: usize| -> Vec<Option<u32>> {
            let mut tm = TimeModel::new(&self.net, depart, c);
            tm.respect_service = false;
            let tree = dijkstra(
                &self.tg.g,
                &[(self.tg.hall_in(o), JLabel::default())],
                |l| key_of(Criterion::Time, l),
                |_, e, l| tm.extend(&e.data, l),
                |_| false,
            );
            (0..n).map(|s| tree.label[self.tg.hall_out(s)].map(|l| l.elapsed)).collect()
        };
        let mut rep = ImpactReport { station_delay: vec![0.0; n], ..Default::default() };
        let mut delay_sum = 0f64;
        for o in 0..n {
            let base = run(&none, o);
            let after = run(closures, o);
            let mut st_sum = 0f64;
            let mut st_cnt = 0usize;
            for d in 0..n {
                if d == o {
                    continue;
                }
                if closures.stations.contains(&o) || closures.stations.contains(&d) {
                    rep.closed_pairs += 1;
                    continue;
                }
                rep.pairs += 1;
                match (base[d], after[d]) {
                    (Some(b), Some(a)) if a > b => {
                        let extra = a - b;
                        rep.delayed += 1;
                        delay_sum += extra as f64;
                        st_sum += extra as f64;
                        st_cnt += 1;
                        if rep.max_delay.is_none_or(|(_, _, m)| extra > m) {
                            rep.max_delay = Some((o, d, extra));
                        }
                    }
                    (Some(_), None) => {
                        rep.unreachable += 1;
                        if rep.unreachable_examples.len() < 6 && o < d {
                            rep.unreachable_examples.push((o, d));
                        }
                    }
                    _ => {}
                }
            }
            if st_cnt > 0 {
                rep.station_delay[o] = st_sum / (n - 1) as f64;
            }
        }
        if rep.delayed > 0 {
            rep.avg_delay_s = delay_sum / rep.delayed as f64;
        }
        rep
    }

    /// 用 0-1 BFS 求最少换乘次数（乘车边权 0、换乘边权 1），供对拍验证
    pub fn min_transfers_01(&self, o: usize, d: usize) -> Option<u64> {
        let dist = zero_one_bfs(&self.tg.g, &[self.tg.hall_in(o)], |_, e| {
            Some(u8::from(e.data.kind == TKind::Transfer))
        });
        let x = dist[self.tg.hall_out(d)];
        (x < INF).then_some(x)
    }
}
