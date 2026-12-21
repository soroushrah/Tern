//! The text of a terminal (vt100), for Claude's tools: used by the window and by a machine with no window.

/// (0.15.0) Lines a terminal keeps above its screen by default (VS Code's default; Settings → General "Terminal
/// scrollback" chooses another). A kept line costs ~40 bytes per column (vt100 keeps every cell): 1,000 lines of 160
/// columns are ~6 MB.
pub const SCROLLBACK: usize = 1000;
static LINES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(SCROLLBACK);
/// The person's choice, for terminals opened from now on (0: the default).
pub fn set_scrollback(n: usize) { LINES.store(if n == 0 { SCROLLBACK } else { n }, std::sync::atomic::Ordering::Relaxed); }
pub fn scrollback() -> usize { LINES.load(std::sync::atomic::Ordering::Relaxed) }

/// How many lines went up out of view.
pub fn history(p: &mut vt100::Parser) -> usize { let cur = p.screen().scrollback(); p.set_scrollback(usize::MAX); let n = p.screen().scrollback(); p.set_scrollback(cur); n }

/// The last `n` lines of the terminal (scrolled-off lines included).
pub fn tail(p: &mut vt100::Parser, n: usize) -> String {
    let cur = p.screen().scrollback();
    let h = history(p);
    let (rows, cols) = p.screen().size();
    let total = h + rows as usize;
    let mut lines: Vec<Option<String>> = vec![None; total];
    let mut s = h as i64;
    loop {
        p.set_scrollback(s as usize);
        let start = h - s as usize;
        for (i, r) in p.screen().rows(0, cols).enumerate() { if let Some(slot) = lines.get_mut(start + i) { if slot.is_none() { *slot = Some(r); } } }
        if s == 0 { break }
        s = (s - rows as i64).max(0);
    }
    p.set_scrollback(cur);
    let mut v: Vec<String> = lines.into_iter().map(|l| l.unwrap_or_default().trim_end().to_string()).collect();
    while v.last().is_some_and(|l| l.is_empty()) { v.pop(); }
    v[v.len().saturating_sub(n)..].join("\n")
}
