//! 命令行终端版：交互式查询（适合在任何终端运行，也便于测试与录屏演示）。

use crate::common::{journey_text, load, station_chain, Loaded};
use metro_core::analysis::NetworkReport;
use metro_core::clock::{beijing_now, fmt_duration, fmt_hhmm, parse_hhmm};
use metro_core::engine::Badge;
use metro_core::lab::{benchmark, run_timed, Algo};
use metro_core::search::MatchKind;
use metro_core::{Closures, Criterion, Engine, PlanError, Query};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

const RULE: &str = "────────────────────────────────────────────────────────────";

/// 终端会话状态
struct Session {
    loaded: Loaded,
    data_path: Option<PathBuf>,
    depart: u32,
    penalty_min: u32,
    closures: Closures,
}

const HELP: &str = "\
可用命令（中英文均可）：
  <起点> <终点> [方式] [时刻]   直接查询，如：西塱 机场北   /   gyq tyxl 08:30
      方式：推荐(默认) | time 时间 | dist 距离 | transfer 换乘 | stops 站数 | all 全部 | alt 备选
  at <HH:MM> / now               设置出发时刻（默认取当前北京时间）
  penalty <分钟>                 设置换乘厌恶度：每次换乘相当于多花多少分钟（默认 5）
  iso <站> [分钟]                等时圈：N 分钟内能到达哪些车站
  meet <站1> <站2> [...] [sum]   聚会地点推荐（默认公平：最晚到达者最早；sum：总时间最少）
  close <站> | close <站A> <站B> 关闭车站 / 中断相邻两站间区间（再次执行则恢复）
  closures / clear               查看 / 清空所有封闭
  impact                         评估当前封闭对全网出行的影响
  info <站>                      车站信息（线路、首末班车、中心性）
  lines / stations               列出线路 / 车站
  search <关键字>                站名检索（支持拼音、首字母、纠错）
  analyze                        路网结构分析（直径、中心、介数、割点、桥）
  lab <起点> <终点>              对比各最短路算法的结果与搜索空间
  bench                          全网所有站对的算法对拍与性能统计
  reload                         重新读取数据文件
  help / quit";

/// 命令行入口：带参数时执行一次后退出，否则进入交互模式
pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_path = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--data" && i + 1 < args.len() {
            data_path = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    let loaded = load(data_path.as_deref());
    let mut s = Session { loaded, data_path, depart: beijing_now(), penalty_min: 5, closures: Closures::default() };
    if !rest.is_empty() {
        s.exec(&rest.join(" "));
        return;
    }
    banner(&s);
    let stdin = io::stdin();
    loop {
        print!("\n[{}] 请输入 > ", fmt_hhmm(s.depart));
        let _ = io::stdout().flush();
        let mut line = String::new();
        if stdin.lock().read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let line = line.trim();
        if matches!(line, "quit" | "exit" | "q" | "退出") {
            break;
        }
        if !line.is_empty() {
            s.exec(line);
        }
    }
    println!("再见！");
}

fn banner(s: &Session) {
    let e = &s.loaded.engine;
    println!("{RULE}");
    println!("  广州地铁路线规划系统（终端版） · 数据结构与算法综合实验");
    println!("{RULE}");
    println!(
        "  数据：{}\n  路网：{} 个车站 · {} 条运营交路 · {} 个区间 · 线网 {:.1} km",
        s.loaded.source,
        e.net.stations.len(),
        e.net.routes.len(),
        e.net.segment_count(),
        e.net.total_length_m() as f64 / 1000.0
    );
    if let Some(n) = &s.loaded.notice {
        println!("  ⚠ {n}");
    }
    println!("  输入 help 查看命令；直接输入“起点 终点”即可查询，例如：西塱 机场北");
}

impl Session {
    fn e(&self) -> &Engine {
        &self.loaded.engine
    }

    /// 把用户输入解析为车站；失败时打印候选
    fn station(&self, q: &str) -> Option<usize> {
        match self.e().index.resolve(q) {
            Ok(id) => Some(id),
            Err(hits) if hits.is_empty() => {
                println!("✗ 未找到车站“{q}”，可输入 stations 查看全部车站");
                None
            }
            Err(hits) => {
                let names: Vec<&str> = hits.iter().map(|h| self.e().net.name(h.id)).collect();
                if matches!(hits[0].kind, MatchKind::Fuzzy(_)) {
                    println!("✗ 未找到车站“{q}”。您是不是要找：{}", names.join("、"));
                } else {
                    println!("? “{q}”对应多个车站：{}，请输入更完整的站名", names.join("、"));
                }
                None
            }
        }
    }

    fn exec(&mut self, line: &str) {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let (cmd, args) = (tokens[0], &tokens[1..]);
        match cmd {
            "help" | "h" | "?" | "帮助" => println!("{HELP}"),
            "at" | "时刻" => match args.first().and_then(|t| parse_hhmm(t)) {
                Some(t) => {
                    self.depart = t;
                    println!("出发时刻已设为 {}", fmt_hhmm(t));
                }
                None => println!("用法：at 08:30"),
            },
            "now" | "现在" => {
                self.depart = beijing_now();
                println!("出发时刻已设为当前北京时间 {}", fmt_hhmm(self.depart));
            }
            "penalty" | "换乘惩罚" => match args.first().and_then(|t| t.parse::<u32>().ok()) {
                Some(p) if p <= 60 => {
                    self.penalty_min = p;
                    println!("每次换乘视为额外 {p} 分钟");
                }
                _ => println!("用法：penalty 5（0~60 分钟）"),
            },
            "lines" | "线路" => self.lines(),
            "stations" | "站点" => {
                let names: Vec<&str> = self.e().net.stations.iter().map(|s| s.name.as_str()).collect();
                for chunk in names.chunks(10) {
                    println!("  {}", chunk.join("  "));
                }
            }
            "search" | "搜索" => {
                if let Some(q) = args.first() {
                    let hits = self.e().index.query(q, 10);
                    if hits.is_empty() {
                        println!("没有匹配的车站");
                    }
                    for h in hits {
                        let st = &self.e().net.stations[h.id];
                        println!("  {:<8} {:<26} {:?}", st.name, st.pinyin, h.kind);
                    }
                }
            }
            "info" | "信息" => {
                if let Some(s) = args.first().and_then(|q| self.station(q)) {
                    self.info(s);
                }
            }
            "iso" | "等时圈" => {
                if let Some(s) = args.first().and_then(|q| self.station(q)) {
                    let max = args.get(1).and_then(|m| m.parse().ok()).unwrap_or(30u32);
                    self.isochrone(s, max);
                }
            }
            "meet" | "聚会" => {
                let fair = !args.contains(&"sum");
                let people: Option<Vec<usize>> =
                    args.iter().filter(|a| **a != "sum" && **a != "fair").map(|q| self.station(q)).collect();
                match people {
                    Some(p) if p.len() >= 2 => self.meet(&p, fair),
                    Some(_) => println!("用法：meet 西塱 机场北 番禺广场"),
                    None => {}
                }
            }
            "close" | "封闭" | "open" | "恢复" => self.toggle_closure(args),
            "closures" | "封闭列表" => self.list_closures(),
            "clear" | "清空" => {
                self.closures = Closures::default();
                println!("已清空所有封闭");
            }
            "impact" | "影响" => self.impact(),
            "analyze" | "分析" => print_report(self.e(), &self.e().report),
            "lab" | "实验" => {
                if let (Some(a), Some(b)) = (args.first(), args.get(1)) {
                    if let (Some(a), Some(b)) = (self.station(a), self.station(b)) {
                        self.lab(a, b);
                    }
                }
            }
            "bench" | "对拍" => self.bench(),
            "reload" | "重载" => {
                self.loaded = load(self.data_path.as_deref());
                banner(self);
            }
            "route" | "路线" => self.route(args),
            _ => self.route(&tokens),
        }
    }

    fn route(&self, args: &[&str]) {
        if args.len() < 2 {
            println!("用法：<起点> <终点> [time|dist|transfer|stops|all|alt] [HH:MM]，输入 help 查看帮助");
            return;
        }
        let (Some(o), Some(d)) = (self.station(args[0]), self.station(args[1])) else { return };
        let mut mode = "rec";
        let mut depart = self.depart;
        for a in &args[2..] {
            if let Some(t) = parse_hhmm(a) {
                depart = t;
            } else {
                mode = a;
            }
        }
        let q = Query { origin: o, dest: d, depart, closures: &self.closures };
        let e = self.e();
        let crit = match mode {
            "time" | "时间" => Some(Criterion::Time),
            "dist" | "距离" => Some(Criterion::Distance),
            "transfer" | "换乘" => Some(Criterion::Transfers),
            "stops" | "站数" => Some(Criterion::Stops),
            _ => None,
        };
        if !self.closures.is_empty() {
            println!("（当前有 {} 处封闭，规划已自动避开）", self.closures.stations.len() + self.closures.segments.len());
        }
        let fare = e.fare(o, d);
        match (crit, mode) {
            (Some(c), _) => match e.plan(&q, c) {
                Ok((j, st)) => {
                    println!("{RULE}\n【{}】 票价 ¥{}（按最短里程 {:.1} km 计费）", c.label(), fare.yuan, fare.dist_m as f64 / 1000.0);
                    print!("{}", journey_text(e, &j));
                    println!("  · 搜索统计：出堆 {} 个顶点，检查 {} 条边，用时 {:.0} µs", st.settled, st.relaxed, st.micros);
                }
                Err(err) => print_err(&err),
            },
            (None, "all" | "全部") => {
                for c in Criterion::ALL {
                    match e.plan(&q, c) {
                        Ok((j, _)) => println!(
                            "  {:<6} {:>8}  换乘{}次  {:>2}站  {:>5.1}km   {}",
                            c.label(),
                            fmt_duration(j.total_s),
                            j.n_transfers,
                            j.n_stops,
                            j.dist_m as f64 / 1000.0,
                            crate::common::route_chain(e, &j)
                        ),
                        Err(err) => {
                            print_err(&err);
                            return;
                        }
                    }
                }
            }
            (None, "alt" | "备选") => match e.alternatives(&q, 5) {
                Ok(js) => {
                    for (i, j) in js.iter().enumerate() {
                        println!("{RULE}\n备选 {}：{}", i + 1, crate::common::route_chain(e, j));
                        print!("{}", journey_text(e, j));
                    }
                }
                Err(err) => print_err(&err),
            },
            _ => match e.recommend(&q, self.penalty_min * 60, 2) {
                Ok(rec) => {
                    println!(
                        "{RULE}\n{} → {}  {} 出发   票价 ¥{}（按最短里程 {:.1} km 计费）   Pareto 最优方案 {} 个",
                        e.net.name(o),
                        e.net.name(d),
                        fmt_hhmm(depart),
                        rec.fare.yuan,
                        rec.fare.dist_m as f64 / 1000.0,
                        rec.pareto_count
                    );
                    for (i, p) in rec.plans.iter().enumerate() {
                        let tags: Vec<String> = p.badges.iter().map(|b| format!("【{}】", b.label())).collect();
                        println!("{RULE}\n方案 {} {}  {}", i + 1, tags.concat(), crate::common::route_chain(e, &p.journey));
                        if i == 0 || p.badges.iter().any(|b| *b != Badge::Alternative) {
                            print!("{}", journey_text(e, &p.journey));
                        } else {
                            println!("{}", crate::common::summary(&p.journey));
                        }
                    }
                    println!("{RULE}\n（换乘厌恶度：每次换乘 = {} 分钟；用 penalty 命令调整，用 all / alt 查看更多）", self.penalty_min);
                }
                Err(err) => print_err(&err),
            },
        }
    }

    fn lines(&self) {
        let e = self.e();
        for r in &e.net.routes {
            println!(
                "{RULE}\n{}（{} 站，{:.1} km，高峰 {} / 平峰 {} 一班，首班 {} 末班 {}）",
                r.name,
                r.stations.len(),
                r.length_m() as f64 / 1000.0,
                fmt_duration(r.headway_peak_s),
                fmt_duration(r.headway_off_s),
                fmt_hhmm(r.first_s),
                fmt_hhmm(r.last_s)
            );
            println!("  {}", station_chain(e, &r.stations, 99));
        }
    }

    fn info(&self, s: usize) {
        let e = self.e();
        let st = &e.net.stations[s];
        println!("{RULE}\n{}（{}）{}", st.name, st.pinyin, if st.is_interchange() { " · 换乘站" } else { "" });
        for &(r, idx) in &st.routes {
            let route = &e.net.routes[r];
            for dir in 0..2u8 {
                let can = if dir == 0 { idx + 1 < route.stations.len() } else { idx > 0 };
                if can {
                    let (f, l) = e.net.service_window(r, dir, idx);
                    println!("  {} {}：首班 {} · 末班 {}", route.name, e.net.direction_text(r, dir), fmt_hhmm(f), fmt_hhmm(l));
                }
            }
        }
        let rep = &e.report;
        let mut order: Vec<usize> = (0..rep.betweenness.len()).collect();
        order.sort_by(|&a, &b| rep.betweenness[b].total_cmp(&rep.betweenness[a]));
        let rank = order.iter().position(|&x| x == s).unwrap_or(0) + 1;
        println!(
            "  介数中心性 {:.3}（全网第 {} 名） · 离心率 {:.1} km{}",
            rep.betweenness[s],
            rank,
            rep.eccentricity[s] as f64 / 1000.0,
            if rep.articulation.contains(&s) { " · 割点（完全中断会分割路网）" } else { "" }
        );
    }

    fn isochrone(&self, s: usize, max: u32) {
        let e = self.e();
        let times = e.isochrone(s, self.depart, &self.closures);
        let mut v: Vec<(u32, usize)> = times.iter().enumerate().filter_map(|(i, t)| t.map(|t| (t, i))).collect();
        v.sort();
        println!("{RULE}\n从 {} 出发（{}），{} 分钟内可到达：", e.net.name(s), fmt_hhmm(self.depart), max);
        for band in [10u32, 20, 30, 45, 60, 90, 120] {
            let lo = match band {
                10 => 0,
                20 => 10,
                30 => 20,
                45 => 30,
                60 => 45,
                90 => 60,
                _ => 90,
            };
            if lo >= max {
                break;
            }
            let names: Vec<&str> =
                v.iter().filter(|(t, i)| *t > lo * 60 && *t <= band * 60 && *i != s).map(|(_, i)| e.net.name(*i)).collect();
            if !names.is_empty() {
                println!("  {:>3}~{:<3}分钟（{}站）：{}", lo, band, names.len(), names.join("、"));
            }
        }
        let n = v.iter().filter(|(t, i)| *t <= max * 60 && *i != s).count();
        println!("  共 {} 个车站（不可达 {} 个）", n, times.iter().filter(|t| t.is_none()).count());
    }

    fn meet(&self, people: &[usize], fair: bool) {
        let e = self.e();
        let res = e.meeting(people, self.depart, &self.closures, fair);
        println!("{RULE}\n聚会地点推荐（{}）", if fair { "公平优先：最晚到达者最早" } else { "效率优先：总时间最少" });
        for (i, c) in res.iter().take(5).enumerate() {
            let each: Vec<String> =
                people.iter().zip(&c.times).map(|(&p, &t)| format!("{}{}", e.net.name(p), fmt_duration(t))).collect();
            println!(
                "  {}. {:<8} 最晚 {:>8}  合计 {:>10}   [{}]",
                i + 1,
                e.net.name(c.station),
                fmt_duration(c.max_s),
                fmt_duration(c.sum_s),
                each.join("，")
            );
        }
    }

    fn toggle_closure(&mut self, args: &[&str]) {
        match args {
            [a] => {
                if let Some(s) = self.station(a) {
                    self.closures.toggle_station(s);
                    let closed = self.closures.stations.contains(&s);
                    println!("车站 {} 已{}", self.e().net.name(s), if closed { "关闭（列车通过不停车）" } else { "恢复" });
                }
            }
            [a, b] => {
                let (Some(x), Some(y)) = (self.station(a), self.station(b)) else { return };
                match self.e().net.segment_between(x, y) {
                    Some((r, seg)) => {
                        self.closures.toggle_segment(r, seg);
                        let on = self.closures.segments.contains(&(r, seg));
                        println!("区间 {} — {} 已{}", self.e().net.name(x), self.e().net.name(y), if on { "中断" } else { "恢复" });
                    }
                    None => println!("{} 与 {} 不是相邻车站", self.e().net.name(x), self.e().net.name(y)),
                }
            }
            _ => println!("用法：close 体育西路   或   close 公园前 农讲所"),
        }
    }

    fn list_closures(&self) {
        let e = self.e();
        if self.closures.is_empty() {
            println!("当前没有任何封闭");
            return;
        }
        for &s in &self.closures.stations {
            println!("  关闭车站：{}", e.net.name(s));
        }
        for &(r, seg) in &self.closures.segments {
            let route = &e.net.routes[r];
            println!("  中断区间：{} {} — {}", route.name, e.net.name(route.stations[seg]), e.net.name(route.stations[seg + 1]));
        }
    }

    fn impact(&self) {
        let e = self.e();
        if self.closures.is_empty() {
            println!("当前没有封闭，请先用 close 命令设置");
            return;
        }
        let r = e.impact(&self.closures, 10 * 3600);
        println!("{RULE}\n封闭影响评估（以平峰 10:00 为准，不考虑首末班车）");
        println!("  统计 OD 对：{}（另有 {} 对起终点本身被关闭）", r.pairs, r.closed_pairs);
        println!("  变为不可达：{} 对", r.unreachable);
        println!("  出行变慢：{} 对，平均多花 {}", r.delayed, fmt_duration(r.avg_delay_s as u32));
        if let Some((o, d, x)) = r.max_delay {
            println!("  影响最大：{} → {} 多花 {}", e.net.name(o), e.net.name(d), fmt_duration(x));
        }
        for (o, d) in &r.unreachable_examples {
            println!("  不可达示例：{} ↔ {}", e.net.name(*o), e.net.name(*d));
        }
    }

    fn lab(&self, s: usize, t: usize) {
        let e = self.e();
        println!("{RULE}\n算法对比：{} → {}（站点图，按距离）", e.net.name(s), e.net.name(t));
        println!("  {:<34} {:>8} {:>6} {:>6} {:>9}", "算法", "结果", "出堆", "检查边", "耗时µs");
        for a in Algo::ALL {
            let r = run_timed(e, a, s, t, 50);
            let cost = match (a, r.cost) {
                (_, None) => "不可达".to_string(),
                (Algo::Bfs, Some(c)) => format!("{c}站"),
                (_, Some(c)) => format!("{:.2}km", c as f64 / 1000.0),
            };
            println!("  {:<30} {:>9} {:>6} {:>7} {:>10.1}", a.label(), cost, r.stats.settled, r.stats.relaxed, r.stats.micros);
        }
    }

    fn bench(&self) {
        let e = self.e();
        let rows = benchmark(e);
        println!("{RULE}\n全网 {} 对起终点 · 各算法与 Floyd 对拍：", rows[0].pairs);
        println!("  {:<30} {:>9} {:>9} {:>11} {:>6}", "算法", "平均出堆", "平均检查边", "总耗时ms", "不一致");
        for r in rows {
            println!(
                "  {:<30} {:>9.1} {:>11.1} {:>11.2} {:>6}",
                r.algo.label(),
                r.avg_settled,
                r.avg_relaxed,
                r.total_us / 1000.0,
                r.mismatches
            );
        }
    }
}

fn print_err(e: &PlanError) {
    println!("✗ {e}");
}

/// 打印网络分析报告
pub fn print_report(e: &Engine, r: &NetworkReport) {
    let name = |s: usize| e.net.name(s);
    println!("{RULE}\n路网结构分析（站点图，按距离）");
    println!("  车站 {} · 区间 {} · 换乘站 {} · 连通分量 {}", r.n_stations, r.n_segments, e.net.interchange_count(), r.components);
    println!("  直径：{} ↔ {}，{:.1} km（全网最远的两站）", name(r.diameter.1), name(r.diameter.2), r.diameter.0 as f64 / 1000.0);
    let centers: Vec<&str> = r.center.iter().map(|&c| name(c)).collect();
    println!("  图中心：{}（到最远车站仅 {:.1} km）", centers.join("、"), r.radius as f64 / 1000.0);
    println!("  平均站间最短距离：{:.2} km", r.avg_dist / 1000.0);
    let mut order: Vec<usize> = (0..r.betweenness.len()).collect();
    order.sort_by(|&a, &b| r.betweenness[b].total_cmp(&r.betweenness[a]));
    let top: Vec<String> = order.iter().take(8).map(|&s| format!("{}({:.2})", name(s), r.betweenness[s])).collect();
    println!("  介数中心性前 8：{}", top.join("、"));
    println!("  割点 {} 个（完全中断即分割路网），桥 {} 条", r.articulation.len(), r.bridges.len());
    let non_cut: Vec<&str> =
        (0..r.n_stations).filter(|s| !r.articulation.contains(s) && r.degree[*s] >= 2).map(name).collect();
    println!("  位于环上、可绕行的中间站：{}", non_cut.join("、"));
}
