//! 压缩邻接表（CSR, Compressed Sparse Row）
//!
//! 与教材中“链表式邻接表 / 链式前向星”相比，CSR 把同一顶点的所有出边连续存放：
//! `offsets[u]..offsets[u+1]` 即为顶点 u 的出边编号区间。
//! * 遍历邻接边时内存连续、缓存友好；
//! * 每条边拥有稳定的编号（edge id），便于记录“前驱边”、按编号封锁某条边（Yen 算法）；
//! * 建图使用 **计数排序**，时间 O(n + m)。

/// 一条有向边（无向图用两条方向相反的有向边表示）
#[derive(Debug, Clone)]
pub struct Edge<E> {
    pub from: usize,
    pub to: usize,
    pub data: E,
}

/// 压缩邻接表
#[derive(Debug, Clone)]
pub struct Csr<E> {
    n: usize,
    offsets: Vec<usize>,
    edges: Vec<Edge<E>>,
}

impl<E> Csr<E> {
    /// 由边表建立 CSR：按起点做计数排序（稳定），O(n + m)
    pub fn from_edges(n: usize, list: Vec<Edge<E>>) -> Self {
        let mut offsets = vec![0usize; n + 1];
        for e in &list {
            assert!(e.from < n && e.to < n, "边的端点越界");
            offsets[e.from + 1] += 1;
        }
        for i in 0..n {
            offsets[i + 1] += offsets[i];
        }
        let mut next = offsets.clone();
        let mut slots: Vec<Option<Edge<E>>> = (0..list.len()).map(|_| None).collect();
        for e in list {
            let p = next[e.from];
            next[e.from] += 1;
            slots[p] = Some(e);
        }
        let edges = slots.into_iter().map(|e| e.expect("CSR 槽位必被填满")).collect();
        Self { n, offsets, edges }
    }

    /// 顶点数
    pub fn node_count(&self) -> usize {
        self.n
    }

    /// 边数
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// 顶点 u 的出边编号区间
    pub fn out_ids(&self, u: usize) -> std::ops::Range<usize> {
        self.offsets[u]..self.offsets[u + 1]
    }

    /// 遍历顶点 u 的出边：(边编号, 边)
    pub fn out(&self, u: usize) -> impl Iterator<Item = (usize, &Edge<E>)> {
        self.out_ids(u).map(move |id| (id, &self.edges[id]))
    }

    /// 按编号取边
    pub fn edge(&self, id: usize) -> &Edge<E> {
        &self.edges[id]
    }

    /// 全部边
    pub fn edges(&self) -> &[Edge<E>] {
        &self.edges
    }

    /// 顶点出度
    pub fn degree(&self, u: usize) -> usize {
        self.offsets[u + 1] - self.offsets[u]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csr_groups_by_source() {
        let list = vec![
            Edge { from: 2, to: 0, data: 'a' },
            Edge { from: 0, to: 1, data: 'b' },
            Edge { from: 2, to: 1, data: 'c' },
            Edge { from: 0, to: 2, data: 'd' },
        ];
        let g = Csr::from_edges(3, list);
        let out0: Vec<char> = g.out(0).map(|(_, e)| e.data).collect();
        let out2: Vec<char> = g.out(2).map(|(_, e)| e.data).collect();
        assert_eq!(out0, vec!['b', 'd']);
        assert_eq!(g.degree(1), 0);
        assert_eq!(out2, vec!['a', 'c']);
    }
}
