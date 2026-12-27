//! TypeScript, Java, Kotlin 을 위에서 아래로 한 번 훑으며 어디에 있는지를 함께 들고 다닌다.
use super::*;
use rustc_hash::FxHashSet;

pub struct Var<'a> {
    pub ty: &'a str,
    pub val: Option<Node<'a>>,
    /// 선언한 자리의 반복 깊이
    pub depth: usize,
    /// 다시 넣을 수 있는 이름인가
    pub mutable: bool,
}

pub struct Fun<'a> {
    pub node: Node<'a>,
    pub name: &'a str,
    pub vars: FxHashMap<&'a str, Var<'a>>,
    /// 이 함수에 들어올 때의 반복 깊이. 원소마다 불리는 함수는 바깥의 값을 잇는다.
    base: usize,
    /// 요청에서 온 값을 담은 이름
    pub taint: FxHashSet<&'a str>,
}

pub struct St<'a> {
    pub ups: Vec<Node<'a>>,
    pub loops: Vec<Node<'a>>,
    pub fns: Vec<Fun<'a>>,
}

/// 언어마다 다른 것
pub struct Lang<'a> {
    /// up 의 자식 n 이 되풀이해 도는 본문인가
    pub loops: fn(&Ck<'a>, Node<'a>, Node<'a>) -> bool,
    /// 새 함수나 클래스면 그 이름. 둘째 값은 원소마다 불리는 함수인지
    pub fun: fn(&Ck<'a>, Node<'a>, &St<'a>) -> Option<(&'a str, bool)>,
    pub visit: fn(&mut Ck<'a>, Node<'a>, &mut St<'a>),
}

impl<'a> St<'a> {
    pub fn up(&self, k: usize) -> Option<Node<'a>> {
        self.ups.len().checked_sub(k + 1).map(|i| self.ups[i])
    }
    /// 지금 함수 안에서의 반복 깊이
    pub fn depth(&self) -> usize {
        self.loops.len() - self.fns.last().map_or(0, |f| f.base)
    }
    pub fn var(&self, name: &str) -> Option<&Var<'a>> {
        self.fns.iter().rev().find_map(|f| f.vars.get(name))
    }
    /// 반복 밖에서 만든 이름인가
    pub fn outer(&self, name: &str) -> Option<&Var<'a>> {
        self.var(name).filter(|v| v.depth < self.loops.len() && self.depth() > 0)
    }
    pub fn fun(&self) -> &Fun<'a> {
        self.fns.last().unwrap()
    }
    pub fn declare(&mut self, name: &'a str, ty: &'a str, val: Option<Node<'a>>, mutable: bool) {
        let depth = self.loops.len();
        self.fns.last_mut().unwrap().vars.insert(name, Var { ty, val, depth, mutable });
    }
    /// 반복이 한 바퀴마다 새로 주는 이름
    pub fn declare_each(&mut self, name: &'a str, ty: &'a str) {
        self.declare(name, ty, None, false);
        self.fns.last_mut().unwrap().vars.get_mut(name).unwrap().depth += 1;
    }
    /// 파일 맨 위에 있는 이름
    pub fn global(&self, name: &str) -> Option<&Var<'a>> {
        self.fns[1..].iter().all(|f| !f.vars.contains_key(name)).then(|| self.fns[0].vars.get(name))?
    }
    pub fn tainted(&self, name: &str) -> bool {
        self.fns.iter().any(|f| f.taint.contains(name))
    }
    pub fn above(&self, kind: &str) -> Option<Node<'a>> {
        self.ups.iter().rev().find(|u| u.kind() == kind).copied()
    }
}

impl<'a> Ck<'a> {
    pub fn tour(&mut self, root: Node<'a>, l: &Lang<'a>) {
        let mut st = St { ups: vec![], loops: vec![], fns: vec![Fun { node: root, name: "", vars: Default::default(), base: 0, taint: Default::default() }] };
        self.tour_in(root, &mut st, l, 0);
    }

    fn tour_in(&mut self, n: Node<'a>, st: &mut St<'a>, l: &Lang<'a>, depth: u32) {
        if depth > MAX_DEPTH || tired() {
            return;
        }
        let looped = st.up(0).is_some_and(|u| (l.loops)(self, u, n));
        if looped {
            st.loops.push(n);
        }
        let fun = (l.fun)(self, n, st);
        if let Some((name, each)) = fun {
            let base = if each { st.fns.last().unwrap().base } else { st.loops.len() };
            st.fns.push(Fun { node: n, name, vars: Default::default(), base, taint: Default::default() });
            if each {
                st.loops.push(n);
            }
        }
        (l.visit)(self, n, st);
        if n.named_child_count() > 0 {
            st.ups.push(n);
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                self.tour_in(ch, st, l, depth + 1);
            }
            st.ups.pop();
        }
        if let Some((_, each)) = fun {
            st.fns.pop();
            if each {
                st.loops.pop();
            }
        }
        if looped {
            st.loops.pop();
        }
    }

    /// from 부터 end 까지에서 name 이 처음 나오는 자리가 확인 없이 따라가는 것이면 그 줄
    pub fn first_deref(&self, from: usize, end: usize, name: &str) -> Option<u32> {
        let s = &self.src[from..end];
        burn_text(s.len());
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
        for (i, _) in s.match_indices(name) {
            let (a, b) = (&s[..i], &s[i + name.len()..]);
            let here = a.rsplit('\n').next().unwrap_or("");
            if word(a.chars().next_back()) || word(b.chars().next()) || here.trim_end().ends_with('.') || here.contains("//") || here.trim_start().starts_with('*') {
                continue;
            }
            // 객체의 항목 이름 `{ name: … }`
            if b.trim_start().starts_with(':') && !here.contains('?') {
                continue;
            }
            let b = b.trim_start();
            // `x.y` 나 `x[0]` 이 물음 안에 있어도 따라간 것이다.
            return (b.starts_with('.') && !b.starts_with("..") || b.starts_with('[')).then(|| line_at(self.src, from + i));
        }
        None
    }

    /// 이름표들과 함께, 빠진 break 를 찾는다. cases 는 (이름표, 문장들, 시작) 이다.
    pub fn cases(&mut self, at: u32, cases: &[(Vec<&'a str>, Vec<Node<'a>>, usize)], leaves: impl Fn(&Self, Node<'a>) -> bool) {
        self.out.switches.push((NONE, at, cases.iter().flat_map(|c| c.0.iter().map(|l| tail(l.trim_matches(['"', '\''])).to_string())).collect()));
        for w in cases.windows(2) {
            let Some(&last) = w[0].1.last() else { continue };
            let gap = self.src[last.start_byte()..w[1].2].lines().map(|l| l.split("기대:").next().unwrap_or("")).collect::<Vec<_>>().join("\n").to_ascii_lowercase();
            if gap.contains("fall") || gap.contains("no break") || gap.contains("이어") || leaves(self, last) {
                continue;
            }
            let next = w[1].0.first().copied().unwrap_or("default");
            self.spot(IssueKind::Fallthrough, 2, line(last), format!("break 가 없어 {} 까지 이어서 돎", super::c::short(next)));
        }
    }

    /// 양쪽이 같은 식, NaN, 정확히 적을 수 없는 실수와의 비교
    pub fn odd_compare(&mut self, n: Node<'a>, o: &str) {
        let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { return };
        let (ta, tb, l) = (self.t(a), self.t(b), line(n));
        if matches!(o, "&&" | "||") {
            self.odd_range(n, a, b, o == "||");
        }
        let eq = matches!(o, "==" | "!=" | "===" | "!==");
        let num = |n: Node| n.kind() == "number" || n.kind() == "float_literal" || n.kind() == "decimal_floating_point_literal";
        // 한쪽만 물려받아 견주는 `x !== x` 는 NaN 을 찾는 옛 방법이다.
        let nan = |t: &str| matches!(t, "NaN" | "Number.NaN" | "Double.NaN" | "Float.NaN");
        if eq && (nan(ta) || nan(tb)) {
            self.spot(IssueKind::OddCondition, 3, l, format!("NaN 은 무엇과도 같지 않아 {} 는 답이 늘 같음", super::c::short(self.t(n))));
        } else if ta == tb && !ta.contains('(') && !num(a) && matches!(o, "==" | "===" | "&&" | "||" | "<" | ">" | "-") {
            self.spot(IssueKind::OddCondition, 2, l, format!("양쪽이 같은 식: {}", super::c::short(self.t(n))));
        } else if eq {
            for (x, y) in [(a, b), (b, a)] {
                if num(x) && !num(y) && super::c_style::inexact(self.t(x)) {
                    self.spot(IssueKind::OddCondition, 2, l, format!("반올림이 섞이는 실수를 {o} 로 비교: {}", super::c::short(self.t(n))));
                }
            }
        }
    }

    /// `x >= 0 || x <= 100` 은 늘 참이고 `x < 0 && x > 100` 은 늘 거짓이다.
    fn odd_range(&mut self, n: Node<'a>, a: Node<'a>, b: Node<'a>, or: bool) {
        let part = |x: Node<'a>| -> Option<(&'a str, &'a str, &'a str)> {
            let x = if x.kind() == "parenthesized_expression" { x.named_child(0)? } else { x };
            (x.kind() == "binary_expression").then_some(())?;
            Some((self.t(field(x, "left")?), self.t(field(x, "operator")?), self.t(field(x, "right")?)))
        };
        let (Some((xa, oa, ra)), Some((xb, ob, rb))) = (part(a), part(b)) else { return };
        if xa != xb || xa.contains('(') || ra == rb {
            return;
        }
        let fixed = |t: &str| t.starts_with(['"', '\'']) || t.parse::<f64>().is_ok() || constant(tail(t));
        let (same, diff) = (matches!((oa, ob), ("==" | "===", "==" | "===")), matches!((oa, ob), ("!=" | "!==", "!=" | "!==")));
        let odd = if fixed(ra) && fixed(rb) && (same || diff) {
            or == diff
        } else if let (Ok(u), Ok(v)) = (ra.parse::<f64>(), rb.parse::<f64>()) {
            let (lo, hi) = match (oa.as_bytes()[0], ob.as_bytes()[0]) {
                (b'>', b'<') => (u, v),
                (b'<', b'>') => (v, u),
                _ => return,
            };
            // `x > lo || x < hi` 는 lo 가 작으면 모두 덮고, `x > lo && x < hi` 는 lo 가 크면 비어 있다.
            if or { lo < hi } else { lo > hi }
        } else {
            false
        };
        if odd {
            self.spot(IssueKind::OddCondition, 3, line(n), format!("늘 {}인 조건: {}", if or { "참" } else { "거짓" }, super::c::short(self.t(n))));
        }
    }

    /// 비밀번호나 토큰을 다루는 자리인가. 담는 이름과 함수 이름으로 본다.
    pub fn secretive(&self, st: &St<'a>) -> bool {
        let named = |n: Node<'a>| match n.kind() {
            "variable_declarator" => field(n, "name"),
            "assignment_expression" | "assignment" => field(n, "left"),
            "pair" => field(n, "key"),
            "property_declaration" => n.named_child(0).filter(|c| c.kind() != "modifiers").or_else(|| n.named_child(1)),
            _ => None,
        };
        let hot = |t: &str| {
            let t = tail(t).to_ascii_lowercase();
            text::secret_name(&t) || ["token", "nonce", "salt", "session", "passwd", "voucher", "coupon", "csrf", "invitecode", "sharecode", "resetcode", "pairingcode", "accesscode", "verificationcode", "onetimecode"].iter().any(|k| t.contains(k)) && !t.contains("tokenize") && !t.contains("count")
        };
        st.ups.iter().rev().take(8).filter_map(|u| named(*u)).any(|x| hot(self.t(x))) || hot(st.fun().name)
    }

    /// `x` 를 확인하거나 안전한 꼴로 바꾸는 말이 함수 안에 있는가
    pub fn checked_in(&self, st: &St<'a>, words: &[&str]) -> bool {
        let t = self.t(st.fun().node);
        words.iter().any(|w| t.contains(w))
    }
}

pub fn line_at(src: &str, at: usize) -> u32 {
    burn_text(at);
    src.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() as u32 + 1
}
