//! A line diff of a text before and after (`lib/line-diff.ts`): Myers' algorithm over what is left once the
//! shared start and end are cut off. Past `MAX_EDITS` the middle counts as wholly replaced, so a huge rewrite
//! stays quick.

const MAX_EDITS: usize = 4000;
/// Unchanged lines kept around a change.
const CONTEXT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Same,
    Add,
    Del,
}

/// A line by its index in the old text (`Del`) or the new one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub at: usize,
}

/// A line, or a run of unchanged lines folded away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Line(Line),
    Gap(usize),
}

pub fn diff(old: &[&str], new: &[&str]) -> Vec<Line> {
    diff_within(old, new, MAX_EDITS)
}

fn diff_within(old: &[&str], new: &[&str], max: usize) -> Vec<Line> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    let same = |at| Line { kind: Kind::Same, at };
    let middle = myers(a, b, max).unwrap_or_else(|| replaced(a.len(), b.len()));
    let middle = middle.into_iter().map(|l| Line { at: l.at + start, ..l });
    (0..start).map(same).chain(middle).chain((new.len() - end..new.len()).map(same)).collect()
}

fn replaced(old: usize, new: usize) -> Vec<Line> {
    (0..old).map(|at| Line { kind: Kind::Del, at }).chain((0..new).map(|at| Line { kind: Kind::Add, at })).collect()
}

/// The shortest edit script from `a` to `b`, deletions before additions, or None past `max` edits.
fn myers(a: &[&str], b: &[&str], max: usize) -> Option<Vec<Line>> {
    if a.is_empty() || b.is_empty() {
        return Some(replaced(a.len(), b.len()));
    }
    let limit = (a.len() + b.len()).min(max) as isize;
    let mut v = vec![0isize; 2 * limit as usize + 3];
    let slot = |k: isize| (limit + 1 + k) as usize;
    // Before step `d`, only diagonals -d+1..d-1 are set, so that much of `v` is kept for each step.
    let mut trace: Vec<Vec<i32>> = Vec::new();
    let down = |v: &dyn Fn(isize) -> isize, d: isize, k: isize| k == -d || (k != d && v(k - 1) < v(k + 1));
    for d in 0..=limit {
        trace.push(v[slot(-d - 1)..=slot(d + 1)].iter().map(|&x| x as i32).collect());
        for k in (-d..=d).step_by(2) {
            let mut x = if down(&|k| v[slot(k)], d, k) { v[slot(k + 1)] } else { v[slot(k - 1)] + 1 };
            while (x as usize) < a.len() && ((x - k) as usize) < b.len() && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            v[slot(k)] = x;
            if x as usize >= a.len() && (x - k) as usize >= b.len() {
                return Some(backtrack(a.len(), b.len(), &trace, down));
            }
        }
    }
    None
}

fn backtrack(n: usize, m: usize, trace: &[Vec<i32>], down: impl Fn(&dyn Fn(isize) -> isize, isize, isize) -> bool) -> Vec<Line> {
    let mut out = Vec::new();
    let (mut x, mut y) = (n as isize, m as isize);
    for d in (0..trace.len() as isize).rev() {
        let v = |k: isize| trace[d as usize][(k + d + 1) as usize] as isize;
        let k = x - y;
        let before = if down(&v, d, k) { k + 1 } else { k - 1 };
        let (px, py) = (v(before), v(before) - before);
        while x > px && y > py {
            (x, y) = (x - 1, y - 1);
            out.push(Line { kind: Kind::Same, at: y as usize });
        }
        if d > 0 {
            out.push(if x == px { Line { kind: Kind::Add, at: y as usize - 1 } } else { Line { kind: Kind::Del, at: x as usize - 1 } });
        }
        (x, y) = (px, py);
    }
    out.reverse();
    out
}

/// The changed lines with a few unchanged ones around each; longer unchanged runs fold into a gap.
pub fn with_context(lines: &[Line]) -> Vec<Row> {
    let mut keep = vec![false; lines.len()];
    for i in (0..lines.len()).filter(|&i| lines[i].kind != Kind::Same) {
        let to = (i + CONTEXT + 1).min(lines.len());
        keep[i.saturating_sub(CONTEXT)..to].fill(true);
    }
    let mut out = Vec::new();
    let mut folded = 0;
    for (line, keep) in lines.iter().zip(keep) {
        if keep {
            if folded > 0 {
                out.push(Row::Gap(folded));
            }
            folded = 0;
            out.push(Row::Line(*line));
        } else {
            folded += 1;
        }
    }
    if folded > 0 && !out.is_empty() {
        out.push(Row::Gap(folded));
    }
    out
}

/// Lines added and removed.
pub fn count(lines: &[Line]) -> (i64, i64) {
    let of = |kind| lines.iter().filter(|l| l.kind == kind).count() as i64;
    (of(Kind::Add), of(Kind::Del))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(old: &str, new: &str, max: usize) -> Vec<String> {
        let (a, b) = (old.lines().collect::<Vec<_>>(), new.lines().collect::<Vec<_>>());
        let mark = |l: Line| match l.kind {
            Kind::Same => format!(" {}", b[l.at]),
            Kind::Add => format!("+{}", b[l.at]),
            Kind::Del => format!("-{}", a[l.at]),
        };
        diff_within(&a, &b, max).into_iter().map(mark).collect()
    }

    #[test]
    fn finds_the_shortest_change() {
        assert_eq!(show("a\nb\nc\n", "a\nx\nc\nd\n", 100), [" a", "-b", "+x", " c", "+d"]);
        assert_eq!(show("a\nb\nc\nd", "b\nd\ne", 100), ["-a", " b", "-c", " d", "+e"]);
        assert_eq!(show("", "a\nb", 100), ["+a", "+b"]);
        assert_eq!(show("a\r\nb\r\n", "a\nb", 100), [" a", " b"]);
    }

    #[test]
    fn gives_up_on_a_rewrite() {
        assert_eq!(show("s\na\nm\nb\ne", "s\nc\nm\nd\ne", 2), [" s", "-a", "-m", "-b", "+c", "+m", "+d", " e"]);
    }

    #[test]
    fn folds_what_did_not_change() {
        let old: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let mut new = old.clone();
        new[10] = "ten".into();
        let refs = |v: &'static [String]| v.iter().map(String::as_str).collect::<Vec<_>>();
        let lines = diff(&refs(old.leak()), &refs(new.leak()));
        let rows = with_context(&lines);
        assert_eq!((rows.len(), rows[0], rows[9]), (10, Row::Gap(7), Row::Gap(6)));
        assert_eq!(count(&lines), (1, 1));
        assert!(with_context(&lines[..5]).is_empty());
    }
}
