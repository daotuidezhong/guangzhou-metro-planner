//! 基于真实数据文件的集成测试：验证题目基本要求与各项改进的正确性。

use metro_core::analysis::tarjan;
use metro_core::clock::parse_hhmm;
use metro_core::dsu::Dsu;
use metro_core::journey::{key_of, Closures, Criterion};
use metro_core::lab::{benchmark, Algo};
use metro_core::search::MatchKind;
use metro_core::{Engine, PlanError, Query, BUILTIN_DATA};

fn engine() -> Engine {
    Engine::from_text(BUILTIN_DATA).expect("内置数据应能解析")
}

fn id(e: &Engine, name: &str) -> usize {
    e.net.station_id(name).unwrap_or_else(|| panic!("找不到车站 {name}"))
}

fn q<'a>(e: &Engine, a: &str, b: &str, at: &str, c: &'a Closures) -> Query<'a> {
    Query { origin: id(e, a), dest: id(e, b), depart: parse_hhmm(at).unwrap(), closures: c }
}

#[test]
fn data_file_is_valid() {
    let e = engine();
    assert_eq!(e.net.stations.len(), 66, "1/2/3 号线共 66 个车站");
    assert_eq!(e.net.routes.len(), 4);
    assert!(e.net.warnings.is_empty(), "{:?}", e.net.warnings);
    assert_eq!(e.report.components, 1);
    let interchanges: Vec<&str> =
        e.net.stations.iter().filter(|s| s.is_interchange()).map(|s| s.name.as_str()).collect();
    for want in ["公园前", "体育西路", "广州东站", "嘉禾望岗"] {
        assert!(interchanges.contains(&want), "{want} 应为换乘站");
    }
}

/// 基本要求：距离最短路线 + 路径长度；并与 Floyd 全源最短路对拍
#[test]
fn shortest_distance_matches_floyd_for_all_pairs() {
    let e = engine();
    let none = Closures::default();
    let n = e.net.stations.len();
    for o in 0..n {
        for d in 0..n {
            if o == d {
                continue;
            }
            let query = Query { origin: o, dest: d, depart: 10 * 3600, closures: &none };
            let (j, _) = e.plan(&query, Criterion::Distance).expect("全网连通");
            assert_eq!(j.dist_m as u64, e.floyd.dist[o][d], "{} → {}", e.net.name(o), e.net.name(d));
            assert_eq!(j.stations.first(), Some(&o));
            assert_eq!(j.stations.last(), Some(&d));
        }
    }
}

/// 经典“破绽”示例：公园前 → 广州东站
/// 距离最短要在体育西路换乘 3 号线北延段（7.60 km），
/// 但 1 号线直达（7.90 km）不用换乘、实际更快。
#[test]
fn distance_vs_time_tradeoff() {
    let e = engine();
    let none = Closures::default();
    let query = q(&e, "公园前", "广州东站", "10:00", &none);
    let (dist, _) = e.plan(&query, Criterion::Distance).unwrap();
    let (time, _) = e.plan(&query, Criterion::Time).unwrap();
    assert_eq!(dist.dist_m, 7600);
    assert_eq!(dist.n_transfers, 1);
    assert_eq!(time.dist_m, 7900);
    assert_eq!(time.n_transfers, 0);
    assert!(time.total_s < dist.total_s);
}

/// 时间最短 vs 换乘最少：西塱 → 机场北
#[test]
fn pareto_front_contains_tradeoffs() {
    let e = engine();
    let none = Closures::default();
    let query = q(&e, "西塱", "机场北", "10:00", &none);
    let (front, _) = e.pareto(&query).unwrap();
    assert!(front.len() >= 2, "应同时给出“更快但多换乘”和“少换乘但稍慢”两类方案");
    for w in front.windows(2) {
        assert!(w[0].total_s < w[1].total_s);
        assert!(w[0].n_transfers > w[1].n_transfers);
    }
    let (fast, _) = e.plan(&query, Criterion::Time).unwrap();
    let (few, _) = e.plan(&query, Criterion::Transfers).unwrap();
    assert_eq!(front[0].total_s, fast.total_s);
    assert_eq!(front.last().unwrap().n_transfers, few.n_transfers);
}

/// Pareto 结果与字典序 Dijkstra、0-1 BFS 的最少换乘次数一致（全 OD 对拍）
#[test]
fn transfers_crosscheck_zero_one_bfs() {
    let e = engine();
    let none = Closures::default();
    let n = e.net.stations.len();
    for o in (0..n).step_by(3) {
        for d in 0..n {
            if o == d {
                continue;
            }
            let query = Query { origin: o, dest: d, depart: 11 * 3600, closures: &none };
            let (j, _) = e.plan(&query, Criterion::Transfers).unwrap();
            assert_eq!(Some(j.n_transfers as u64), e.min_transfers_01(o, d));
            let (front, _) = e.pareto(&query).unwrap();
            let (fast, _) = e.plan(&query, Criterion::Time).unwrap();
            assert_eq!(front[0].total_s, fast.total_s);
            assert_eq!(front.iter().map(|j| j.n_transfers).min(), Some(j.n_transfers));
        }
    }
}

/// 站数最少应与站点图 BFS 一致
#[test]
fn fewest_stops_matches_bfs() {
    let e = engine();
    let none = Closures::default();
    let n = e.net.stations.len();
    for o in (0..n).step_by(5) {
        for d in 0..n {
            if o == d {
                continue;
            }
            let query = Query { origin: o, dest: d, depart: 11 * 3600, closures: &none };
            let (j, _) = e.plan(&query, Criterion::Stops).unwrap();
            let bfs = metro_core::lab::run_one(&e, Algo::Bfs, o, d);
            assert_eq!(Some(j.n_stops as u64), bfs.cost);
        }
    }
}

/// 算法实验室：所有算法在全部 OD 对上与 Floyd 一致，且双向/ALT 搜索空间更小
#[test]
fn benchmark_all_algorithms_consistent() {
    let e = engine();
    let rows = benchmark(&e);
    for r in &rows {
        assert_eq!(r.mismatches, 0, "{} 与 Floyd 结果不一致", r.algo.label());
    }
    let get = |a: Algo| rows.iter().find(|r| r.algo == a).unwrap().avg_settled;
    assert!(get(Algo::Bidirectional) < get(Algo::Heap));
    assert!(get(Algo::Alt) < get(Algo::Heap));
}

/// 封站：车站关闭时列车可以通过（不影响穿越），但不能在此换乘
#[test]
fn closed_station_can_be_passed_through() {
    let e = engine();
    let mut c = Closures::default();
    c.stations.insert(id(&e, "农讲所"));
    let query = q(&e, "公园前", "杨箕", "10:00", &c);
    let (j, _) = e.plan(&query, Criterion::Time).unwrap();
    assert!(j.stations.contains(&id(&e, "农讲所")), "列车应直接通过关闭的农讲所");
    // 关闭体育西路：1 号线列车仍可通过它开往广州东站……
    let mut c2 = Closures::default();
    c2.stations.insert(id(&e, "体育西路"));
    let q2 = q(&e, "西塱", "广州东站", "10:00", &c2);
    let (j2, _) = e.plan(&q2, Criterion::Time).unwrap();
    assert!(j2.stations.contains(&id(&e, "体育西路")));
    assert!(j2.transfers.iter().all(|t| t.station != id(&e, "体育西路")));
    // ……但 3 号线主线只在体育西路与其他线路相连，于是天河客运站变得不可达
    let q2b = q(&e, "西塱", "天河客运站", "10:00", &c2);
    assert_eq!(e.plan(&q2b, Criterion::Time).unwrap_err(), PlanError::Unreachable { by_closure: true });
    // 起点关闭
    let q3 = q(&e, "体育西路", "西塱", "10:00", &c2);
    assert!(matches!(e.plan(&q3, Criterion::Time), Err(PlanError::StationClosed(_))));
}

/// 区间中断导致“两站不可达”
#[test]
fn suspended_segment_makes_unreachable() {
    let e = engine();
    let mut c = Closures::default();
    let (r, seg) = e.net.segment_between(id(&e, "机场南"), id(&e, "机场北")).unwrap();
    c.toggle_segment(r, seg);
    let query = q(&e, "公园前", "机场北", "10:00", &c);
    assert_eq!(e.plan(&query, Criterion::Time).unwrap_err(), PlanError::Unreachable { by_closure: true });
    let report = e.impact(&c, 10 * 3600);
    assert_eq!(report.unreachable, 2 * 65, "机场北与其余 65 站双向不可达");
}

/// 题目要求：两站之间没有任何线路相连时输出“两景点不可达”
/// （在数据文件中加入一个不属于任何线路的孤立车站来构造这种情况）
#[test]
fn isolated_station_is_unreachable() {
    let text = format!("{BUILTIN_DATA}\n[station]\n孤岛站 gu dao zhan 0.0 9.0 E\n");
    let e = Engine::from_text(&text).expect("孤立车站只产生警告，不应报错");
    let none = Closures::default();
    let err = e.plan(&q(&e, "公园前", "孤岛站", "10:00", &none), Criterion::Time).unwrap_err();
    assert_eq!(err, PlanError::Unreachable { by_closure: false });
    assert!(err.to_string().starts_with("两景点不可达"));
    assert!(e.net.warnings.iter().any(|w| w.contains("孤立")));
    assert_eq!(e.report.components, 2);
    // 不连通时所有算法（含 ALT 地标启发）仍须与 Floyd 一致，不可达对要判成不可达
    for row in benchmark(&e) {
        assert_eq!(row.mismatches, 0, "{} 在不连通图上与 Floyd 不一致", row.algo.label());
    }
}

/// 首末班车：深夜出发提示“末班车已过”；凌晨出发等首班车
#[test]
fn service_hours() {
    let e = engine();
    let none = Closures::default();
    let late = q(&e, "西塱", "机场北", "23:50", &none);
    assert_eq!(e.plan(&late, Criterion::Time).unwrap_err(), PlanError::NoService);
    let early = q(&e, "公园前", "海珠广场", "05:00", &none);
    let (j, _) = e.plan(&early, Criterion::Time).unwrap();
    assert!(j.legs[0].board_clock >= 6 * 3600, "应等待 06:00 后的首班车");
}

/// 高峰与平峰：同一路线高峰期候车更短
#[test]
fn peak_hours_shorten_waits() {
    let e = engine();
    let none = Closures::default();
    let peak = e.plan(&q(&e, "西塱", "天河客运站", "08:00", &none), Criterion::Time).unwrap().0;
    let off = e.plan(&q(&e, "西塱", "天河客运站", "14:00", &none), Criterion::Time).unwrap().0;
    assert!(peak.wait_s < off.wait_s);
}

/// FIFO：越晚出发，到达不会更早（时间依赖 Dijkstra 正确性的前提）
#[test]
fn arrival_is_monotone_in_departure() {
    let e = engine();
    let none = Closures::default();
    for (a, b) in [("西塱", "机场北"), ("番禺广场", "嘉禾望岗"), ("广州南站", "天河客运站")] {
        let mut last = 0;
        for minute in (6 * 60 + 50..10 * 60).step_by(1) {
            let query = Query { origin: id(&e, a), dest: id(&e, b), depart: minute * 60, closures: &none };
            let (j, _) = e.plan(&query, Criterion::Time).unwrap();
            assert!(j.arrive_clock >= last, "{a}→{b} 在 {minute} 分出发违反 FIFO");
            last = j.arrive_clock;
        }
    }
}

/// Yen：备选路线互不相同、按时间非降序
#[test]
fn yen_alternatives_are_distinct_and_sorted() {
    let e = engine();
    let none = Closures::default();
    let alts = e.alternatives(&q(&e, "公园前", "广州东站", "10:00", &none), 4).unwrap();
    assert!(alts.len() >= 2);
    for w in alts.windows(2) {
        assert!(w[0].total_s <= w[1].total_s);
        assert_ne!(w[0].signature(), w[1].signature());
    }
}

/// Yen 在封站场景下也不能产生“同站来回换乘”的怪路线（每段乘车至少坐一站）
#[test]
fn yen_has_no_idle_transfers() {
    let e = engine();
    let mut closed = Closures::default();
    closed.toggle_station(e.net.station_id("体育西路").unwrap());
    for (a, b) in [("西塱", "机场北"), ("公园前", "广州东站"), ("广州南站", "林和西")] {
        for c in [&Closures::default(), &closed] {
            let alts = e.alternatives(&q(&e, a, b, "08:00", c), 5).unwrap();
            for j in &alts {
                for leg in &j.legs {
                    assert!(leg.stations.len() >= 2, "{a}→{b} 出现空乘车段：{:?}", j.signature());
                }
                assert_eq!(j.n_transfers as usize + 1, j.legs.len());
            }
        }
    }
    // 禁掉“体育西路 1→3北”后，支路径不能退化成站内连换两次，而应找到“广州东站换乘”这条真备选
    let alts = e.alternatives(&q(&e, "西塱", "机场北", "08:00", &Closures::default()), 3).unwrap();
    assert_eq!(alts.len(), 3);
    assert!(alts.iter().any(|j| j.transfers.iter().any(|t| e.net.name(t.station) == "广州东站")));
}

/// 推荐：换乘惩罚越大，推荐方案的换乘越少
#[test]
fn recommendation_reranks_with_penalty() {
    let e = engine();
    let none = Closures::default();
    let mut rec = e.recommend(&q(&e, "西塱", "机场北", "10:00", &none), 0, 2).unwrap();
    let t0 = rec.plans[0].journey.n_transfers;
    rec.rerank(20 * 60);
    let t1 = rec.plans[0].journey.n_transfers;
    assert!(t1 < t0, "惩罚 0 → {t0} 次换乘；惩罚 20 分钟 → {t1} 次");
    assert_eq!(rec.fare.yuan, metro_core::fare::guangzhou_fare(rec.fare.dist_m));
}

/// 站名检索：拼音、首字母、旧站名纠错
#[test]
fn search_index() {
    let e = engine();
    let gyq = id(&e, "公园前");
    assert_eq!(e.index.resolve("gyq"), Ok(gyq));
    assert_eq!(e.index.resolve("公园前站"), Ok(gyq));
    assert!(e.index.query("gongyuan", 10).iter().any(|h| h.id == gyq));
    let hits = e.index.query("西朗", 5);
    assert_eq!(hits[0].id, id(&e, "西塱"));
    assert!(matches!(hits[0].kind, MatchKind::Fuzzy(1)));
}

/// Tarjan 割点与“逐个删点 + 并查集”暴力法一致
#[test]
fn articulation_points_match_brute_force() {
    let e = engine();
    let (cuts, bridges) = tarjan(&e.sg);
    let n = e.net.stations.len();
    for v in 0..n {
        let mut d = Dsu::new(n);
        for ed in e.sg.edges() {
            if ed.from != v && ed.to != v {
                d.union(ed.from, ed.to);
            }
        }
        let is_cut = d.set_count() > 2; // 删除 v 后，除 v 自身外仍不连通
        assert_eq!(cuts.contains(&v), is_cut, "{}", e.net.name(v));
    }
    // 环上的区间（如 体育西路—林和西）不是桥，支线末端区间是桥
    let uid_of = |a: &str, b: &str| {
        e.sg.edges().iter().find(|ed| ed.from == id(&e, a) && ed.to == id(&e, b)).unwrap().data.uid
    };
    assert!(!bridges.iter().any(|b| b.0 == uid_of("体育西路", "林和西")));
    assert!(bridges.iter().any(|b| b.0 == uid_of("机场南", "机场北")));
}

/// 介数中心性：换乘站体育西路、公园前应排在前列
#[test]
fn betweenness_highlights_hubs() {
    let e = engine();
    let b = &e.report.betweenness;
    let mut order: Vec<usize> = (0..b.len()).collect();
    order.sort_by(|&x, &y| b[y].partial_cmp(&b[x]).unwrap());
    let top5: Vec<&str> = order[..5].iter().map(|&s| e.net.name(s)).collect();
    assert!(top5.contains(&"体育西路"), "{top5:?}");
    assert!(top5.contains(&"公园前"), "{top5:?}");
}

/// 聚会点：公平目标下，最晚到达者的时间不超过任一人去其他人所在站的时间
#[test]
fn meeting_point_is_fair() {
    let e = engine();
    let none = Closures::default();
    let people = [id(&e, "西塱"), id(&e, "机场北"), id(&e, "番禺广场")];
    let best = &e.meeting(&people, 10 * 3600, &none, true)[0];
    for c in e.meeting(&people, 10 * 3600, &none, true) {
        assert!(best.max_s <= c.max_s);
    }
    assert_eq!(best.times.len(), 3);
}

/// 字典序键：距离相同时选择换乘更少的路线
#[test]
fn lexicographic_tie_break() {
    use metro_core::journey::JLabel;
    let a = JLabel { elapsed: 900, dist: 5000, transfers: 0, stops: 4 };
    let b = JLabel { elapsed: 800, dist: 5000, transfers: 1, stops: 4 };
    assert!(key_of(Criterion::Distance, &a) < key_of(Criterion::Distance, &b));
    assert!(key_of(Criterion::Time, &b) < key_of(Criterion::Time, &a));
}
