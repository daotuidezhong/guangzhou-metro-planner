//! 最短路算法族（全部手写）
//!
//! | 算法 | 复杂度 | 作用 |
//! |---|---|---|
//! | [`dijkstra_matrix`] 教材版 Dijkstra（邻接矩阵 + 线性找最小） | O(n²) | 基线对照 |
//! | [`dijkstra`] 通用堆优化 Dijkstra（CSR + 索引堆 + 提前终止 + 多源） | O((n+m) log n) | 所有出行规划的引擎 |
//! | [`bidirectional_dijkstra`] 双向 Dijkstra | 搜索空间约减半 | 点对点加速 |
//! | [`astar`] + [`Landmarks`] ALT 启发式 A* | 搜索空间显著缩小 | 点对点加速 |
//! | [`bfs`] 广度优先搜索 | O(n+m) | 最少站数 |
//! | [`zero_one_bfs`] 0-1 BFS（双端队列） | O(n+m) | 最少换乘次数 |
//! | [`floyd`] Floyd–Warshall | O(n³) | 全源最短路、网络分析、对拍校验 |

use crate::graph::{Csr, Edge};
use crate::heap::IndexedMinHeap;
use crate::queue::RingDeque;
use std::time::Instant;

/// “无”标记（无前驱、无顶点）
pub const NONE: usize = usize::MAX;
/// 无穷大距离
pub const INF: u64 = u64::MAX / 4;

/// 搜索过程统计，用于算法对比实验
#[derive(Debug, Clone, Default)]
pub struct Stats {
    /// 出堆（确定最短距离）的顶点数 —— 衡量“搜索空间”
    pub settled: usize,
    /// 检查过的边数
    pub relaxed: usize,
    /// 成功松弛（距离被更新）的次数
    pub improved: usize,
    /// 优先队列的最大规模
    pub max_frontier: usize,
    /// 耗时（微秒）
    pub micros: f64,
}

impl Stats {
    /// 记录耗时并返回
    pub(crate) fn finish(mut self, t0: Instant) -> Self {
        self.micros = t0.elapsed().as_secs_f64() * 1e6;
        self
    }
}

/// 通用 Dijkstra 的结果：最短路树
#[derive(Debug, Clone)]
pub struct Tree<L> {
    /// 每个顶点的最优标号（None 表示未到达）
    pub label: Vec<Option<L>>,
    /// 每个顶点的前驱边编号
    pub parent: Vec<usize>,
    /// 顶点出堆顺序（可视化“搜索空间”）
    pub order: Vec<usize>,
    /// 命中的目标顶点（若设置了目标）
    pub reached: Option<usize>,
    pub stats: Stats,
}

impl<L: Copy> Tree<L> {
    /// 回溯前驱边，得到从源点到 target 的边序列
    pub fn edge_path<E>(&self, g: &Csr<E>, target: usize) -> Option<Vec<usize>> {
        self.label[target]?;
        let mut path = Vec::new();
        let mut v = target;
        while self.parent[v] != NONE {
            let e = self.parent[v];
            path.push(e);
            v = g.edge(e).from;
        }
        path.reverse();
        Some(path)
    }

    /// 回溯得到顶点序列
    pub fn node_path<E>(&self, g: &Csr<E>, target: usize) -> Option<Vec<usize>> {
        let edges = self.edge_path(g, target)?;
        let mut nodes = Vec::with_capacity(edges.len() + 1);
        match edges.first() {
            Some(&e) => nodes.push(g.edge(e).from),
            None => nodes.push(target),
        }
        nodes.extend(edges.iter().map(|&e| g.edge(e).to));
        Some(nodes)
    }
}

/// **通用堆优化 Dijkstra**（本项目所有出行规划的核心引擎）
///
/// * `sources`：多源起点及其初始标号（多源 = 同时从多个站台出发）
/// * `key`：从标号提取用于比较的键。键可以是元组，实现 **字典序多目标**，
///   例如 (换乘次数, 时间) 表示“先少换乘，再比时间”。
/// * `relax`：给定边与当前标号，返回经过该边后的新标号；返回 `None` 表示此边不可通行
///   （封站、区间中断、末班车已过……）。标号可以依赖当前时刻，从而支持 **时间依赖** 权值。
/// * `is_target`：命中任一目标即 **提前终止**；全部返回 false 时求整棵最短路树。
///
/// 正确性前提：`key(relax(e, l)) >= key(l)`（非负权）且对时间满足 FIFO（先到先走）。
pub fn dijkstra<E, L, K>(
    g: &Csr<E>,
    sources: &[(usize, L)],
    key: impl Fn(&L) -> K,
    mut relax: impl FnMut(usize, &Edge<E>, &L) -> Option<L>,
    is_target: impl Fn(usize) -> bool,
) -> Tree<L>
where
    L: Copy,
    K: Ord + Copy,
{
    let t0 = Instant::now();
    let n = g.node_count();
    let mut label: Vec<Option<L>> = vec![None; n];
    let mut parent = vec![NONE; n];
    let mut done = vec![false; n];
    let mut order = Vec::new();
    let mut heap = IndexedMinHeap::with_capacity(n);
    let mut st = Stats::default();
    let mut reached = None;

    for &(s, l) in sources {
        let better = match &label[s] {
            None => true,
            Some(old) => key(&l) < key(old),
        };
        if better {
            label[s] = Some(l);
            heap.push_or_decrease(s, key(&l));
        }
    }
    while let Some((u, _)) = heap.pop_min() {
        done[u] = true;
        order.push(u);
        st.settled += 1;
        if is_target(u) {
            reached = Some(u);
            break;
        }
        let lu = label[u].expect("出堆顶点必有标号");
        for (eid, e) in g.out(u) {
            st.relaxed += 1;
            if done[e.to] {
                continue;
            }
            let Some(nl) = relax(eid, e, &lu) else { continue };
            let nk = key(&nl);
            let better = match &label[e.to] {
                None => true,
                Some(old) => nk < key(old),
            };
            if better {
                label[e.to] = Some(nl);
                parent[e.to] = eid;
                heap.push_or_decrease(e.to, nk);
                st.improved += 1;
                st.max_frontier = st.max_frontier.max(heap.len());
            }
        }
    }
    Tree { label, parent, order, reached, stats: st.finish(t0) }
}

/// 单一非负整数权的便捷版 Dijkstra（源点 s，可选目标 t）
pub fn dijkstra_simple<E>(g: &Csr<E>, s: usize, t: Option<usize>, w: impl Fn(&E) -> u64) -> Tree<u64> {
    dijkstra(g, &[(s, 0u64)], |l| *l, |_, e, l| Some(l + w(&e.data)), |v| Some(v) == t)
}

/// 点对点最短路的统一结果（用于算法对比）
#[derive(Debug, Clone, Default)]
pub struct PathResult {
    pub cost: Option<u64>,
    pub nodes: Vec<usize>,
    pub stats: Stats,
    /// 被搜索（出堆/出队）过的顶点，用于在地图上可视化搜索空间
    pub explored: Vec<usize>,
}

/// 由邻接表生成邻接矩阵（INF 表示无边；多重边取最小）
pub fn adjacency_matrix<E>(g: &Csr<E>, w: impl Fn(&E) -> u64) -> Vec<Vec<u64>> {
    let n = g.node_count();
    let mut m = vec![vec![INF; n]; n];
    for (i, row) in m.iter_mut().enumerate() {
        row[i] = 0;
    }
    for e in g.edges() {
        let x = w(&e.data);
        if x < m[e.from][e.to] {
            m[e.from][e.to] = x;
        }
    }
    m
}

/// **教材版 Dijkstra**：邻接矩阵 + 每轮线性扫描找最小，O(n²)。作为对照基线。
pub fn dijkstra_matrix(mat: &[Vec<u64>], s: usize, t: usize) -> PathResult {
    let t0 = Instant::now();
    let n = mat.len();
    let mut dist = vec![INF; n];
    let mut prev = vec![NONE; n];
    let mut done = vec![false; n];
    let mut st = Stats::default();
    let mut explored = Vec::new();
    dist[s] = 0;
    for _ in 0..n {
        // 线性扫描找未确定顶点中距离最小者
        let mut u = NONE;
        for v in 0..n {
            if !done[v] && dist[v] < INF && (u == NONE || dist[v] < dist[u]) {
                u = v;
            }
        }
        if u == NONE {
            break;
        }
        done[u] = true;
        explored.push(u);
        st.settled += 1;
        if u == t {
            break;
        }
        for v in 0..n {
            st.relaxed += 1; // 矩阵版要检查整行
            if !done[v] && mat[u][v] < INF && dist[u] + mat[u][v] < dist[v] {
                dist[v] = dist[u] + mat[u][v];
                prev[v] = u;
                st.improved += 1;
            }
        }
    }
    let cost = (dist[t] < INF).then_some(dist[t]);
    let mut nodes = Vec::new();
    if cost.is_some() {
        let mut v = t;
        while v != NONE {
            nodes.push(v);
            v = prev[v];
        }
        nodes.reverse();
    }
    PathResult { cost, nodes, stats: st.finish(t0), explored }
}

/// 堆优化 Dijkstra 的点对点版本（带提前终止），返回统一结果
pub fn dijkstra_p2p<E>(g: &Csr<E>, s: usize, t: usize, w: impl Fn(&E) -> u64) -> PathResult {
    let tree = dijkstra_simple(g, s, Some(t), w);
    PathResult {
        cost: tree.label[t].filter(|_| tree.reached == Some(t)),
        nodes: tree.node_path(g, t).unwrap_or_default(),
        explored: tree.order.clone(),
        stats: tree.stats,
    }
}

/// **双向 Dijkstra**（要求图为对称的无向图）：从起点、终点同时搜索，
/// 当两侧堆顶之和 ≥ 当前最优 μ 时停止。搜索“半径”约减半，面积约为单向的一半。
pub fn bidirectional_dijkstra<E>(g: &Csr<E>, s: usize, t: usize, w: impl Fn(&E) -> u64) -> PathResult {
    let t0 = Instant::now();
    let n = g.node_count();
    let mut st = Stats::default();
    if s == t {
        return PathResult { cost: Some(0), nodes: vec![s], stats: st.finish(t0), explored: vec![s] };
    }
    let mut dist = [vec![INF; n], vec![INF; n]];
    let mut prev = [vec![NONE; n], vec![NONE; n]];
    let mut done = [vec![false; n], vec![false; n]];
    let mut heap = [IndexedMinHeap::with_capacity(n), IndexedMinHeap::with_capacity(n)];
    let mut explored = Vec::new();
    dist[0][s] = 0;
    dist[1][t] = 0;
    heap[0].push_or_decrease(s, 0u64);
    heap[1].push_or_decrease(t, 0u64);
    let mut mu = INF;
    let mut meet = NONE;
    while let (Some(kf), Some(kb)) = (heap[0].peek_key(), heap[1].peek_key()) {
        if kf + kb >= mu {
            break;
        }
        // 每次扩展堆顶较小的一侧（平衡两侧搜索）
        let side = if kf <= kb { 0 } else { 1 };
        let (u, du) = heap[side].pop_min().expect("非空");
        done[side][u] = true;
        explored.push(u);
        st.settled += 1;
        for (_, e) in g.out(u) {
            st.relaxed += 1;
            let v = e.to;
            if done[side][v] {
                continue;
            }
            let nd = du + w(&e.data);
            if nd < dist[side][v] {
                dist[side][v] = nd;
                prev[side][v] = u;
                heap[side].push_or_decrease(v, nd);
                st.improved += 1;
            }
            let other = dist[1 - side][v];
            if other < INF && nd + other < mu {
                mu = nd + other;
                meet = v;
            }
        }
        st.max_frontier = st.max_frontier.max(heap[0].len() + heap[1].len());
    }
    let mut nodes = Vec::new();
    if meet != NONE {
        let mut v = meet;
        while v != NONE {
            nodes.push(v);
            v = prev[0][v];
        }
        nodes.reverse();
        let mut v = prev[1][meet];
        while v != NONE {
            nodes.push(v);
            v = prev[1][v];
        }
    }
    PathResult { cost: (mu < INF).then_some(mu), nodes, stats: st.finish(t0), explored }
}

/// ALT 算法的“地标”：预先算好每个地标到所有顶点的距离
#[derive(Debug, Clone, Default)]
pub struct Landmarks {
    pub ids: Vec<usize>,
    /// dist[i][v] = 地标 i 到顶点 v 的最短距离
    pub dist: Vec<Vec<u64>>,
}

impl Landmarks {
    /// 最远点选取法：第一个地标取离 0 号顶点最远者，之后每次取“到已选地标的最小距离”最大的顶点，
    /// 使地标尽量分布在路网边缘（如机场北、番禺广场、广州南站、西塱）。
    pub fn select<E>(g: &Csr<E>, k: usize, w: impl Fn(&E) -> u64 + Copy) -> Self {
        let n = g.node_count();
        if n == 0 || k == 0 {
            return Self::default();
        }
        let full = |s: usize| -> Vec<u64> {
            dijkstra_simple(g, s, None, w).label.iter().map(|l| l.unwrap_or(INF)).collect()
        };
        let d0 = full(0);
        let first = (0..n).filter(|&v| d0[v] < INF).max_by_key(|&v| d0[v]).unwrap_or(0);
        let mut lm = Self::default();
        let mut mind = vec![INF; n];
        let mut next = first;
        for _ in 0..k.min(n) {
            let d = full(next);
            for v in 0..n {
                mind[v] = mind[v].min(d[v]);
            }
            lm.ids.push(next);
            lm.dist.push(d);
            let cand = (0..n).filter(|&v| mind[v] < INF && !lm.ids.contains(&v)).max_by_key(|&v| mind[v]);
            match cand {
                Some(c) => next = c,
                None => break,
            }
        }
        lm
    }

    /// 启发函数 h(v) = max_L |d(L,t) − d(L,v)|（三角不等式给出的下界，可采纳且一致）
    pub fn h(&self, v: usize, t: usize) -> u64 {
        let mut best = 0;
        for d in &self.dist {
            let (a, b) = (d[t], d[v]);
            if a >= INF || b >= INF {
                continue;
            }
            best = best.max(a.abs_diff(b));
        }
        best
    }
}

/// **A\* 搜索**：以 f = g + h 为键；h 一致时每个顶点只需出堆一次。
pub fn astar<E>(g: &Csr<E>, s: usize, t: usize, w: impl Fn(&E) -> u64, h: impl Fn(usize) -> u64) -> PathResult {
    let t0 = Instant::now();
    let n = g.node_count();
    let mut gs = vec![INF; n];
    let mut prev = vec![NONE; n];
    let mut done = vec![false; n];
    let mut heap = IndexedMinHeap::with_capacity(n);
    let mut st = Stats::default();
    let mut explored = Vec::new();
    gs[s] = 0;
    heap.push_or_decrease(s, (h(s), h(s)));
    while let Some((u, _)) = heap.pop_min() {
        done[u] = true;
        explored.push(u);
        st.settled += 1;
        if u == t {
            break;
        }
        for (_, e) in g.out(u) {
            st.relaxed += 1;
            let v = e.to;
            if done[v] {
                continue;
            }
            let ng = gs[u] + w(&e.data);
            if ng < gs[v] {
                gs[v] = ng;
                prev[v] = u;
                let hv = h(v);
                // 键 (f, h)：f 相同时优先扩展更接近终点者
                heap.push_or_decrease(v, (ng + hv, hv));
                st.improved += 1;
                st.max_frontier = st.max_frontier.max(heap.len());
            }
        }
    }
    let cost = (gs[t] < INF).then_some(gs[t]);
    let mut nodes = Vec::new();
    if cost.is_some() {
        let mut v = t;
        while v != NONE {
            nodes.push(v);
            v = prev[v];
        }
        nodes.reverse();
    }
    PathResult { cost, nodes, stats: st.finish(t0), explored }
}

/// **BFS**：无权图最短路（最少经过站数）
pub fn bfs<E>(g: &Csr<E>, s: usize, t: usize) -> PathResult {
    let t0 = Instant::now();
    let n = g.node_count();
    let mut dist = vec![INF; n];
    let mut prev = vec![NONE; n];
    let mut q = RingDeque::with_capacity(n);
    let mut st = Stats::default();
    let mut explored = Vec::new();
    dist[s] = 0;
    q.push_back(s);
    while let Some(u) = q.pop_front() {
        explored.push(u);
        st.settled += 1;
        if u == t {
            break;
        }
        for (_, e) in g.out(u) {
            st.relaxed += 1;
            if dist[e.to] == INF {
                dist[e.to] = dist[u] + 1;
                prev[e.to] = u;
                q.push_back(e.to);
                st.improved += 1;
            }
        }
        st.max_frontier = st.max_frontier.max(q.len());
    }
    let cost = (dist[t] < INF).then_some(dist[t]);
    let mut nodes = Vec::new();
    if cost.is_some() {
        let mut v = t;
        while v != NONE {
            nodes.push(v);
            v = prev[v];
        }
        nodes.reverse();
    }
    PathResult { cost, nodes, stats: st.finish(t0), explored }
}

/// **0-1 BFS**：边权只有 0/1 时，用双端队列代替堆（权 0 入队头、权 1 入队尾），O(n+m)。
/// 本项目用它在换乘分层图上求“最少换乘次数”（乘车边权 0，换乘边权 1）。
/// 返回每个顶点的最小代价（INF 表示不可达）。
pub fn zero_one_bfs<E>(g: &Csr<E>, sources: &[usize], w01: impl Fn(usize, &Edge<E>) -> Option<u8>) -> Vec<u64> {
    let n = g.node_count();
    let mut dist = vec![INF; n];
    let mut q = RingDeque::with_capacity(n);
    for &s in sources {
        dist[s] = 0;
        q.push_back(s);
    }
    while let Some(u) = q.pop_front() {
        for (eid, e) in g.out(u) {
            let Some(w) = w01(eid, e) else { continue };
            let nd = dist[u] + w as u64;
            if nd < dist[e.to] {
                dist[e.to] = nd;
                if w == 0 {
                    q.push_front(e.to);
                } else {
                    q.push_back(e.to);
                }
            }
        }
    }
    dist
}

/// Floyd–Warshall 全源最短路结果
#[derive(Debug, Clone)]
pub struct Floyd {
    pub dist: Vec<Vec<u64>>,
    /// next[i][j]：从 i 到 j 最短路上 i 的下一个顶点
    pub next: Vec<Vec<usize>>,
    pub micros: f64,
}

impl Floyd {
    /// 还原 i → j 的顶点序列
    pub fn path(&self, i: usize, j: usize) -> Vec<usize> {
        if self.dist[i][j] >= INF {
            return Vec::new();
        }
        let mut p = vec![i];
        let mut u = i;
        while u != j {
            u = self.next[u][j];
            p.push(u);
        }
        p
    }
}

/// **Floyd–Warshall**：动态规划求全源最短路，O(n³)
pub fn floyd<E>(g: &Csr<E>, w: impl Fn(&E) -> u64) -> Floyd {
    let t0 = Instant::now();
    let n = g.node_count();
    let mut dist = adjacency_matrix(g, w);
    let mut next = vec![vec![NONE; n]; n];
    for i in 0..n {
        for j in 0..n {
            if dist[i][j] < INF {
                next[i][j] = j;
            }
        }
    }
    for k in 0..n {
        for i in 0..n {
            let dik = dist[i][k];
            if dik >= INF {
                continue;
            }
            for j in 0..n {
                let cand = dik + dist[k][j];
                if cand < dist[i][j] {
                    dist[i][j] = cand;
                    next[i][j] = next[i][k];
                }
            }
        }
    }
    Floyd { dist, next, micros: t0.elapsed().as_secs_f64() * 1e6 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 33
    }

    /// 随机无向图（可能不连通）
    fn random_graph(seed: u64, n: usize, m: usize) -> Csr<u64> {
        let mut s = seed;
        let mut list = Vec::new();
        for _ in 0..m {
            let a = (lcg(&mut s) % n as u64) as usize;
            let b = (lcg(&mut s) % n as u64) as usize;
            if a == b {
                continue;
            }
            let w = 1 + lcg(&mut s) % 50;
            list.push(Edge { from: a, to: b, data: w });
            list.push(Edge { from: b, to: a, data: w });
        }
        Csr::from_edges(n, list)
    }

    /// 对拍：所有点对算法与 Floyd 结果一致，且路径代价自洽
    #[test]
    fn all_algorithms_agree_with_floyd() {
        for seed in 1..15 {
            let g = random_graph(seed, 40, 70);
            let fl = floyd(&g, |w| *w);
            let mat = adjacency_matrix(&g, |w| *w);
            let lm = Landmarks::select(&g, 3, |w| *w);
            for s in 0..g.node_count() {
                for t in 0..g.node_count() {
                    let want = (fl.dist[s][t] < INF).then_some(fl.dist[s][t]);
                    let a = dijkstra_p2p(&g, s, t, |w| *w);
                    let b = bidirectional_dijkstra(&g, s, t, |w| *w);
                    let c = astar(&g, s, t, |w| *w, |v| lm.h(v, t));
                    let d = dijkstra_matrix(&mat, s, t);
                    assert_eq!(a.cost, want, "dijkstra {s}->{t}");
                    assert_eq!(b.cost, want, "bidirectional {s}->{t}");
                    assert_eq!(c.cost, want, "alt {s}->{t}");
                    assert_eq!(d.cost, want, "matrix {s}->{t}");
                    for r in [&a, &b, &c, &d] {
                        if let Some(cost) = r.cost {
                            assert_eq!(r.nodes.first(), Some(&s));
                            assert_eq!(r.nodes.last(), Some(&t));
                            let sum: u64 = r.nodes.windows(2).map(|p| mat[p[0]][p[1]]).sum();
                            assert_eq!(sum, cost);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn bfs_and_zero_one() {
        let g = random_graph(99, 30, 60);
        let unit = floyd(&g, |_| 1);
        for s in 0..30 {
            let d01 = zero_one_bfs(&g, &[s], |_, _| Some(1));
            for (t, &d) in d01.iter().enumerate() {
                let r = bfs(&g, s, t);
                let want = (unit.dist[s][t] < INF).then_some(unit.dist[s][t]);
                assert_eq!(r.cost, want);
                assert_eq!(d, unit.dist[s][t]);
            }
        }
    }
}
