//! 手写循环双端队列（环形缓冲区），供 BFS / 0-1 BFS 使用。

/// 环形缓冲区实现的双端队列，容量不足时自动倍增。
#[derive(Debug, Clone)]
pub struct RingDeque<T: Copy + Default> {
    buf: Vec<T>,
    head: usize,
    len: usize,
}

impl<T: Copy + Default> Default for RingDeque<T> {
    fn default() -> Self {
        Self::with_capacity(16)
    }
}

impl<T: Copy + Default> RingDeque<T> {
    /// 创建指定初始容量的队列
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: vec![T::default(); cap.max(4)],
            head: 0,
            len: 0,
        }
    }

    /// 元素个数
    pub fn len(&self) -> usize {
        self.len
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 容量倍增，并把元素按逻辑顺序搬到新缓冲区开头
    fn grow(&mut self) {
        let cap = self.buf.len();
        let mut nb = vec![T::default(); cap * 2];
        for (i, slot) in nb.iter_mut().enumerate().take(self.len) {
            *slot = self.buf[(self.head + i) % cap];
        }
        self.buf = nb;
        self.head = 0;
    }

    /// 队尾入队
    pub fn push_back(&mut self, x: T) {
        if self.len == self.buf.len() {
            self.grow();
        }
        let cap = self.buf.len();
        self.buf[(self.head + self.len) % cap] = x;
        self.len += 1;
    }

    /// 队头入队（0-1 BFS 中权为 0 的边使用）
    pub fn push_front(&mut self, x: T) {
        if self.len == self.buf.len() {
            self.grow();
        }
        let cap = self.buf.len();
        self.head = (self.head + cap - 1) % cap;
        self.buf[self.head] = x;
        self.len += 1;
    }

    /// 队头出队
    pub fn pop_front(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let x = self.buf[self.head];
        self.head = (self.head + 1) % self.buf.len();
        self.len -= 1;
        Some(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deque_fifo_and_front() {
        let mut q = RingDeque::with_capacity(2);
        for i in 0..10 {
            q.push_back(i);
        }
        q.push_front(-1);
        assert_eq!(q.len(), 11);
        assert_eq!(q.pop_front(), Some(-1));
        for i in 0..10 {
            assert_eq!(q.pop_front(), Some(i));
        }
        assert!(q.pop_front().is_none());
    }
}
