//! Smart playlists: a name and a foobar2000 query become an autoplaylist (autoplaylist_manager).
//!
//! The core reports a query it cannot parse by throwing a C++ exception, and no exception may reach a
//! Rust frame (docs/MIMARI.md R4): Nova is built with panic=abort, so it would end foobar2000. The core
//! has no call that tests a query without throwing. So `check` only lets through the documented core of
//! the query syntax, written strictly; every other query is handed to foobar2000's own Media Library
//! Search window, which shows syntax errors itself and can create the autoplaylist from its menu.

use crate::app::App;
use crate::lang::tr;
use crate::win::*;

/// A query the core is known to accept, split for add_client_simple.
#[derive(Debug, PartialEq)]
pub struct Query {
    pub filter: String,
    /// Title-format pattern of a `SORT BY` clause; empty: unsorted.
    pub sort: String,
}

const KEYWORDS: [&str; 20] = [
    "AND", "OR", "NOT", "HAS", "IS", "GREATER", "LESS", "EQUAL", "MISSING", "PRESENT", "BEFORE", "AFTER", "SINCE", "DURING", "LAST", "SORT", "BY",
    "ASCENDING", "DESCENDING", "ALL",
];

#[derive(Debug, PartialEq, Clone, Copy)]
enum Tok<'a> {
    Open,
    Close,
    Quoted(&'a str),
    Word(&'a str),
}

/// Tokens up to a SORT keyword and where that keyword starts; None on an unclosed quote or `%`.
fn tokens(s: &str) -> Option<(Vec<Tok<'_>>, Option<usize>)> {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            c if c.is_ascii_whitespace() => i += 1,
            b'(' | b')' => {
                out.push(if b[i] == b'(' { Tok::Open } else { Tok::Close });
                i += 1;
            }
            b'"' => {
                let end = i + 1 + s[i + 1..].find('"')?;
                out.push(Tok::Quoted(&s[i + 1..end]));
                i = end + 1;
            }
            _ => {
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'(' | b')' | b'"') {
                    if b[i] == b'%' {
                        i += 1 + s[i + 1..].find('%')?; // a %field% may hold spaces
                    }
                    i += 1;
                }
                if &s[start..i] == "SORT" {
                    return Some((out, Some(start)));
                }
                out.push(Tok::Word(&s[start..i]));
            }
        }
    }
    Some((out, None))
}

fn keyword(w: &str) -> bool {
    KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(w))
}
fn field(t: Tok) -> bool {
    match t {
        Tok::Quoted(q) => !q.is_empty(),
        Tok::Word(w) => {
            let name = w.strip_prefix('%').and_then(|r| r.strip_suffix('%'));
            !keyword(w)
                && match name {
                    Some(n) => !n.is_empty() && !n.contains('%'),
                    None => w.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
                }
        }
        _ => false,
    }
}
/// Plain text: also what a query without operators is made of.
fn text(t: Tok) -> bool {
    match t {
        Tok::Quoted(q) => !q.is_empty(),
        Tok::Word(w) => !keyword(w) && !w.contains(['%', '$', '*']),
        _ => false,
    }
}
fn number(t: Option<&Tok>) -> Option<u32> {
    match t {
        Some(Tok::Word(w)) if w.len() <= 9 && !w.is_empty() && w.bytes().all(|c| c.is_ascii_digit()) => w.parse().ok(),
        _ => None,
    }
}
/// YYYY, YYYY-MM or YYYY-MM-DD, a real date.
fn date(t: Option<&Tok>) -> bool {
    let Some(Tok::Word(w)) = t else { return false };
    let p: Vec<&str> = w.split('-').collect();
    let n = |i: usize, len: usize| p.get(i).filter(|x| x.len() == len && x.bytes().all(|c| c.is_ascii_digit())).and_then(|x| x.parse::<u32>().ok());
    let (Some(y), true) = (n(0, 4), p.len() <= 3) else { return false };
    let m = if p.len() > 1 { n(1, 2) } else { Some(1) };
    let d = if p.len() > 2 { n(2, 2) } else { Some(1) };
    let (Some(m), Some(d)) = (m, d) else { return false };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    y >= 1000 && (1..=12).contains(&m) && d >= 1 && d <= days[m as usize - 1]
}

/// cond (AND cond)* or cond (OR cond)*: mixing the two needs parentheses, so no precedence rule is relied on.
fn expr(t: &[Tok], i: &mut usize, depth: u32) -> bool {
    let mut op = None;
    loop {
        if !term(t, i, depth) {
            return false;
        }
        match t.get(*i) {
            Some(Tok::Word(w @ ("AND" | "OR"))) if op.is_none_or(|o| o == *w) => {
                op = Some(*w);
                *i += 1;
            }
            _ => return true,
        }
    }
}
fn term(t: &[Tok], i: &mut usize, depth: u32) -> bool {
    if t.get(*i) == Some(&Tok::Word("NOT")) {
        *i += 1;
    }
    match t.get(*i) {
        Some(Tok::Open) if depth < 16 => {
            *i += 1;
            let ok = expr(t, i, depth + 1) && t.get(*i) == Some(&Tok::Close);
            *i += 1;
            ok
        }
        Some(&f) if field(f) => {
            let Some(Tok::Word(op)) = t.get(*i + 1) else { return false };
            *i += 2;
            let ok = match *op {
                "MISSING" | "PRESENT" => return true,
                "HAS" | "IS" => t.get(*i).is_some_and(|v| text(*v)),
                "GREATER" | "LESS" | "EQUAL" => number(t.get(*i)).is_some(),
                "BEFORE" | "AFTER" | "SINCE" => date(t.get(*i)),
                "DURING" if t.get(*i) == Some(&Tok::Word("LAST")) => {
                    *i += 1;
                    match (number(t.get(*i)), t.get(*i)) {
                        (Some(n), _) if n >= 2 => {
                            *i += 1;
                            matches!(t.get(*i), Some(Tok::Word("MINUTES" | "HOURS" | "DAYS" | "WEEKS")))
                        }
                        (_, Some(Tok::Word("MINUTE" | "HOUR" | "DAY" | "WEEK"))) => true,
                        _ => false,
                    }
                }
                "DURING" => date(t.get(*i)),
                _ => false,
            };
            *i += 1;
            ok
        }
        _ => false,
    }
}

/// Accepts a query only when it is certain the core parses it: plain words and "phrases", or
/// conditions `field OP value` (HAS, IS, GREATER, LESS, EQUAL, MISSING, PRESENT, BEFORE, AFTER, SINCE,
/// DURING, DURING LAST) joined by AND / OR / NOT with parentheses, then an optional `SORT BY pattern`.
/// The error is an English sentence for the user.
pub fn check(q: &str) -> Result<Query, &'static str> {
    let q = q.trim();
    if q.is_empty() || q.len() > 1000 || q.chars().any(char::is_control) {
        return Err("The query is empty or too long.");
    }
    let Some((t, sort_at)) = tokens(q) else { return Err("A quotation mark or % is not closed.") };
    let (filter, sort) = match sort_at {
        None => (q, ""),
        Some(at) => {
            let s = q[at + 4..].trim();
            match s.strip_prefix("BY ").or_else(|| s.strip_prefix("ASCENDING BY ")).map(str::trim) {
                Some(p) if !p.is_empty() => (q[..at].trim(), p),
                _ => return Err("Only \"SORT BY pattern\" is supported here."),
            }
        }
    };
    let mut i = 0;
    let ok = !t.is_empty() && (t.iter().all(|x| text(*x)) || (expr(&t, &mut i, 0) && i == t.len()));
    if !ok {
        return Err("Nova could not verify this query. Operators are upper case; put plain text in quotation marks.");
    }
    Ok(Query { filter: filter.to_string(), sort: sort.to_string() })
}

impl App {
    /// Creates the playlist and hands it to the core as an autoplaylist; `q` comes from `check`.
    pub fn smart_create(&mut self, name: &str, q: &Query) {
        let Some(p) = &self.pls else { return };
        let name = if name.trim().is_empty() { tr("Smart playlist") } else { name.trim() };
        let pl = p.create(name);
        if pl >= p.count() {
            return;
        }
        // safe: `q` passed check() and the playlist is new, so it has no lock yet
        unsafe { crate::fb::autoplaylist_add(&q.filter, &q.sort, pl) };
        p.set_active(pl);
        self.pl.dirty = true;
        self.invalidate(self.main());
    }
}

/// "New smart playlist…": asks, checks, creates. Runs dialogs: call with the app NOT borrowed.
pub unsafe fn run(owner: HWND) {
    let hint = tr("Examples:  %rating% GREATER 3     genre HAS rock AND %date% GREATER 1999     %added% DURING LAST 2 WEEKS SORT BY %album%");
    let Some(v) = crate::dialog::prompt(owner, tr("New smart playlist"), &[(tr("Name"), tr("Smart playlist")), (tr("Query"), "")], hint, tr("Create")) else { return };
    let (name, query) = (v[0].clone(), v[1].clone());
    match check(&query) {
        Ok(q) => {
            crate::ui::with_app(|a| a.smart_create(&name, &q));
        }
        Err(why) => {
            let text = format!("{}\n\n{}", tr(why), tr("Open it in foobar2000's search window instead? It checks any query, and its ⋯ menu has \"Create autoplaylist\"."));
            if crate::dialog::confirm(owner, &text, false) {
                crate::fb::library_search_show(&query);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(q: &str) -> (String, String) {
        let r = check(q).unwrap_or_else(|e| panic!("{q}: {e}"));
        (r.filter, r.sort)
    }

    #[test]
    fn accepts_the_documented_core() {
        assert_eq!(ok("%rating% GREATER 3"), ("%rating% GREATER 3".into(), String::new()));
        assert_eq!(ok("  pink floyd \"dark side\" "), ("pink floyd \"dark side\"".into(), String::new()));
        ok("genre HAS rock AND %date% GREATER 1999 AND NOT %album artist% IS \"Various Artists\"");
        ok("(artist HAS a OR artist HAS b) AND NOT (genre IS live)");
        ok("lyrics MISSING OR \"$meta(comment)\" PRESENT");
        ok("%last_played% DURING LAST 2 WEEKS");
        ok("%added% DURING LAST WEEK AND %play_count% EQUAL 0");
        ok("%added% SINCE 2024-02-29");
        assert_eq!(ok("%rating% EQUAL 5 SORT BY %album artist% - %album%"), ("%rating% EQUAL 5".into(), "%album artist% - %album%".into()));
        assert_eq!(ok("rock SORT ASCENDING BY %date%").1, "%date%");
    }

    #[test]
    fn refuses_everything_it_cannot_be_sure_of() {
        for q in [
            "", "   ", "artist HAS", "HAS rock", "artist HAS \"rock", "%rating GREATER 3", "%rating% GREATER three", "%rating% greater 3",
            "artist HAS a b", "a HAS b AND c HAS d OR e HAS f", "((artist HAS a)", "artist HAS a)", "NOT NOT artist HAS a", "artist IS AND",
            "she has it", "100% pure", "$meta(x) IS 1", "%added% SINCE 2023-02-29", "%added% DURING LAST 1 WEEKS", "%added% DURING LAST 2 WEEK",
            "%added% BEFORE yesterday", "rock SORT DESCENDING BY %date%", "rock SORT BY", "rock AND artist HAS x", "artist HAS x AND", "* HAS x",
            "artist HAS x\nAND y HAS z",
        ] {
            assert!(check(q).is_err(), "{q}");
        }
        assert!(check(&"(".repeat(40)).is_err());
        assert!(check(&format!("{}artist HAS a{}", "(".repeat(20), ")".repeat(20))).is_err()); // nesting is capped
    }
}
