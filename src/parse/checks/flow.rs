//! 함수 하나에서 이름마다 무슨 일이 있었는지 적은 순서표. 언어에 매이지 않는 판단은 여기서 한다.
use tree_sitter::Node;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// 값 없이 선언
    Decl,
    Assign,
    Read,
    /// 가리키는 곳을 따라감
    Deref,
    /// 널인지, 범위 안인지 비교
    Check,
    Addr,
    Free,
    Move,
    /// 함수에 넘김. note 는 함수 이름
    Arg,
    /// `x.f` 처럼 멤버를 씀. note 는 메서드 이름
    Member,
    Lock,
    Unlock,
    /// 함수를 떠남. note 는 돌려주는 식
    Exit,
}

#[derive(Clone, Copy)]
pub struct Ev<'a> {
    pub name: &'a str,
    pub role: Role,
    pub line: u32,
    pub branch: u32,
    pub loops: u8,
    pub note: &'a str,
    pub val: Option<Node<'a>>,
}

#[derive(Clone, Copy)]
pub struct Branch<'a> {
    pub parent: u32,
    /// 이 갈래로 들어오는 조건
    pub guard: &'a str,
    /// 조건 없이 이름의 범위만 나누는 블록
    pub bare: bool,
    pub lambda: bool,
}

pub struct Flow<'a> {
    pub evs: Vec<Ev<'a>>,
    pub branches: Vec<Branch<'a>>,
    pub loops: u8,
}

impl<'a> Flow<'a> {
    pub fn new() -> Self {
        Flow { evs: vec![], branches: vec![Branch { parent: 0, guard: "", bare: false, lambda: false }], loops: 0 }
    }

    pub fn branch(&mut self, parent: u32, guard: &'a str, bare: bool, lambda: bool) -> u32 {
        self.branches.push(Branch { parent, guard, bare, lambda });
        self.branches.len() as u32 - 1
    }

    pub fn push(&mut self, name: &'a str, role: Role, line: u32, branch: u32, note: &'a str, val: Option<Node<'a>>) {
        self.evs.push(Ev { name, role, line, branch, loops: self.loops, note, val });
    }

    /// b 가 a 의 안쪽이거나 같은 갈래인가
    pub fn inside(&self, a: u32, mut b: u32) -> bool {
        loop {
            if a == b {
                return true;
            }
            if b == 0 {
                return false;
            }
            b = self.branches[b as usize].parent;
        }
    }

    /// a 를 지났다면 뒤에 오는 b 에 이를 때 반드시 a 를 거친 것인가
    pub fn dominates(&self, mut a: u32, b: u32) -> bool {
        while a != 0 && self.branches[a as usize].bare {
            a = self.branches[a as usize].parent;
        }
        self.inside(a, b)
    }

    pub fn in_lambda(&self, mut b: u32) -> bool {
        while b != 0 {
            if self.branches[b as usize].lambda {
                return true;
            }
            b = self.branches[b as usize].parent;
        }
        false
    }

    /// name 의 값이 통째로 바뀌었는가. `p` 를 바꾸면 `p->x` 도 달라진다.
    pub fn resets(e: &Ev, name: &str) -> bool {
        if !matches!(e.role, Role::Assign | Role::Decl) || e.name.is_empty() {
            return false;
        }
        e.name == name || name.strip_prefix(e.name).is_some_and(|r| r.starts_with(['.', '-']))
    }

    /// 순서표의 i 다음부터, name 이 다시 정해지거나 그 길이 끝나기 전까지의 사건들
    pub fn after<'s>(&'s self, i: usize, name: &'s str) -> impl Iterator<Item = (usize, &'s Ev<'a>)> + 's {
        let from = self.evs[i].branch;
        self.evs
            .iter()
            .enumerate()
            .skip(i + 1)
            // 여기서 함수를 떠났다면 뒤의 코드는 goto 로만 닿는다.
            .take_while(move |(_, e)| !(e.role == Role::Exit && self.inside(e.branch, from)) && !Self::resets(e, name))
            .filter(move |(_, e)| e.name == name)
    }

    /// 갈래 b 에서 a 까지 올라가는 동안의 조건에 name 이 나오는가
    pub fn guarded(&self, a: u32, mut b: u32, name: &str) -> bool {
        while b != a && b != 0 {
            if super::has_word(self.branches[b as usize].guard, name) {
                return true;
            }
            b = self.branches[b as usize].parent;
        }
        false
    }

    /// 갈래 b 까지 오는 동안 name 을 얻는 데 성공했는지 물었는가. `fread(buf, 1, n, f) != n` 이나 `buf[0] == '#'` 는 묻는 것이 아니라 쓰는 것이다.
    pub fn asked(&self, a: u32, mut b: u32, name: &str, uses: impl Fn(&str) -> bool) -> bool {
        while b != a && b != 0 {
            let g = self.branches[b as usize].guard;
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            for (i, _) in g.match_indices(name) {
                let (before, after) = (&g[..i], g[i + name.len()..].trim_start());
                if word(before.chars().next_back()) || word(g[i + name.len()..].chars().next()) {
                    continue;
                }
                if after.starts_with(['[', '.']) || after.starts_with("->") || before.ends_with('*') {
                    continue;
                }
                // 이 이름을 감싼 괄호가 어떤 호출의 것인가
                let mut depth = 0;
                let open = before.char_indices().rev().find(|(_, c)| {
                    match c {
                        ')' => depth += 1,
                        '(' if depth > 0 => depth -= 1,
                        '(' => return true,
                        _ => {}
                    }
                    false
                });
                let callee = open.map_or("", |(p, _)| before[..p].rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or(""));
                if !uses(callee) {
                    return true;
                }
            }
            b = self.branches[b as usize].parent;
        }
        false
    }

    pub fn checked(&self, name: &str) -> bool {
        self.evs.iter().any(|e| e.name == name && e.role == Role::Check)
    }
}
