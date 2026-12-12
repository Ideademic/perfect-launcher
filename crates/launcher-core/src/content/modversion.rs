//! Version predicates the mod loaders use, for the pre-launch mod check:
//! Fabric/Quilt's (`>=0.15.0`, `~1.20`, `1.20.x`, arrays of alternatives) over
//! Fabric's SemanticVersion ordering, and Forge/NeoForge's Maven ranges
//! (`[1.20.1,1.21)`) over Maven's ComparableVersion ordering.
//!
//! Every answer is `Option<bool>`: `None` means "can't tell" (a version that
//! isn't in the shape the predicate needs, a predicate we don't understand),
//! and callers must never report a problem from it.

use std::cmp::Ordering;

// ------------------------------------------------------------------ Fabric

/// A Fabric SemanticVersion: numeric components, an optional pre-release
/// (`Some("")` for a trailing `-`, which sorts below every other pre-release).
#[derive(Debug, Clone, PartialEq)]
struct SemVer { parts: Vec<u64>, pre: Option<String> }

/// Parse a version the way Fabric's SemanticVersionImpl does (build metadata
/// after `+` dropped). None when it isn't semantic (Fabric then compares strings).
fn semver(v: &str) -> Option<SemVer> {
    let v = v.trim();
    let v = v.split_once('+').map(|(a, _)| a).unwrap_or(v);
    if v.is_empty() { return None; }
    let (core, pre) = match v.split_once('-') { Some((c, p)) => (c, Some(p.to_string())), None => (v, None) };
    if core.is_empty() { return None; }
    let parts: Option<Vec<u64>> = core.split('.').map(|p| if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) { None } else { p.parse().ok() }).collect();
    Some(SemVer { parts: parts?, pre })
}

fn cmp_pre(a: &Option<String>, b: &Option<String>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let (xa, xb): (Vec<&str>, Vec<&str>) = (a.split('.').collect(), b.split('.').collect());
            for i in 0..xa.len().max(xb.len()) {
                let (Some(p), Some(q)) = (xa.get(i), xb.get(i)) else { return xa.len().cmp(&xb.len()) };
                let (np, nq) = (p.parse::<u64>().ok().filter(|_| !p.is_empty()), q.parse::<u64>().ok().filter(|_| !q.is_empty()));
                let c = match (np, nq) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    // Numeric identifiers sort below alphanumeric ones.
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => p.cmp(q),
                };
                if c != Ordering::Equal { return c; }
            }
            Ordering::Equal
        }
    }
}

fn cmp_sem(a: &SemVer, b: &SemVer) -> Ordering {
    for i in 0..a.parts.len().max(b.parts.len()) {
        let c = a.parts.get(i).copied().unwrap_or(0).cmp(&b.parts.get(i).copied().unwrap_or(0));
        if c != Ordering::Equal { return c; }
    }
    cmp_pre(&a.pre, &b.pre)
}

/// Compare two versions with Fabric's ordering; None when either isn't semantic.
pub fn fabric_cmp(a: &str, b: &str) -> Option<Ordering> { Some(cmp_sem(&semver(a)?, &semver(b)?)) }

/// One term: `>=1.2`, `~1.20`, `1.20.x`, `*`, `=1.0`.
fn fabric_term(term: &str, v: &str) -> Option<bool> {
    let term = term.trim();
    if term.is_empty() || term == "*" { return Some(true); }
    let ops = [">=", "<=", ">", "<", "=", "~", "^"];
    let (op, target) = ops.iter().find_map(|o| term.strip_prefix(o).map(|r| (*o, r.trim()))).unwrap_or(("", term));
    if target == "*" || target.eq_ignore_ascii_case("x") { return if matches!(op, "" | "=") { Some(true) } else { None }; }
    let comps: Vec<&str> = target.split(['-', '+']).next().unwrap_or(target).split('.').collect();
    let wild = comps.iter().position(|c| matches!(*c, "x" | "X" | "*"));
    let have = semver(v);
    if let Some(w) = wild {
        // "1.20.x" means ~1.20, "1.x" means ^1 (Fabric only allows these with = or no operator).
        if !matches!(op, "" | "=") || w == 0 { return None; }
        let prefix: Option<Vec<u64>> = comps[..w].iter().map(|c| c.parse().ok()).collect();
        let prefix = prefix?;
        let have = have?;
        let lo = SemVer { parts: prefix.clone(), pre: Some(String::new()) };
        if cmp_sem(&have, &lo) == Ordering::Less { return Some(false); }
        return Some(prefix.iter().enumerate().all(|(i, p)| have.parts.get(i).copied().unwrap_or(0) == *p));
    }
    let Some(want) = semver(target) else {
        // Not semantic: Fabric compares the strings, and only equality can match.
        return if matches!(op, "" | "=") { Some(v.trim() == target) } else { None };
    };
    let Some(have) = have else {
        return if matches!(op, "" | "=") { Some(v.trim() == target) } else { None };
    };
    let c = cmp_sem(&have, &want);
    let comp = |i: usize, s: &SemVer| s.parts.get(i).copied().unwrap_or(0);
    Some(match op {
        "" | "=" => c == Ordering::Equal,
        ">=" => c != Ordering::Less,
        ">" => c == Ordering::Greater,
        "<=" => c != Ordering::Greater,
        "<" => c == Ordering::Less,
        "~" => c != Ordering::Less && comp(0, &have) == comp(0, &want) && comp(1, &have) == comp(1, &want),
        "^" => c != Ordering::Less && comp(0, &have) == comp(0, &want),
        _ => return None,
    })
}

/// One predicate string: space-separated terms that must all hold (`>=1.2 <2`).
/// `||` separates alternatives too.
fn fabric_pred(pred: &str, v: &str) -> Option<bool> {
    if pred.contains("||") { return any(pred.split("||").map(|p| fabric_pred(p, v))); }
    let mut unknown = false;
    for term in pred.split_whitespace() {
        match fabric_term(term, v) {
            Some(false) => return Some(false),
            None => unknown = true,
            Some(true) => {}
        }
    }
    if unknown { None } else { Some(true) }
}

fn any(rs: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let mut unknown = false;
    for r in rs {
        match r { Some(true) => return Some(true), None => unknown = true, Some(false) => {} }
    }
    if unknown { None } else { Some(false) }
}

/// Whether version `v` satisfies a fabric.mod.json / quilt.mod.json requirement:
/// any of `preds` (an empty list is any version).
pub fn fabric_satisfies(preds: &[String], v: &str) -> Option<bool> {
    if preds.is_empty() { return Some(true); }
    any(preds.iter().map(|p| fabric_pred(p, v)))
}

// ------------------------------------------------------------------- Maven

/// An item of a Maven ComparableVersion.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    /// Digits without leading zeros ("" is 0).
    Int(String),
    /// A qualifier, already made comparable ("0".."6" for the known ones, "7-x" for others).
    Str(String),
    List(Vec<Item>),
}

const RELEASE: &str = "5";

fn qualifier(s: &str, followed_by_digit: bool) -> String {
    let s = match (s, followed_by_digit) {
        ("a", true) => "alpha", ("b", true) => "beta", ("m", true) => "milestone",
        ("ga" | "final" | "release", _) => "", ("cr", _) => "rc",
        (s, _) => s,
    };
    match ["alpha", "beta", "milestone", "rc", "snapshot", "", "sp"].iter().position(|q| *q == s) {
        Some(i) => i.to_string(),
        None => format!("7-{s}"),
    }
}

fn int_item(s: &str) -> Item { Item::Int(s.trim_start_matches('0').to_string()) }

fn parse_item(s: &str, followed_by_digit: bool) -> Item {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) { int_item(s) } else { Item::Str(qualifier(s, followed_by_digit)) }
}

fn is_null(i: &Item) -> bool {
    match i { Item::Int(s) => s.is_empty(), Item::Str(s) => s == RELEASE, Item::List(l) => l.is_empty() }
}

fn normalize(list: &mut Vec<Item>) {
    // Maven walks back over trailing nulls, stopping at the first non-null non-list item.
    let mut i = list.len();
    while i > 0 {
        i -= 1;
        if is_null(&list[i]) { list.remove(i); } else if !matches!(list[i], Item::List(_)) { break; }
    }
}

/// Parse into nested lists the way Maven's ComparableVersion does.
fn maven_parse(v: &str) -> Item {
    let v = v.trim().to_lowercase();
    let chars: Vec<char> = v.chars().collect();
    // A stack of lists; each new sub-list is attached to its parent when popped.
    let mut stack: Vec<Vec<Item>> = vec![vec![]];
    let mut start = 0;
    let mut is_digit = false;
    let sub = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    for (i, &c) in chars.iter().enumerate() {
        if c == '.' {
            let it = if i == start { Item::Int(String::new()) } else { parse_item(&sub(start, i), false) };
            stack.last_mut().unwrap().push(it);
            start = i + 1;
        } else if c == '-' {
            let it = if i == start { Item::Int(String::new()) } else { parse_item(&sub(start, i), false) };
            stack.last_mut().unwrap().push(it);
            start = i + 1;
            stack.push(vec![]);
        } else if c.is_ascii_digit() {
            if !is_digit && i > start {
                stack.last_mut().unwrap().push(Item::Str(qualifier(&sub(start, i), true)));
                start = i;
                stack.push(vec![]);
            }
            is_digit = true;
        } else {
            if is_digit && i > start {
                stack.last_mut().unwrap().push(parse_item(&sub(start, i), false));
                start = i;
                stack.push(vec![]);
            }
            is_digit = false;
        }
    }
    if chars.len() > start { stack.last_mut().unwrap().push(parse_item(&sub(start, chars.len()), false)); }
    while stack.len() > 1 {
        let mut l = stack.pop().unwrap();
        normalize(&mut l);
        stack.last_mut().unwrap().push(Item::List(l));
    }
    let mut root = stack.pop().unwrap();
    normalize(&mut root);
    Item::List(root)
}

fn cmp_int(a: &str, b: &str) -> Ordering { a.len().cmp(&b.len()).then_with(|| a.cmp(b)) }

/// `a` compared with `b`; `None` for `b` is Maven's null item (a missing one).
fn cmp_item(a: &Item, b: Option<&Item>) -> Ordering {
    match (a, b) {
        (Item::Int(x), None) => if x.is_empty() { Ordering::Equal } else { Ordering::Greater },
        (Item::Int(x), Some(Item::Int(y))) => cmp_int(x, y),
        (Item::Int(_), Some(_)) => Ordering::Greater,
        (Item::Str(x), None) => x.as_str().cmp(RELEASE),
        (Item::Str(_), Some(Item::Int(_))) => Ordering::Less,
        (Item::Str(x), Some(Item::Str(y))) => x.cmp(y),
        (Item::Str(_), Some(Item::List(_))) => Ordering::Less,
        (Item::List(l), None) => l.first().map_or(Ordering::Equal, |f| cmp_item(f, None)),
        (Item::List(_), Some(Item::Int(_))) => Ordering::Less,
        (Item::List(_), Some(Item::Str(_))) => Ordering::Greater,
        (Item::List(l), Some(Item::List(r))) => {
            for i in 0..l.len().max(r.len()) {
                let c = match (l.get(i), r.get(i)) {
                    (None, None) => Ordering::Equal,
                    (None, Some(y)) => cmp_item(y, None).reverse(),
                    (Some(x), y) => cmp_item(x, y),
                };
                if c != Ordering::Equal { return c; }
            }
            Ordering::Equal
        }
    }
}

/// Compare two versions with Maven's ComparableVersion ordering.
pub fn maven_cmp(a: &str, b: &str) -> Ordering { cmp_item(&maven_parse(a), Some(&maven_parse(b))) }

/// One restriction: `[1.0,2.0)`, `[1.0]`, `(,2.0]`.
fn maven_restriction(r: &str, v: &str) -> Option<bool> {
    let (open, close) = (r.chars().next()?, r.chars().last()?);
    if r.len() < 2 || !matches!(open, '[' | '(') || !matches!(close, ']' | ')') { return None; }
    let inner = &r[1..r.len() - 1];
    match inner.split_once(',') {
        None => {
            if open != '[' || close != ']' || inner.trim().is_empty() { return None; }
            Some(maven_cmp(v, inner.trim()) == Ordering::Equal)
        }
        Some((lo, hi)) => {
            let (lo, hi) = (lo.trim(), hi.trim());
            if hi.contains(',') { return None; }
            let lo_ok = lo.is_empty() || match maven_cmp(v, lo) { Ordering::Greater => true, Ordering::Equal => open == '[', Ordering::Less => false };
            let hi_ok = hi.is_empty() || match maven_cmp(v, hi) { Ordering::Less => true, Ordering::Equal => close == ']', Ordering::Greater => false };
            Some(lo_ok && hi_ok)
        }
    }
}

/// Whether version `v` is in a mods.toml `versionRange`. Several ranges
/// (`[1.0,1.2),[1.3,)`) are alternatives; a bare version (`1.0`) is Maven's
/// soft requirement, which any version meets; empty or `*` is any version.
pub fn maven_satisfies(range: &str, v: &str) -> Option<bool> {
    let r: String = range.chars().filter(|c| !c.is_whitespace()).collect();
    if r.is_empty() || r == "*" { return Some(true); }
    if v.trim().is_empty() { return None; }
    if !r.starts_with(['[', '(']) { return if r.contains(['[', '(', ']', ')']) { None } else { Some(true) }; }
    let mut parts = vec![];
    let mut cur = String::new();
    for ch in r.chars() {
        if cur.is_empty() && ch == ',' { continue; }
        cur.push(ch);
        if ch == ']' || ch == ')' { parts.push(std::mem::take(&mut cur)); }
    }
    if !cur.is_empty() { return None; }
    any(parts.iter().map(|p| maven_restriction(p, v)))
}

/// A short human form of a Maven range: `[1.20.1,1.21)` → `≥ 1.20.1 and < 1.21`.
/// Kept as written when it isn't a single simple range.
pub fn describe_maven(range: &str) -> String {
    let r: String = range.chars().filter(|c| !c.is_whitespace()).collect();
    if r.is_empty() || r == "*" { return "any".into(); }
    if !r.starts_with(['[', '(']) || r.matches([']', ')']).count() != 1 { return range.trim().to_string(); }
    let (open, close) = (r.starts_with('['), r.ends_with(']'));
    let inner = &r[1..r.len() - 1];
    match inner.split_once(',') {
        None => inner.to_string(),
        Some((lo, hi)) => {
            let lo = (!lo.is_empty()).then(|| format!("{}{lo}", if open { ">=" } else { ">" }));
            let hi = (!hi.is_empty()).then(|| format!("{}{hi}", if close { "<=" } else { "<" }));
            [lo, hi].into_iter().flatten().collect::<Vec<_>>().join(" ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(p: &[&str], v: &str) -> Option<bool> { fabric_satisfies(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>(), v) }

    #[test]
    fn fabric_ranges() {
        assert_eq!(f(&[">=0.15.0"], "0.15.11+build.1"), Some(true));
        assert_eq!(f(&[">=0.15.0"], "0.14.24"), Some(false));
        assert_eq!(f(&[">=0.15.0 <0.16"], "0.16.2"), Some(false));
        assert_eq!(f(&[">=1.21 <1.21.2"], "1.21.1"), Some(true));
        assert_eq!(f(&["~1.20"], "1.20.4"), Some(true));
        assert_eq!(f(&["~1.20"], "1.21"), Some(false));
        assert_eq!(f(&["~1.20.1"], "1.20.6"), Some(true));
        assert_eq!(f(&["^1.2"], "1.9"), Some(true));
        assert_eq!(f(&["^1.2"], "2.0"), Some(false));
        assert_eq!(f(&["1.20.x"], "1.20.6"), Some(true));
        assert_eq!(f(&["1.20.x"], "1.21"), Some(false));
        assert_eq!(f(&["1.x"], "1.21.4"), Some(true));
        assert_eq!(f(&["*"], "anything"), Some(true));
        assert_eq!(f(&[], "1.0"), Some(true));
        assert_eq!(f(&["1.21.4"], "1.21.4"), Some(true));
        assert_eq!(f(&["=1.21.4"], "1.21.3"), Some(false));
    }

    #[test]
    fn fabric_prereleases_sort_below_releases() {
        assert_eq!(f(&[">=1.0.0"], "1.0.0-beta.2"), Some(false));
        assert_eq!(f(&[">=1.0.0-beta.1"], "1.0.0-beta.2"), Some(true));
        assert_eq!(f(&[">=1.0.0-beta.10"], "1.0.0-beta.2"), Some(false));
        assert_eq!(f(&[">=1.0.0-alpha"], "1.0.0-beta"), Some(true));
        assert_eq!(f(&[">=1.21-"], "1.21-rc.1"), Some(true));
        assert_eq!(f(&["<1.0.0"], "1.0.0-rc.1"), Some(true));
    }

    #[test]
    fn fabric_arrays_are_alternatives() {
        assert_eq!(f(&["1.20.1", "1.20.4"], "1.20.4"), Some(true));
        assert_eq!(f(&["1.20.1", "1.20.4"], "1.20.2"), Some(false));
        assert_eq!(f(&[">=1.21 <1.21.2", "1.20.x"], "1.20.1"), Some(true));
    }

    #[test]
    fn fabric_cant_tell_is_none() {
        // A snapshot id against a range: Fabric would normalize it, we can't.
        assert_eq!(f(&[">=1.21"], "25w02a"), None);
        assert_eq!(f(&["~1.21"], "1.21.5-pre1"), Some(true));
        // A non-semantic mod version: only equality is known.
        assert_eq!(f(&[">=0.6"], "mc1.21-0.6.5"), None);
        assert_eq!(f(&["mc1.21-0.6.5"], "mc1.21-0.6.5"), Some(true));
        assert_eq!(f(&["mc1.21-0.6.5"], "mc1.21-0.6.6"), Some(false));
        // Something false still decides an AND, and something true an OR.
        assert_eq!(f(&[">=2 <=25w02a"], "1.0"), Some(false));
        assert_eq!(f(&[">=1.21", "25w02a"], "25w02a"), Some(true));
    }

    #[test]
    fn maven_order() {
        assert_eq!(maven_cmp("1.0", "1.0.0"), Ordering::Equal);
        assert_eq!(maven_cmp("1.0-alpha", "1.0"), Ordering::Less);
        assert_eq!(maven_cmp("1.0-alpha1", "1.0-beta1"), Ordering::Less);
        assert_eq!(maven_cmp("1.0-rc1", "1.0-SNAPSHOT"), Ordering::Less);
        assert_eq!(maven_cmp("1.0-SNAPSHOT", "1.0"), Ordering::Less);
        assert_eq!(maven_cmp("1.0", "1.0-sp1"), Ordering::Less);
        assert_eq!(maven_cmp("1.0-final", "1.0"), Ordering::Equal);
        assert_eq!(maven_cmp("47.3.0", "47.10.0"), Ordering::Less);
        assert_eq!(maven_cmp("1.20.1", "1.20"), Ordering::Greater);
        assert_eq!(maven_cmp("2.0", "10.0"), Ordering::Less);
        assert_eq!(maven_cmp("1.0-foo", "1.0-sp"), Ordering::Greater);
    }

    #[test]
    fn maven_ranges() {
        assert_eq!(maven_satisfies("[1.20.1,1.21)", "1.20.1"), Some(true));
        assert_eq!(maven_satisfies("[1.20.1,1.21)", "1.20.6"), Some(true));
        assert_eq!(maven_satisfies("[1.20.1,1.21)", "1.21"), Some(false));
        assert_eq!(maven_satisfies("[1.20.1,1.21)", "1.20"), Some(false));
        assert_eq!(maven_satisfies("[47,)", "47.3.0"), Some(true));
        assert_eq!(maven_satisfies("[47,)", "46.0.14"), Some(false));
        assert_eq!(maven_satisfies("(,2.0]", "2.0"), Some(true));
        assert_eq!(maven_satisfies("(,2.0)", "2.0"), Some(false));
        assert_eq!(maven_satisfies("[1.0]", "1.0"), Some(true));
        assert_eq!(maven_satisfies("[1.0]", "1.0.1"), Some(false));
        assert_eq!(maven_satisfies("[1.0,1.2),[1.5,)", "1.6"), Some(true));
        assert_eq!(maven_satisfies("[1.0,1.2),[1.5,)", "1.3"), Some(false));
        assert_eq!(maven_satisfies("[1.0,1.2), [1.5,)", "1.1"), Some(true));
        // Qualifiers sort below the release.
        assert_eq!(maven_satisfies("[2.0,)", "2.0-beta"), Some(false));
        assert_eq!(maven_satisfies("[2.0-beta,)", "2.0-rc1"), Some(true));
        // A bare version is a soft requirement: anything goes.
        assert_eq!(maven_satisfies("1.0", "0.5"), Some(true));
        assert_eq!(maven_satisfies("*", "0.5"), Some(true));
        assert_eq!(maven_satisfies("", "0.5"), Some(true));
        // Broken ranges can't be judged.
        assert_eq!(maven_satisfies("[1.0,", "1.0"), None);
        assert_eq!(maven_satisfies("[1.0,2.0,3.0]", "1.0"), None);
    }

    #[test]
    fn describes_ranges() {
        assert_eq!(describe_maven("[1.20.1,1.21)"), ">=1.20.1 <1.21");
        assert_eq!(describe_maven("[47,)"), ">=47");
        assert_eq!(describe_maven("[1.0]"), "1.0");
        assert_eq!(describe_maven("[1,2),[3,)"), "[1,2),[3,)");
    }
}
