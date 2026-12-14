//! Yen K 短路算法：求前 K 条“无环”的较优路线（备选路线）。
//!
//! 第 k 条路线由第 k−1 条路线在某个“偏离点”处分叉得到：
//! 固定偏离点之前的“根路径”，禁止根路径上已有路线在偏离点使用的下一条边、
//! 并禁止回到根路径经过的车站，再从偏离点用 Dijkstra 求“支路径”。
//! 所有候选放入最小堆，每轮取出最优者。
//!
//! 本实现运行在 **时间依赖的换乘分层图** 上：偏离点的初始标号由根路径重放代价模型得到。

use crate::heap::MinHeap;
use crate::journey::{is_station_simple, key_of, Criterion, JLabel, TimeModel};
use crate::shortest::dijkstra;
use crate::transit::{TKind, TransitGraph};
use std::collections::HashSet;

/// 沿边序列重放代价模型，得到每个顶点处的标号（长度 = 边数 + 1）
fn replay(tg: &TransitGraph, tm: &TimeModel, edges: &[usize]) -> Option<Vec<JLabel>> {
    let mut labels = vec![JLabel::default()];
    for &e in edges {
        let next = tm.extend(&tg.g.edge(e).data, labels.last().expect("非空"))?;
        labels.push(next);
    }
    Some(labels)
}

/// 求前 k 条按 `crit` 排序的路线（边序列）
pub fn k_shortest(
    tg: &TransitGraph,
    tm: &TimeModel,
    origin: usize,
    dest: usize,
    k: usize,
    crit: Criterion,
) -> Vec<Vec<usize>> {
    let src = tg.hall_in(origin);
    let target = tg.hall_out(dest);
    let first = dijkstra(
        &tg.g,
        &[(src, JLabel::default())],
        |l| key_of(crit, l),
        |_, e, l| tm.extend(&e.data, l),
        |v| v == target,
    );
    let Some(p0) = first.edge_path(&tg.g, target).filter(|_| first.reached == Some(target)) else {
        return Vec::new();
    };
    let mut accepted: Vec<Vec<usize>> = vec![p0];
    let mut seen: HashSet<Vec<usize>> = HashSet::new();
    seen.insert(accepted[0].clone());
    let mut cand_heap: MinHeap<((u64, u64, u64), usize)> = MinHeap::new();
    let mut cands: Vec<Vec<usize>> = Vec::new();

    while accepted.len() < k {
        let prev = accepted.last().expect("非空").clone();
        let Some(labels) = replay(tg, tm, &prev) else { break };
        // 路径的顶点序列
        let mut nodes = vec![src];
        nodes.extend(prev.iter().map(|&e| tg.g.edge(e).to));
        for i in 0..prev.len() {
            let spur = nodes[i];
            let root = &prev[..i];
            // 1) 禁止与已接受路线共享根路径时使用相同的下一条边
            let mut banned_edges = HashSet::new();
            for p in &accepted {
                if p.len() > i && &p[..i] == root {
                    banned_edges.insert(p[i]);
                }
            }
            // 2) 禁止回到根路径上的车站（偏离点所在车站除外，可在此换乘）
            let spur_station = tg.station_of(spur);
            let mut banned_station = vec![false; tg.station_count()];
            for &v in &nodes[..i] {
                let s = tg.station_of(v);
                if s != spur_station {
                    banned_station[s] = true;
                }
            }
            let root_nodes: HashSet<usize> = nodes[..i].iter().copied().collect();
            // 3) 支路径中两条非乘车边（进站/换乘/出站）不得相邻：
            //    否则偏离点的直接换乘边被禁后，Dijkstra 会选“1→3→3北 连换两次”这种
            //    原地折腾的路线，被过滤后这个偏离点就产生不了真正的备选（如去下一站换乘）。
            //    做法是把“上一条边是否乘车”放进标号里一起搜索。
            let may_walk = i == 0 || tg.g.edge(prev[i - 1]).data.kind == TKind::Ride;
            let spur_tree = dijkstra(
                &tg.g,
                &[(spur, (labels[i], may_walk))],
                |l| key_of(crit, &l.0),
                |eid, e, l| {
                    if banned_edges.contains(&eid) || root_nodes.contains(&e.to) || banned_station[tg.station_of(e.to)] {
                        return None;
                    }
                    let ride = e.data.kind == TKind::Ride;
                    if !ride && !l.1 {
                        return None;
                    }
                    Some((tm.extend(&e.data, &l.0)?, ride))
                },
                |v| v == target,
            );
            if spur_tree.reached != Some(target) {
                continue;
            }
            let Some(spur_path) = spur_tree.edge_path(&tg.g, target) else { continue };
            let mut total = root.to_vec();
            total.extend(spur_path);
            if seen.contains(&total) || !is_station_simple(tg, &total) {
                continue;
            }
            let Some(ls) = replay(tg, tm, &total) else { continue };
            seen.insert(total.clone());
            cand_heap.push((key_of(crit, ls.last().expect("非空")), cands.len()));
            cands.push(total);
        }
        match cand_heap.pop() {
            Some((_, idx)) => accepted.push(std::mem::take(&mut cands[idx])),
            None => break,
        }
    }
    accepted
}
