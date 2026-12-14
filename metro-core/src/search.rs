//! 站名检索：Trie 前缀树 + 拼音/首字母 + 编辑距离纠错
//!
//! * 输入“gyq”“gongyuan”“公园”都能找到“公园前”；
//! * 输入旧站名“西朗”或错别字，会通过 **Levenshtein 编辑距离**（动态规划）
//!   给出“您是不是要找：西塱”。

use crate::model::Network;

/// Trie 结点：子结点用 (字符, 下标) 有序数组保存（站名用字有限，二分查找即可）
#[derive(Debug, Clone, Default)]
struct TrieNode {
    children: Vec<(char, usize)>,
    /// 以该结点为终点的关键字对应的车站
    ids: Vec<usize>,
}

/// 前缀树
#[derive(Debug, Clone)]
pub struct Trie {
    nodes: Vec<TrieNode>,
}

impl Default for Trie {
    fn default() -> Self {
        Self { nodes: vec![TrieNode::default()] }
    }
}

impl Trie {
    /// 插入关键字
    pub fn insert(&mut self, key: &str, id: usize) {
        let mut cur = 0;
        for ch in key.chars() {
            let pos = self.nodes[cur].children.binary_search_by(|(c, _)| c.cmp(&ch));
            cur = match pos {
                Ok(i) => self.nodes[cur].children[i].1,
                Err(i) => {
                    let nid = self.nodes.len();
                    self.nodes.push(TrieNode::default());
                    self.nodes[cur].children.insert(i, (ch, nid));
                    nid
                }
            };
        }
        if !self.nodes[cur].ids.contains(&id) {
            self.nodes[cur].ids.push(id);
        }
    }

    /// 定位前缀对应的结点
    fn locate(&self, prefix: &str) -> Option<usize> {
        let mut cur = 0;
        for ch in prefix.chars() {
            let i = self.nodes[cur].children.binary_search_by(|(c, _)| c.cmp(&ch)).ok()?;
            cur = self.nodes[cur].children[i].1;
        }
        Some(cur)
    }

    /// 关键字是否恰好存在
    pub fn exact(&self, key: &str) -> Vec<usize> {
        self.locate(key).map(|n| self.nodes[n].ids.clone()).unwrap_or_default()
    }

    /// 所有以 prefix 开头的关键字对应的车站（深度优先收集，去重）
    pub fn with_prefix(&self, prefix: &str) -> Vec<usize> {
        let Some(start) = self.locate(prefix) else { return Vec::new() };
        let mut out = Vec::new();
        let mut stack = vec![start];
        while let Some(n) = stack.pop() {
            for &id in &self.nodes[n].ids {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            for &(_, c) in self.nodes[n].children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }
}

/// Levenshtein 编辑距离（按字符，滚动数组 DP，O(|a|·|b|)）
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// 匹配类型（越靠前越优先）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchKind {
    Exact,
    Prefix,
    Contains,
    Fuzzy(usize),
}

/// 一条检索结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub id: usize,
    pub kind: MatchKind,
}

/// 站名检索索引
#[derive(Debug, Clone, Default)]
pub struct SearchIndex {
    trie: Trie,
    names: Vec<String>,
    pinyins: Vec<String>,
    initials: Vec<String>,
}

/// 规范化输入：去空白、转小写、去掉结尾的“站”（但保留“广州东站”等站名本身）
fn normalize(q: &str) -> String {
    q.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

impl SearchIndex {
    /// 为路网建立索引：站名、全拼、首字母均插入 Trie
    pub fn build(net: &Network) -> Self {
        let mut idx = Self::default();
        for s in &net.stations {
            idx.trie.insert(&s.name, s.id);
            idx.trie.insert(&s.pinyin_compact, s.id);
            idx.trie.insert(&s.initials, s.id);
            idx.names.push(s.name.clone());
            idx.pinyins.push(s.pinyin_compact.clone());
            idx.initials.push(s.initials.clone());
        }
        idx
    }

    /// 检索：精确 > 前缀 > 包含 > 模糊（编辑距离 ≤ 2），最多返回 limit 条
    pub fn query(&self, q: &str, limit: usize) -> Vec<Hit> {
        let q = normalize(q);
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<Hit> = Vec::new();
        let push = |hits: &mut Vec<Hit>, id: usize, kind: MatchKind| {
            if !hits.iter().any(|h| h.id == id) {
                hits.push(Hit { id, kind });
            }
        };
        let mut exact = self.trie.exact(&q);
        if exact.is_empty() {
            if let Some(stripped) = q.strip_suffix('站') {
                exact = self.trie.exact(stripped);
            }
        }
        for id in exact {
            push(&mut hits, id, MatchKind::Exact);
        }
        for id in self.trie.with_prefix(&q) {
            push(&mut hits, id, MatchKind::Prefix);
        }
        for (id, name) in self.names.iter().enumerate() {
            if name.contains(&q) || (q.is_ascii() && q.len() >= 2 && self.pinyins[id].contains(&q)) {
                push(&mut hits, id, MatchKind::Contains);
            }
        }
        if hits.is_empty() {
            let mut fuzzy: Vec<(usize, usize)> = Vec::new();
            for id in 0..self.names.len() {
                let d = if q.is_ascii() {
                    levenshtein(&q, &self.pinyins[id]).min(levenshtein(&q, &self.initials[id]))
                } else {
                    levenshtein(&q, &self.names[id])
                };
                let tol = if q.is_ascii() { 2 } else { (q.chars().count() / 2).clamp(1, 2) };
                if d <= tol {
                    fuzzy.push((d, id));
                }
            }
            fuzzy.sort();
            for (d, id) in fuzzy {
                push(&mut hits, id, MatchKind::Fuzzy(d));
            }
        }
        hits.sort_by_key(|h| h.kind);
        hits.truncate(limit);
        hits
    }

    /// 解析用户输入为唯一车站：精确匹配或唯一候选则成功，否则返回候选列表
    pub fn resolve(&self, q: &str) -> Result<usize, Vec<Hit>> {
        let hits = self.query(q, 8);
        match hits.first() {
            Some(h) if h.kind == MatchKind::Exact => Ok(h.id),
            Some(h) if hits.len() == 1 && h.kind != MatchKind::Contains && !matches!(h.kind, MatchKind::Fuzzy(_)) => Ok(h.id),
            _ => Err(hits),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("西朗", "西塱"), 1);
        assert_eq!(levenshtein("", "abc"), 3);
    }

    #[test]
    fn trie_prefix() {
        let mut t = Trie::default();
        t.insert("gongyuanqian", 0);
        t.insert("gongyuan", 1);
        t.insert("guangzhou", 2);
        let mut v = t.with_prefix("gong");
        v.sort();
        assert_eq!(v, vec![0, 1]);
        assert_eq!(t.exact("gongyuan"), vec![1]);
        assert!(t.with_prefix("x").is_empty());
    }
}
