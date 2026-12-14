//! 算法实验室：在站点图上对比多种最短路算法的结果与搜索空间。

use crate::engine::Engine;
use crate::shortest::{
    adjacency_matrix, astar, bfs, bidirectional_dijkstra, dijkstra_matrix, dijkstra_p2p, floyd, PathResult, Stats, INF,
};

/// 参与对比的算法
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algo {
    Matrix,
    Heap,
    Bidirectional,
    Alt,
    Bfs,
    Floyd,
}

impl Algo {
    /// 全部算法
    pub const ALL: [Algo; 6] = [Self::Matrix, Self::Heap, Self::Bidirectional, Self::Alt, Self::Bfs, Self::Floyd];

    /// 显示名
    pub fn label(self) -> &'static str {
        match self {
            Self::Matrix => "教材版 Dijkstra（邻接矩阵 O(n²)）",
            Self::Heap => "堆优化 Dijkstra（CSR+索引堆）",
            Self::Bidirectional => "双向 Dijkstra",
            Self::Alt => "ALT 启发式 A*（4 地标）",
            Self::Bfs => "BFS（最少站数，非距离）",
            Self::Floyd => "Floyd 预计算查表",
        }
    }

    /// 简称
    pub fn short(self) -> &'static str {
        match self {
            Self::Matrix => "矩阵Dijkstra",
            Self::Heap => "堆Dijkstra",
            Self::Bidirectional => "双向Dijkstra",
            Self::Alt => "ALT A*",
            Self::Bfs => "BFS",
            Self::Floyd => "Floyd查表",
        }
    }
}

/// 运行单个算法（站点图、按距离）
pub fn run_one(engine: &Engine, algo: Algo, s: usize, t: usize) -> PathResult {
    let g = &engine.sg;
    let w = |e: &crate::analysis::SEdge| e.dist_m as u64;
    match algo {
        Algo::Matrix => dijkstra_matrix(&adjacency_matrix(g, w), s, t),
        Algo::Heap => dijkstra_p2p(g, s, t, w),
        Algo::Bidirectional => bidirectional_dijkstra(g, s, t, w),
        Algo::Alt => astar(g, s, t, w, |v| engine.landmarks.h(v, t)),
        Algo::Bfs => bfs(g, s, t),
        Algo::Floyd => {
            let t0 = std::time::Instant::now();
            let d = engine.floyd.dist[s][t];
            let nodes = engine.floyd.path(s, t);
            PathResult {
                cost: (d < INF).then_some(d),
                nodes,
                stats: Stats { micros: t0.elapsed().as_secs_f64() * 1e6, ..Stats::default() },
                explored: Vec::new(),
            }
        }
    }
}

/// 重复运行 reps 次，耗时取最小值（排除冷缓存等偶然因素，单次对比更可信）
pub fn run_timed(engine: &Engine, algo: Algo, s: usize, t: usize, reps: usize) -> PathResult {
    let mut best = run_one(engine, algo, s, t);
    for _ in 1..reps.max(1) {
        let r = run_one(engine, algo, s, t);
        best.stats.micros = best.stats.micros.min(r.stats.micros);
    }
    best
}

/// 全网批量对比的一行
#[derive(Debug, Clone)]
pub struct BenchRow {
    pub algo: Algo,
    pub pairs: usize,
    pub avg_settled: f64,
    pub avg_relaxed: f64,
    pub total_us: f64,
    /// 与 Floyd（BFS 则与单位权 Floyd）结果不一致的次数
    pub mismatches: usize,
}

/// 对所有有序站对运行全部算法，统计平均搜索空间、总耗时并对拍正确性
pub fn benchmark(engine: &Engine) -> Vec<BenchRow> {
    let n = engine.net.stations.len();
    let hops = floyd(&engine.sg, |_| 1);
    let mut rows = Vec::new();
    for algo in Algo::ALL {
        let mut row = BenchRow { algo, pairs: 0, avg_settled: 0.0, avg_relaxed: 0.0, total_us: 0.0, mismatches: 0 };
        for s in 0..n {
            for t in 0..n {
                if s == t {
                    continue;
                }
                let r = run_one(engine, algo, s, t);
                let want = if algo == Algo::Bfs { hops.dist[s][t] } else { engine.floyd.dist[s][t] };
                if r.cost != (want < INF).then_some(want) {
                    row.mismatches += 1;
                }
                row.pairs += 1;
                row.avg_settled += r.stats.settled as f64;
                row.avg_relaxed += r.stats.relaxed as f64;
                row.total_us += r.stats.micros;
            }
        }
        if row.pairs > 0 {
            row.avg_settled /= row.pairs as f64;
            row.avg_relaxed /= row.pairs as f64;
        }
        if algo == Algo::Floyd {
            row.total_us += engine.floyd.micros; // 计入一次性预计算
        }
        rows.push(row);
    }
    rows
}
