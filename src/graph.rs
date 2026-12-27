//! 그래프 알고리즘: 강결합 요소, 순환을 끊을 간선, 최단 순환.
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;

/// 크기 2 이상인 강결합 요소
pub fn sccs(n: usize, adj: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let mut v = components(n, adj);
    v.retain(|c| c.len() > 1);
    v
}

/// Tarjan. 재귀 없이 돈다. 쓰이는 쪽이 쓰는 쪽보다 먼저 나온다.
pub fn components(n: usize, adj: &[Vec<u32>]) -> Vec<Vec<u32>> {
    const UNSEEN: u32 = u32::MAX;
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0u32; n];
    let mut on = vec![false; n];
    let mut stack = vec![];
    let mut out = vec![];
    let mut next = 0;
    let mut work: Vec<(u32, usize)> = vec![];
    for s in 0..n as u32 {
        if index[s as usize] != UNSEEN {
            continue;
        }
        work.push((s, 0));
        while let Some(&mut (v, ref mut i)) = work.last_mut() {
            let vu = v as usize;
            if *i == 0 {
                index[vu] = next;
                low[vu] = next;
                next += 1;
                stack.push(v);
                on[vu] = true;
            }
            if let Some(&w) = adj[vu].get(*i) {
                *i += 1;
                let wu = w as usize;
                if index[wu] == UNSEEN {
                    work.push((w, 0));
                } else if on[wu] {
                    low[vu] = low[vu].min(index[wu]);
                }
                continue;
            }
            // 이웃이 하나도 없는 정점도 여기로 온다.
            work.pop();
            if let Some(&(p, _)) = work.last() {
                low[p as usize] = low[p as usize].min(low[vu]);
            }
            if low[vu] == index[vu] {
                let mut comp = vec![];
                loop {
                    let w = stack.pop().unwrap();
                    on[w as usize] = false;
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                comp.sort_unstable();
                out.push(comp);
            }
        }
    }
    out
}

/// 정점마다 자기를 포함해 닿을 수 있는 정점 수와, 자기부터 가장 긴 길의 길이.
/// 큰 그래프에서도 메모리를 적게 쓰도록 목적지를 나눠서 여러 번 돈다.
pub fn reach(n: usize, adj: &[Vec<u32>]) -> (Vec<u32>, Vec<u32>) {
    const WORDS: usize = 32;
    let comps = components(n, adj);
    let mut of = vec![0u32; n];
    for (i, c) in comps.iter().enumerate() {
        for &v in c {
            of[v as usize] = i as u32;
        }
    }
    let mut next: Vec<Vec<u32>> = comps
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut t: Vec<u32> = c.iter().flat_map(|&v| &adj[v as usize]).map(|&w| of[w as usize]).filter(|&t| t != i as u32).collect();
            t.sort_unstable();
            t.dedup();
            t
        })
        .collect();
    let mut count = vec![0u32; comps.len()];
    let mut depth = vec![1u32; comps.len()];
    for i in 0..comps.len() {
        depth[i] = 1 + next[i].iter().map(|&t| depth[t as usize]).max().unwrap_or(0);
        next[i].shrink_to_fit();
    }
    let mut bits = vec![[0u64; WORDS]; comps.len()];
    for lo in (0..n).step_by(WORDS * 64) {
        for i in 0..comps.len() {
            let mut b = [0u64; WORDS];
            for &v in &comps[i] {
                let v = (v as usize).wrapping_sub(lo);
                if v < WORDS * 64 {
                    b[v / 64] |= 1 << (v % 64);
                }
            }
            // 쓰이는 쪽이 먼저 계산되어 있다.
            for &t in &next[i] {
                for (x, y) in b.iter_mut().zip(&bits[t as usize]) {
                    *x |= y;
                }
            }
            count[i] += b.iter().map(|w| w.count_ones()).sum::<u32>();
            bits[i] = b;
        }
    }
    (of.iter().map(|&c| count[c as usize]).collect(), of.iter().map(|&c| depth[c as usize]).collect())
}

/// 순환을 없애려면 끊어야 하는 간선을 가볍게 고른다.
/// Eades 의 휴리스틱으로 순서를 정한 뒤, 되돌려도 순환이 안 생기는 간선은 뺀다.
pub fn feedback(comp: &[u32], edges: &[(u32, u32, u32)]) -> Vec<(u32, u32, u32)> {
    let ix: FxHashMap<u32, usize> = comp.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    let n = comp.len();
    let mut out_w = vec![0i64; n];
    let mut in_w = vec![0i64; n];
    let mut es = vec![];
    for &(a, b, w) in edges {
        if let (Some(&a), Some(&b)) = (ix.get(&a), ix.get(&b)) {
            if a != b {
                out_w[a] += w as i64;
                in_w[b] += w as i64;
                es.push((a, b, w));
            }
        }
    }
    let mut touching = vec![vec![]; n];
    for (i, e) in es.iter().enumerate() {
        touching[e.0].push(i);
        touching[e.1].push(i);
    }
    let mut left = vec![true; n];
    let mut head = vec![];
    let mut tail = vec![];
    for _ in 0..n {
        let alive = || (0..n).filter(|&i| left[i]);
        let (v, front) = if let Some(v) = alive().find(|&i| out_w[i] == 0) {
            (v, false)
        } else if let Some(v) = alive().find(|&i| in_w[i] == 0) {
            (v, true)
        } else {
            (alive().max_by_key(|&i| out_w[i] - in_w[i]).unwrap(), true)
        };
        left[v] = false;
        if front { head.push(v) } else { tail.push(v) }
        for &e in &touching[v] {
            let (a, b, w) = es[e];
            if a == v && left[b] {
                in_w[b] -= w as i64;
            } else if b == v && left[a] {
                out_w[a] -= w as i64;
            }
        }
    }
    head.extend(tail.into_iter().rev());
    let mut pos = vec![0; n];
    for (i, v) in head.into_iter().enumerate() {
        pos[v] = i;
    }
    let (mut back, fwd): (Vec<_>, Vec<_>) = es.into_iter().partition(|e| pos[e.0] > pos[e.1]);
    let mut adj = vec![vec![]; n];
    for (a, b, _) in fwd {
        adj[a].push(b);
    }
    back.sort_by_key(|e| std::cmp::Reverse(e.2));
    let mut cut = vec![];
    for (a, b, w) in back {
        let mut seen = vec![false; n];
        let mut q = vec![b];
        while let Some(x) = q.pop() {
            if !std::mem::replace(&mut seen[x], true) {
                q.extend(&adj[x]);
            }
        }
        if seen[a] {
            cut.push((comp[a], comp[b], w));
        } else {
            adj[a].push(b);
        }
    }
    cut.sort_by_key(|e| e.2);
    cut
}

/// from 에서 to 로 가는 가장 짧은 길. within 안의 정점만 지난다.
pub fn path(from: u32, to: u32, adj: &[Vec<u32>], within: Option<&[u32]>) -> Option<Vec<u32>> {
    let allowed: Option<FxHashSet<u32>> = within.map(|w| w.iter().copied().collect());
    let mut prev: FxHashMap<u32, u32> = FxHashMap::default();
    let mut q = VecDeque::from([from]);
    while let Some(v) = q.pop_front() {
        if v == to {
            let mut p = vec![to];
            let mut c = to;
            while c != from {
                c = prev[&c];
                p.push(c);
            }
            p.reverse();
            return Some(p);
        }
        for &w in &adj[v as usize] {
            if w != from && !prev.contains_key(&w) && allowed.as_ref().is_none_or(|a| a.contains(&w))
            {
                prev.insert(w, v);
                q.push_back(w);
            }
        }
    }
    None
}

pub struct Union(Vec<u32>);

impl Union {
    pub fn new(n: usize) -> Self {
        Union((0..n as u32).collect())
    }
    pub fn find(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            self.0[x as usize] = self.0[self.0[x as usize] as usize];
            x = self.0[x as usize];
        }
        x
    }
    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
    /// 크기 2 이상인 묶음
    pub fn groups(&mut self) -> Vec<Vec<u32>> {
        let mut m: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        for i in 0..self.0.len() as u32 {
            let r = self.find(i);
            if r != i || m.contains_key(&r) {
                m.entry(r).or_insert_with(|| vec![r]);
            }
            if r != i {
                m.get_mut(&r).unwrap().push(i);
            }
        }
        let mut v: Vec<_> = m.into_values().collect();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_components_and_leaves() {
        // 0→1→2→0, 2→3, 4 는 고립
        let adj = vec![vec![1], vec![2], vec![0, 3], vec![], vec![]];
        assert_eq!(sccs(5, &adj), vec![vec![0, 1, 2]]);
    }

    #[test]
    fn cuts_the_light_edge() {
        let e = [(0, 1, 9), (1, 2, 9), (2, 0, 1)];
        assert_eq!(feedback(&[0, 1, 2], &e), vec![(2, 0, 1)]);
    }

    #[test]
    fn cut_makes_graph_acyclic() {
        let e = [(0, 1, 3), (1, 0, 2), (1, 2, 5), (2, 3, 1), (3, 1, 4), (3, 0, 2)];
        let cut = feedback(&[0, 1, 2, 3], &e);
        let mut adj = vec![vec![]; 4];
        for (a, b, w) in e {
            if !cut.contains(&(a, b, w)) {
                adj[a as usize].push(b);
            }
        }
        assert!(sccs(4, &adj).is_empty());
    }

    #[test]
    fn counts_reachable() {
        // 0→1⇄2→3, 4 는 고립
        let adj = vec![vec![1], vec![2], vec![1, 3], vec![], vec![]];
        let (n, d) = reach(5, &adj);
        assert_eq!(n, [4, 3, 3, 1, 1]);
        assert_eq!(d, [3, 2, 2, 1, 1]);
        // 한 번에 다루는 범위를 넘어도 같다.
        let line: Vec<Vec<u32>> = (0..5000).map(|i| if i < 4999 { vec![i + 1] } else { vec![] }).collect();
        assert_eq!(reach(5000, &line).0[0], 5000);
    }

    #[test]
    fn shortest_path() {
        let adj = vec![vec![1, 2], vec![3], vec![1], vec![]];
        assert_eq!(path(0, 3, &adj, None), Some(vec![0, 1, 3]));
        assert_eq!(path(3, 0, &adj, None), None);
    }
}
