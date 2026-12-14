//! 换乘分层图（“拆点”建模）
//!
//! ## 普通站点图的破绽
//! 把车站当顶点、区间当边时，**图中根本没有“换乘”这个概念**：
//! 路过换乘站不换车与在此换车的代价相同，所以“距离最短”的路线常常换乘多次，
//! 而真实耗时（候车 + 换乘步行）却更长；也无法表达“车站关闭但列车可以通过”。
//!
//! ## 改进：按（车站, 线路, 方向）拆点
//! * **站台顶点** `Platform(s, r, d)`：在车站 s、线路 r、方向 d 的站台上（或车上）。
//! * **进站顶点** `HallIn(s)`：只有出边（起点）；**出站顶点** `HallOut(s)`：只有入边（终点）。
//!   两者分开后，路径不可能“出站再进站”来绕开换乘代价。
//! * 边的类型：
//!   - `Board`   进站候车：HallIn(s) → Platform(s,r,d)，代价 = 进站步行 + 期望候车
//!   - `Ride`    乘车：Platform(sᵢ,r,d) → Platform(sᵢ₊₁,r,d)，代价 = 区间运行 + 停站
//!   - `Transfer`换乘：Platform(s,r₁,d₁) → Platform(s,r₂,d₂)，代价 = 换乘步行 + 期望候车
//!   - `Alight`  出站：Platform(s,r,d) → HallOut(s)，代价 = 出站步行
//!
//! 于是“换乘次数”= 路径上 Transfer 边的条数；“车站封闭”= 删除该站的
//! Board/Alight/Transfer 边但保留 Ride 边（列车通过不停车）。

use crate::graph::{Csr, Edge};
use crate::model::Network;

/// 分层图中边的类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TKind {
    Board,
    Ride,
    Transfer,
    Alight,
}

/// 分层图的边
#[derive(Debug, Clone, Copy)]
pub struct TEdge {
    pub kind: TKind,
    /// 发生地车站（Ride 为出发站）
    pub station: usize,
    /// 目标线路（Board/Transfer：上哪条线；Ride/Alight：所在线路）
    pub route: usize,
    pub dir: u8,
    /// `station` 在 `route` 中的序号
    pub idx: usize,
    /// Transfer：由哪条线路换出
    pub from_route: usize,
    /// Ride：区间序号
    pub seg: usize,
    /// 距离（米），仅 Ride 非零
    pub dist_m: u32,
    /// 固定时间部分（秒）：运行时间 / 步行时间
    pub base_s: u32,
}

/// 分层图顶点的含义
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TNode {
    HallIn(usize),
    HallOut(usize),
    Platform { station: usize, route: usize, dir: u8, idx: usize },
}

/// 换乘分层图
#[derive(Debug, Clone)]
pub struct TransitGraph {
    pub g: Csr<TEdge>,
    pub nodes: Vec<TNode>,
    /// plat[r][idx][dir] = 站台顶点编号
    pub plat: Vec<Vec<[usize; 2]>>,
    n_stations: usize,
}

impl TransitGraph {
    /// 由路网建立分层图
    pub fn build(net: &Network) -> Self {
        let ns = net.stations.len();
        let mut nodes: Vec<TNode> = (0..ns).map(TNode::HallIn).chain((0..ns).map(TNode::HallOut)).collect();
        let mut plat = Vec::with_capacity(net.routes.len());
        for r in &net.routes {
            let mut per = Vec::with_capacity(r.stations.len());
            for (idx, &s) in r.stations.iter().enumerate() {
                let mut pair = [0usize; 2];
                for (dir, slot) in pair.iter_mut().enumerate() {
                    *slot = nodes.len();
                    nodes.push(TNode::Platform { station: s, route: r.id, dir: dir as u8, idx });
                }
                per.push(pair);
            }
            plat.push(per);
        }

        // 在 (r, idx, dir) 能否继续向前开 / 能否由前一站开到
        let can_depart = |len: usize, idx: usize, dir: u8| if dir == 0 { idx + 1 < len } else { idx > 0 };
        let can_arrive = |len: usize, idx: usize, dir: u8| if dir == 0 { idx > 0 } else { idx + 1 < len };

        let mut list: Vec<Edge<TEdge>> = Vec::new();
        let blank = TEdge {
            kind: TKind::Ride,
            station: 0,
            route: 0,
            dir: 0,
            idx: 0,
            from_route: usize::MAX,
            seg: usize::MAX,
            dist_m: 0,
            base_s: 0,
        };
        for r in &net.routes {
            let len = r.stations.len();
            for (idx, &s) in r.stations.iter().enumerate() {
                for dir in 0..2u8 {
                    let p = plat[r.id][idx][dir as usize];
                    if can_depart(len, idx, dir) {
                        list.push(Edge {
                            from: s,
                            to: p,
                            data: TEdge { kind: TKind::Board, station: s, route: r.id, dir, idx, base_s: net.entry_s, ..blank },
                        });
                    }
                    if can_arrive(len, idx, dir) {
                        list.push(Edge {
                            from: p,
                            to: ns + s,
                            data: TEdge { kind: TKind::Alight, station: s, route: r.id, dir, idx, base_s: net.exit_s, ..blank },
                        });
                    }
                }
                // 乘车边
                if idx + 1 < len {
                    let s2 = r.stations[idx + 1];
                    let base = TEdge {
                        kind: TKind::Ride,
                        route: r.id,
                        seg: idx,
                        dist_m: r.seg_m[idx],
                        base_s: r.ride_s[idx],
                        ..blank
                    };
                    list.push(Edge {
                        from: plat[r.id][idx][0],
                        to: plat[r.id][idx + 1][0],
                        data: TEdge { station: s, dir: 0, idx, ..base },
                    });
                    list.push(Edge {
                        from: plat[r.id][idx + 1][1],
                        to: plat[r.id][idx][1],
                        data: TEdge { station: s2, dir: 1, idx: idx + 1, ..base },
                    });
                }
            }
        }
        // 换乘边：同一车站不同线路的站台之间
        for st in &net.stations {
            for &(r1, i1) in &st.routes {
                for &(r2, i2) in &st.routes {
                    if r1 == r2 {
                        continue;
                    }
                    let (l1, l2) = (net.routes[r1].stations.len(), net.routes[r2].stations.len());
                    for d1 in 0..2u8 {
                        if !can_arrive(l1, i1, d1) {
                            continue;
                        }
                        for d2 in 0..2u8 {
                            if !can_depart(l2, i2, d2) {
                                continue;
                            }
                            list.push(Edge {
                                from: plat[r1][i1][d1 as usize],
                                to: plat[r2][i2][d2 as usize],
                                data: TEdge {
                                    kind: TKind::Transfer,
                                    station: st.id,
                                    route: r2,
                                    dir: d2,
                                    idx: i2,
                                    from_route: r1,
                                    base_s: net.transfer_time(st.id, r1, r2),
                                    ..blank
                                },
                            });
                        }
                    }
                }
            }
        }
        let g = Csr::from_edges(nodes.len(), list);
        Self { g, nodes, plat, n_stations: ns }
    }

    /// 车站 s 的进站顶点
    pub fn hall_in(&self, s: usize) -> usize {
        s
    }

    /// 车站 s 的出站顶点
    pub fn hall_out(&self, s: usize) -> usize {
        self.n_stations + s
    }

    /// 顶点所属车站
    pub fn station_of(&self, v: usize) -> usize {
        match self.nodes[v] {
            TNode::HallIn(s) | TNode::HallOut(s) => s,
            TNode::Platform { station, .. } => station,
        }
    }

    /// 车站数
    pub fn station_count(&self) -> usize {
        self.n_stations
    }
}
