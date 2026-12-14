//! 路网结构分析
//!
//! * **Brandes 介数中心性**：有多少条最短路经过某站 —— 衡量“枢纽重要度”（客流瓶颈）。
//! * **接近中心性 / 离心率 / 图中心 / 直径**：基于 Floyd 全源最短路。
//! * **Tarjan 割点与桥**：哪个车站 / 区间一旦完全中断，路网就会被分割 —— 衡量“脆弱性”。
//! * **并查集** 统计连通分量。

use crate::dsu::Dsu;
use crate::graph::Csr;
use crate::heap::IndexedMinHeap;
use crate::shortest::{Floyd, INF, NONE};

/// 站点图的边
#[derive(Debug, Clone, Copy)]
pub struct SEdge {
    pub route: usize,
    pub seg: usize,
    /// 无向区间的唯一编号（两条方向相反的有向边共享）
    pub uid: usize,
    pub dist_m: u32,
    pub time_s: u32,
}

/// 网络分析报告
#[derive(Debug, Clone, Default)]
pub struct NetworkReport {
    pub n_stations: usize,
    pub n_segments: usize,
    pub components: usize,
    /// 直径：(距离, 站 a, 站 b)
    pub diameter: (u64, usize, usize),
    /// 半径与图中心（离心率最小的车站）
    pub radius: u64,
    pub center: Vec<usize>,
    pub eccentricity: Vec<u64>,
    /// 平均最短距离（米）
    pub avg_dist: f64,
    /// 归一化介数中心性
    pub betweenness: Vec<f64>,
    /// 接近中心性
    pub closeness: Vec<f64>,
    pub degree: Vec<usize>,
    /// 割点
    pub articulation: Vec<usize>,
    /// 桥（以区间 uid 表示）及其端点
    pub bridges: Vec<(usize, usize, usize)>,
    pub micros: f64,
}

/// Brandes 算法（带权）：对每个源点跑一次 Dijkstra，统计最短路条数 σ，
/// 再按距离从远到近回溯累加依赖值 δ。总复杂度 O(n·(m + n log n))。
pub fn brandes(g: &Csr<SEdge>, w: impl Fn(&SEdge) -> u64) -> Vec<f64> {
    let n = g.node_count();
    let mut cb = vec![0.0f64; n];
    for s in 0..n {
        let mut stack = Vec::with_capacity(n);
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut sigma = vec![0.0f64; n];
        let mut dist = vec![INF; n];
        let mut heap = IndexedMinHeap::with_capacity(n);
        sigma[s] = 1.0;
        dist[s] = 0;
        heap.push_or_decrease(s, 0u64);
        while let Some((v, dv)) = heap.pop_min() {
            stack.push(v);
            for (_, e) in g.out(v) {
                let u = e.to;
                let nd = dv + w(&e.data);
                if nd < dist[u] {
                    dist[u] = nd;
                    heap.push_or_decrease(u, nd);
                    sigma[u] = 0.0;
                    preds[u].clear();
                }
                if nd == dist[u] {
                    sigma[u] += sigma[v];
                    preds[u].push(v);
                }
            }
        }
        let mut delta = vec![0.0f64; n];
        while let Some(x) = stack.pop() {
            for &v in &preds[x] {
                delta[v] += sigma[v] / sigma[x] * (1.0 + delta[x]);
            }
            if x != s {
                cb[x] += delta[x];
            }
        }
    }
    // 无向图每条路径被正反各算一次，除以 2；再按 (n-1)(n-2)/2 归一化
    let norm = if n > 2 { ((n - 1) * (n - 2)) as f64 / 2.0 } else { 1.0 };
    cb.iter().map(|x| x / 2.0 / norm).collect()
}

/// Tarjan 算法求割点与桥（DFS 时间戳 dfn 与追溯值 low）。
/// 采用迭代式 DFS（显式栈）避免深递归；通过区间 uid 跳过“来时的那条边”，因此对重边也正确。
pub fn tarjan(g: &Csr<SEdge>) -> (Vec<usize>, Vec<(usize, usize, usize)>) {
    let n = g.node_count();
    let mut dfn = vec![0usize; n];
    let mut low = vec![0usize; n];
    let mut timer = 0usize;
    let mut is_cut = vec![false; n];
    let mut bridges = Vec::new();
    for root in 0..n {
        if dfn[root] != 0 {
            continue;
        }
        timer += 1;
        dfn[root] = timer;
        low[root] = timer;
        // 栈帧：(顶点, 入边 uid, 下一条待检查出边的编号, DFS 子树个数)
        let mut stack: Vec<(usize, usize, usize, usize)> = vec![(root, NONE, g.out_ids(root).start, 0)];
        while let Some(&(u, in_uid, next, _)) = stack.last() {
            let top = stack.len() - 1;
            if next < g.out_ids(u).end {
                stack[top].2 += 1;
                let e = g.edge(next);
                if e.data.uid == in_uid {
                    continue;
                }
                let v = e.to;
                if dfn[v] == 0 {
                    timer += 1;
                    dfn[v] = timer;
                    low[v] = timer;
                    stack[top].3 += 1;
                    stack.push((v, e.data.uid, g.out_ids(v).start, 0));
                } else {
                    low[u] = low[u].min(dfn[v]);
                }
            } else {
                let (v, uid, _, children) = stack.pop().expect("非空");
                match stack.last() {
                    Some(&(p, ..)) => {
                        low[p] = low[p].min(low[v]);
                        // 非根结点 p：存在孩子 v 使 low[v] >= dfn[p]，则 p 为割点
                        if p != root && low[v] >= dfn[p] {
                            is_cut[p] = true;
                        }
                        // low[v] > dfn[p]：v 的子树无法绕回 p 之上，边 (p,v) 是桥
                        if low[v] > dfn[p] {
                            bridges.push((uid, p, v));
                        }
                    }
                    // 根结点：有两棵及以上 DFS 子树才是割点
                    None => {
                        if children >= 2 {
                            is_cut[v] = true;
                        }
                    }
                }
            }
        }
    }
    ((0..n).filter(|&v| is_cut[v]).collect(), bridges)
}

/// 综合分析
pub fn analyze(g: &Csr<SEdge>, floyd: &Floyd) -> NetworkReport {
    let t0 = std::time::Instant::now();
    let n = g.node_count();
    let mut dsu = Dsu::new(n);
    for e in g.edges() {
        dsu.union(e.from, e.to);
    }
    let mut ecc = vec![0u64; n];
    let mut diameter = (0u64, 0usize, 0usize);
    let mut sum = 0f64;
    let mut cnt = 0usize;
    let mut closeness = vec![0.0; n];
    for i in 0..n {
        let mut tot = 0u64;
        let mut reach = 0usize;
        for j in 0..n {
            let d = floyd.dist[i][j];
            if i == j || d >= INF {
                continue;
            }
            ecc[i] = ecc[i].max(d);
            if d > diameter.0 {
                diameter = (d, i, j);
            }
            sum += d as f64;
            cnt += 1;
            tot += d;
            reach += 1;
        }
        if tot > 0 {
            closeness[i] = reach as f64 / tot as f64 * 1000.0; // 单位：1/公里
        }
    }
    let radius = ecc.iter().copied().filter(|&e| e > 0).min().unwrap_or(0);
    let center = (0..n).filter(|&v| ecc[v] == radius).collect();
    let (articulation, bridges) = tarjan(g);
    NetworkReport {
        n_stations: n,
        n_segments: g.edge_count() / 2,
        components: dsu.set_count(),
        diameter,
        radius,
        center,
        eccentricity: ecc,
        avg_dist: if cnt > 0 { sum / cnt as f64 } else { 0.0 },
        betweenness: brandes(g, |e| e.dist_m as u64),
        closeness,
        degree: (0..n).map(|v| g.degree(v)).collect(),
        articulation,
        bridges,
        micros: t0.elapsed().as_secs_f64() * 1e6,
    }
}
