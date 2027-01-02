//! Smart playlists: a name and a foobar2000 query become an autoplaylist (autoplaylist_manager).
//!
//! The core reports a query it cannot parse by throwing a C++ exception, and no exception may reach a
//! Rust frame (docs/MIMARI.md R4): Nova is built with panic=abort, so it would end foobar2000. The core
//! has no call that tests a query without throwing. So `check` only lets through the documented core of
//! the query syntax, written strictly; every other query is handed to foobar2000's own Media Library
//! Search window, which shows syntax errors itself and can create the autoplaylist from its menu.

use crate::app::App;
use crate::gfx::utf16;
use crate::lang::tr;
use crate::win::*;
use std::sync::atomic::{AtomicU32, Ordering};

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
    let font = crate::ui::with_app(|a| a.edit_font_handle()).unwrap_or(std::ptr::null_mut());
    let hint = tr("Examples:  %rating% GREATER 3     genre HAS rock AND %date% GREATER 1999     %added% DURING LAST 2 WEEKS SORT BY %album%");
    let Some(v) = prompt(owner, font, tr("New smart playlist"), &[(tr("Name"), tr("Smart playlist")), (tr("Query"), "")], hint, tr("Create")) else { return };
    let (name, query) = (v[0].clone(), v[1].clone());
    match check(&query) {
        Ok(q) => {
            crate::ui::with_app(|a| a.smart_create(&name, &q));
        }
        Err(why) => {
            let text = format!("{}\n\n{}\0", tr(why), tr("Open it in foobar2000's search window instead? It checks any query, and its ⋯ menu has \"Create autoplaylist\"."));
            if MessageBoxW(owner, utf16(&text).as_ptr(), utf16("Nova\0").as_ptr(), 0x4 | 0x20 /*MB_YESNO | MB_ICONQUESTION*/) == IDYES {
                crate::fb::library_search_show(&query);
            }
        }
    }
}

// ---------- the prompt: labelled edit boxes in a small modal window ----------

#[repr(C)]
struct Msg {
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    time: u32,
    pt: POINT,
    private: u32,
}
#[link(name = "user32")]
extern "system" {
    fn GetMessageW(msg: *mut Msg, h: HWND, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> LRESULT;
    fn IsDialogMessageW(h: HWND, msg: *mut Msg) -> i32;
    fn EnableWindow(h: HWND, on: i32) -> i32;
    fn PostQuitMessage(code: i32);
}

/// 0 open, 1 OK, 2 cancelled. Main thread only, one prompt at a time.
static DONE: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn prompt_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Enter and Esc arrive as IDOK (1) and IDCANCEL (2) through IsDialogMessageW
        WM_COMMAND if matches!(wp & 0xFFFF, 1 | 2) => DONE.store((wp & 0xFFFF) as u32, Ordering::Relaxed),
        WM_CLOSE => DONE.store(2, Ordering::Relaxed),
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

/// Asks for the values of `fields` (label, start value). Runs a message loop: call with the app NOT borrowed.
pub unsafe fn prompt(owner: HWND, font: HGDIOBJ, title: &str, fields: &[(&str, &str)], hint: &str, ok: &str) -> Option<Vec<String>> {
    // only the windows are made per-monitor aware: the loop below also runs foobar2000's own messages
    let (dlg, boxes) = with_pmv2(|| build(owner, font, title, fields, hint, ok))?;
    DONE.store(0, Ordering::Relaxed);
    EnableWindow(owner, 0);
    ShowWindow(dlg, SW_SHOW);
    SendMessageW(boxes[0], EM_SETSEL, 0, -1);
    SetFocus(boxes[0]);
    let mut msg: Msg = std::mem::zeroed();
    while DONE.load(Ordering::Relaxed) == 0 && IsWindow(dlg) != 0 {
        let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
        if r <= 0 {
            if r == 0 {
                PostQuitMessage(msg.wparam as i32); // foobar2000 is quitting: pass it on to its own loop
            }
            DONE.store(2, Ordering::Relaxed);
        } else if IsDialogMessageW(dlg, &mut msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let read = |e: HWND| {
        let mut buf = [0u16; 1024];
        let n = GetWindowTextW(e, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    };
    let out = (DONE.load(Ordering::Relaxed) == 1).then(|| boxes.iter().map(|&b| read(b)).collect());
    EnableWindow(owner, 1); // before the prompt goes, so the owner gets the activation back
    DestroyWindow(dlg);
    out
}

/// The prompt window and its edit boxes.
unsafe fn build(owner: HWND, font: HGDIOBJ, title: &str, fields: &[(&str, &str)], hint: &str, ok: &str) -> Option<(HWND, Vec<HWND>)> {
    static CLASS: [u16; 11] = wide("NovaPrompt");
    static REGISTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let inst = GetModuleHandleW(std::ptr::null());
    if !REGISTERED.swap(true, Ordering::AcqRel) {
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: prompt_proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW as *const u16),
            hbrBackground: 16 as *mut _, // COLOR_BTNFACE + 1
            lpszMenuName: std::ptr::null(),
            lpszClassName: CLASS.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        });
    }
    let title = utf16(&format!("{title}\0"));
    let dlg = CreateWindowExW(0, CLASS.as_ptr(), title.as_ptr(), WS_POPUP | WS_CAPTION | 0x0008_0000 /*WS_SYSMENU*/, 0, 0, 100, 100, owner, std::ptr::null_mut(), inst, std::ptr::null_mut());
    if dlg.is_null() {
        return None;
    }
    let s = GetDpiForWindow(dlg).max(96) as f32 / 96.0;
    let px = |v: f32| (v * s) as i32;
    const TAB: u32 = 0x0001_0000; // WS_TABSTOP
    let child = |class: &str, text: &str, style: u32, x: f32, y: f32, w: f32, h: f32, id: usize| {
        let c = CreateWindowExW(
            0, utf16(&format!("{class}\0")).as_ptr(), utf16(&format!("{text}\0")).as_ptr(), WS_CHILD | WS_VISIBLE | style,
            px(x), px(y), px(w), px(h), dlg, id as *mut _, inst, std::ptr::null_mut(),
        );
        SendMessageW(c, WM_SETFONT, font as usize, 0);
        c
    };
    const W: f32 = 540.0;
    let mut y = 14.0;
    let mut boxes = Vec::new();
    for (i, (label, value)) in fields.iter().enumerate() {
        child("STATIC", label, 0, 16.0, y, W - 32.0, 18.0, 0);
        boxes.push(child("EDIT", value, 0x0080_0000 /*WS_BORDER*/ | TAB | ES_AUTOHSCROLL, 16.0, y + 20.0, W - 32.0, 26.0, 10 + i));
        y += 58.0;
    }
    child("STATIC", hint, 0x80 /*SS_NOPREFIX*/, 16.0, y - 4.0, W - 32.0, 38.0, 0);
    y += 42.0;
    child("BUTTON", ok, TAB | 1 /*BS_DEFPUSHBUTTON*/, W - 216.0, y, 96.0, 30.0, 1);
    child("BUTTON", tr("Cancel"), TAB, W - 112.0, y, 96.0, 30.0, 2);
    // centred on the owner
    let (mut wr, mut cr, mut or) = (RECT::default(), RECT::default(), RECT::default());
    GetWindowRect(dlg, &mut wr);
    GetClientRect(dlg, &mut cr);
    GetWindowRect(owner, &mut or);
    let (w, h) = (px(W) + (wr.right - wr.left) - cr.right, px(y + 44.0) + (wr.bottom - wr.top) - cr.bottom);
    SetWindowPos(dlg, std::ptr::null_mut(), (or.left + or.right - w) / 2, (or.top + or.bottom - h) / 2, w, h, SWP_NOZORDER);
    Some((dlg, boxes))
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
