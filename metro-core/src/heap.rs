//! 手写堆结构（不使用 `std::collections::BinaryHeap`）
//!
//! * [`MinHeap`]：通用二叉最小堆，用于 Pareto 标签队列、Yen 候选路径等。
//! * [`IndexedMinHeap`]：带“位置索引”的二叉最小堆，支持 **decrease-key**。
//!
//! ## 为什么要索引堆？
//! 教材中的“堆优化 Dijkstra”常用 `priority_queue` + 懒删除：同一顶点被多次压入，
//! 堆规模可达 O(m)，弹出过期元素也要耗时。索引堆为每个顶点记录它在堆数组中的下标，
//! 距离变小时原地上浮（decrease-key），因此 **每个顶点在堆中至多出现一次，堆规模 ≤ n**。

/// 通用二叉最小堆：用数组存储完全二叉树，`data[i]` 的孩子为 `2i+1`、`2i+2`。
#[derive(Debug, Clone)]
pub struct MinHeap<T: Ord> {
    data: Vec<T>,
}

impl<T: Ord> Default for MinHeap<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Ord> MinHeap<T> {
    /// 创建空堆
    pub fn new() -> Self {
        Self { data: Vec::new() }
    }

    /// 堆中元素个数
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// 查看堆顶（最小元素）
    pub fn peek(&self) -> Option<&T> {
        self.data.first()
    }

    /// 插入：放到数组末尾后逐层上浮，O(log n)
    pub fn push(&mut self, x: T) {
        self.data.push(x);
        let mut i = self.data.len() - 1;
        while i > 0 {
            let p = (i - 1) / 2;
            if self.data[i] < self.data[p] {
                self.data.swap(i, p);
                i = p;
            } else {
                break;
            }
        }
    }

    /// 弹出最小元素：把末尾元素换到堆顶后逐层下沉，O(log n)
    pub fn pop(&mut self) -> Option<T> {
        let n = self.data.len();
        if n == 0 {
            return None;
        }
        self.data.swap(0, n - 1);
        let top = self.data.pop();
        let n = self.data.len();
        let mut i = 0;
        loop {
            let l = 2 * i + 1;
            let r = l + 1;
            let mut m = i;
            if l < n && self.data[l] < self.data[m] {
                m = l;
            }
            if r < n && self.data[r] < self.data[m] {
                m = r;
            }
            if m == i {
                break;
            }
            self.data.swap(i, m);
            i = m;
        }
        top
    }
}

const ABSENT: usize = usize::MAX;

/// 索引最小堆：元素是顶点编号 `0..n`，键为任意可比较类型 `K`。
#[derive(Debug, Clone)]
pub struct IndexedMinHeap<K: Ord + Copy> {
    /// 堆数组：`heap[i]` 为顶点编号
    heap: Vec<usize>,
    /// 位置索引：`pos[v]` 为顶点 v 在 `heap` 中的下标；不在堆中为 `ABSENT`
    pos: Vec<usize>,
    /// 键值：`key[v]`
    key: Vec<Option<K>>,
}

impl<K: Ord + Copy> IndexedMinHeap<K> {
    /// 创建可容纳顶点 `0..n` 的空堆
    pub fn with_capacity(n: usize) -> Self {
        Self {
            heap: Vec::with_capacity(n),
            pos: vec![ABSENT; n],
            key: vec![None; n],
        }
    }

    /// 堆中元素个数
    pub fn len(&self) -> usize {
        self.heap.len()
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    /// 顶点 v 当前是否在堆中
    pub fn contains(&self, v: usize) -> bool {
        self.pos[v] != ABSENT
    }

    /// 堆顶的键（不弹出）
    pub fn peek_key(&self) -> Option<K> {
        self.heap.first().map(|&v| self.key[v].expect("堆中顶点必有键"))
    }

    /// 插入顶点 v，或在新键更小时执行 decrease-key。
    /// 返回值表示堆是否发生了变化。
    pub fn push_or_decrease(&mut self, v: usize, k: K) -> bool {
        if self.pos[v] == ABSENT {
            self.key[v] = Some(k);
            self.pos[v] = self.heap.len();
            self.heap.push(v);
            self.sift_up(self.heap.len() - 1);
            true
        } else if k < self.key[v].expect("堆中顶点必有键") {
            self.key[v] = Some(k);
            self.sift_up(self.pos[v]);
            true
        } else {
            false
        }
    }

    /// 弹出键最小的顶点及其键
    pub fn pop_min(&mut self) -> Option<(usize, K)> {
        if self.heap.is_empty() {
            return None;
        }
        let top = self.heap[0];
        let last = self.heap.len() - 1;
        self.swap(0, last);
        self.heap.pop();
        self.pos[top] = ABSENT;
        if !self.heap.is_empty() {
            self.sift_down(0);
        }
        Some((top, self.key[top].take().expect("堆中顶点必有键")))
    }

    /// 第 i 个堆位置上的键
    fn k(&self, i: usize) -> K {
        self.key[self.heap[i]].expect("堆中顶点必有键")
    }

    /// 交换两个堆位置，并同步更新位置索引
    fn swap(&mut self, i: usize, j: usize) {
        self.heap.swap(i, j);
        self.pos[self.heap[i]] = i;
        self.pos[self.heap[j]] = j;
    }

    /// 上浮
    fn sift_up(&mut self, mut i: usize) {
        while i > 0 {
            let p = (i - 1) / 2;
            if self.k(i) < self.k(p) {
                self.swap(i, p);
                i = p;
            } else {
                break;
            }
        }
    }

    /// 下沉
    fn sift_down(&mut self, mut i: usize) {
        let n = self.heap.len();
        loop {
            let l = 2 * i + 1;
            let r = l + 1;
            let mut m = i;
            if l < n && self.k(l) < self.k(m) {
                m = l;
            }
            if r < n && self.k(r) < self.k(m) {
                m = r;
            }
            if m == i {
                break;
            }
            self.swap(i, m);
            i = m;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 简单线性同余伪随机数（避免引入 rand 依赖）
    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 33
    }

    #[test]
    fn min_heap_sorts() {
        let mut seed = 7;
        let mut h = MinHeap::new();
        let mut v = Vec::new();
        for _ in 0..500 {
            let x = lcg(&mut seed) % 1000;
            h.push(x);
            v.push(x);
        }
        v.sort();
        let mut out = Vec::new();
        while let Some(x) = h.pop() {
            out.push(x);
        }
        assert_eq!(out, v);
    }

    #[test]
    fn indexed_heap_decrease_key() {
        let mut seed = 11;
        let n = 300;
        let mut h = IndexedMinHeap::with_capacity(n);
        let mut best = vec![u64::MAX; n];
        for _ in 0..3000 {
            let v = (lcg(&mut seed) % n as u64) as usize;
            let k = lcg(&mut seed) % 10_000;
            h.push_or_decrease(v, k);
            if k < best[v] {
                best[v] = k;
            }
            assert!(h.len() <= n);
        }
        let mut last = 0;
        let mut cnt = 0;
        while let Some((v, k)) = h.pop_min() {
            assert!(k >= last);
            assert_eq!(k, best[v]);
            last = k;
            cnt += 1;
        }
        assert_eq!(cnt, best.iter().filter(|&&b| b != u64::MAX).count());
    }
}
