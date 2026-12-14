//! # metro-core —— 地铁路线规划核心算法库
//!
//! 本 crate **不依赖任何第三方库**：图结构、堆、队列、Trie、并查集，以及
//! Dijkstra / 双向 Dijkstra / ALT-A* / BFS / 0-1 BFS / Floyd、换乘分层图、
//! 时间依赖代价、Pareto 多目标搜索、Yen K 短路、Brandes 介数、Tarjan 割点与桥、
//! 编辑距离纠错等全部为手写实现。
//!
//! 模块依赖关系（自底向上）：
//! ```text
//! heap / queue / dsu / graph / clock          基础数据结构
//!        └─ model ← parser                    路网模型与数据文件解析
//!              ├─ shortest                    最短路算法族（站点图）
//!              ├─ transit ← journey           换乘分层图 + 时间依赖代价 + 行程还原
//!              │      ├─ pareto               多目标 Pareto 搜索
//!              │      └─ yen                  K 短路
//!              ├─ analysis                    网络分析（介数、割点、桥…）
//!              ├─ search / fare               站名检索、票价
//!              └─ engine ← lab                面向界面的高层接口、算法实验室
//! ```

pub mod analysis;
pub mod clock;
pub mod dsu;
pub mod engine;
pub mod fare;
pub mod graph;
pub mod heap;
pub mod journey;
pub mod lab;
pub mod model;
pub mod pareto;
pub mod parser;
pub mod queue;
pub mod search;
pub mod shortest;
pub mod transit;
pub mod yen;

pub use engine::{Badge, Engine, PlanError, Query, Recommendation};
pub use journey::{Closures, Criterion, Journey};

/// 内置的默认数据（当找不到外部数据文件时作为兜底）
pub const BUILTIN_DATA: &str = include_str!("../../data/guangzhou.metro");
