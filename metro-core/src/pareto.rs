//! Pareto 多目标最短路（Martins 标号设定算法）
//!
//! ## 单目标最短路的破绽
//! “时间最短”与“换乘最少”往往是两条不同的路线，单目标算法只能给出其中一条，
//! 而且用户心中“多换乘一次值多少分钟”因人而异。
//!
//! ## 改进
//! 以 (时间, 换乘次数) 为二维代价，求出全部 **Pareto 最优**（互不支配）方案：
//! 不存在另一条路线“时间不更长且换乘不更多”。每个顶点维护一个非支配标号集合（bag），
//! 标号按 (时间, 换乘) 字典序出堆。
//!
//! 一个重要推论：对任意“换乘惩罚”P，最小化 时间 + P×换乘 的方案一定落在 Pareto 前沿上。
//! 因此只需搜索一次，界面上拖动“换乘厌恶度”滑块即可 **即时** 重新排序推荐方案。

use crate::heap::MinHeap;
use crate::journey::{JLabel, TimeModel};
use crate::shortest::{Stats, NONE};
use crate::transit::TransitGraph;
use std::time::Instant;

/// 标号池中的一个标号
#[derive(Debug, Clone, Copy)]
struct PLabel {
    node: usize,
    lab: JLabel,
    pred: usize,
    edge: usize,
    alive: bool,
}

/// a 是否支配 b（时间与换乘都不差）
fn dominates(a: &JLabel, b: &JLabel) -> bool {
    a.elapsed <= b.elapsed && a.transfers <= b.transfers
}

/// 求起点到终点的全部 Pareto 最优行程（返回各方案的边序列，按时间升序）
pub fn pareto_search(
    tg: &TransitGraph,
    tm: &TimeModel,
    origin: usize,
    dest: usize,
    max_transfers: u16,
) -> (Vec<Vec<usize>>, Stats) {
    let t0 = Instant::now();
    let mut st = Stats::default();
    let n = tg.g.node_count();
    let target = tg.hall_out(dest);
    let mut pool: Vec<PLabel> = Vec::new();
    let mut bags: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut heap: MinHeap<(u32, u16, usize)> = MinHeap::new();
    let mut results: Vec<usize> = Vec::new();

    let src = tg.hall_in(origin);
    pool.push(PLabel { node: src, lab: JLabel::default(), pred: NONE, edge: NONE, alive: true });
    bags[src].push(0);
    heap.push((0, 0, 0));

    while let Some((_, _, id)) = heap.pop() {
        let cur = pool[id];
        if !cur.alive {
            continue;
        }
        st.settled += 1;
        if cur.node == target {
            results.push(id);
            continue;
        }
        for (eid, e) in tg.g.out(cur.node) {
            st.relaxed += 1;
            let Some(nl) = tm.extend(&e.data, &cur.lab) else { continue };
            if nl.transfers > max_transfers {
                continue;
            }
            // 终点剪枝：若已被终点处的某个方案支配，则不可能更优
            if bags[target].iter().any(|&b| dominates(&pool[b].lab, &nl)) {
                continue;
            }
            let v = e.to;
            if bags[v].iter().any(|&b| dominates(&pool[b].lab, &nl)) {
                continue;
            }
            // 删除被新标号支配的旧标号
            let mut keep = Vec::with_capacity(bags[v].len() + 1);
            for &b in &bags[v] {
                if dominates(&nl, &pool[b].lab) {
                    pool[b].alive = false;
                } else {
                    keep.push(b);
                }
            }
            let nid = pool.len();
            pool.push(PLabel { node: v, lab: nl, pred: id, edge: eid, alive: true });
            keep.push(nid);
            bags[v] = keep;
            heap.push((nl.elapsed, nl.transfers, nid));
            st.improved += 1;
            st.max_frontier = st.max_frontier.max(heap.len());
        }
    }

    let mut paths = Vec::new();
    for id in results {
        if !pool[id].alive {
            continue;
        }
        let mut edges = Vec::new();
        let mut cur = id;
        while pool[cur].pred != NONE {
            edges.push(pool[cur].edge);
            cur = pool[cur].pred;
        }
        edges.reverse();
        paths.push(edges);
    }
    (paths, st.finish(t0))
}
