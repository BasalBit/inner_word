//! Run-length encoded inline attributes.

use std::ops::Range;

use crate::attrs::InlineAttrs;

/// A run of `len` bytes of a block's text sharing the same attributes.
///
/// A block's runs are always normalised: no run is empty, two adjacent runs
/// never have equal attributes, and the lengths sum to the text length (an
/// empty text has no runs).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Run {
    /// Length in UTF-8 bytes.
    pub len: usize,
    /// The attributes of the run.
    pub attrs: InlineAttrs,
}

/// Total length covered by `runs`.
pub(crate) fn total(runs: &[Run]) -> usize {
    runs.iter().map(|r| r.len).sum()
}

/// Drops empty runs and merges adjacent equal runs.
pub(crate) fn normalize(runs: &mut Vec<Run>) {
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs.drain(..) {
        if r.len == 0 {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.attrs == r.attrs => last.len += r.len,
            _ => out.push(r),
        }
    }
    *runs = out;
}

/// Whether `runs` satisfy the normalisation invariant for a text of `len`.
pub(crate) fn is_normalized(runs: &[Run], len: usize) -> bool {
    if total(runs) != len {
        return false;
    }
    if runs.iter().any(|r| r.len == 0) {
        return false;
    }
    runs.windows(2).all(|w| w[0].attrs != w[1].attrs)
}

/// Ensures a run boundary at `offset` and returns the index of the first run
/// starting at or after `offset`.
fn split_at(runs: &mut Vec<Run>, offset: usize) -> usize {
    let mut pos = 0;
    for i in 0..runs.len() {
        if pos == offset {
            return i;
        }
        let end = pos + runs[i].len;
        if offset < end {
            let tail = Run {
                len: end - offset,
                attrs: runs[i].attrs.clone(),
            };
            runs[i].len = offset - pos;
            runs.insert(i + 1, tail);
            return i + 1;
        }
        pos = end;
    }
    runs.len()
}

/// Inserts `len` bytes with `attrs` at `offset`.
pub(crate) fn insert(runs: &mut Vec<Run>, offset: usize, len: usize, attrs: &InlineAttrs) {
    if len == 0 {
        return;
    }
    let i = split_at(runs, offset);
    runs.insert(
        i,
        Run {
            len,
            attrs: attrs.clone(),
        },
    );
    normalize(runs);
}

/// Appends `len` bytes with `attrs` after the last run: what [`insert`] at the end of
/// normalized runs leaves, without walking them.
pub(crate) fn append(runs: &mut Vec<Run>, len: usize, attrs: &InlineAttrs) {
    if len == 0 {
        return;
    }
    match runs.last_mut() {
        Some(last) if last.attrs == *attrs => last.len += len,
        _ => runs.push(Run {
            len,
            attrs: attrs.clone(),
        }),
    }
}

/// Inserts a sequence of runs at `offset`.
pub(crate) fn insert_runs(runs: &mut Vec<Run>, offset: usize, new: &[Run]) {
    if new.is_empty() {
        return;
    }
    let i = split_at(runs, offset);
    runs.splice(i..i, new.iter().cloned());
    normalize(runs);
}

/// Removes the bytes in `range`.
pub(crate) fn remove(runs: &mut Vec<Run>, range: Range<usize>) {
    if range.start >= range.end {
        return;
    }
    let start = split_at(runs, range.start);
    let end = split_at(runs, range.end);
    runs.drain(start..end);
    normalize(runs);
}

/// Copies the runs covering `range`.
pub(crate) fn slice(runs: &[Run], range: Range<usize>) -> Vec<Run> {
    let mut out = Vec::new();
    let mut pos = 0;
    for r in runs {
        let end = pos + r.len;
        let s = pos.max(range.start);
        let e = end.min(range.end);
        if s < e {
            out.push(Run {
                len: e - s,
                attrs: r.attrs.clone(),
            });
        }
        pos = end;
        if pos >= range.end {
            break;
        }
    }
    out
}

/// [`slice`] for ranges asked in order (each starting at or after the start of the one
/// before, as a table's cells come): the runs are walked once in all, not once per range. A
/// large table with formatting in its cells was cut in time of its cells times its runs.
pub(crate) struct Slicer<'a> {
    runs: &'a [Run],
    /// The first run that does not end before the last range asked, and where it starts.
    at: usize,
    pos: usize,
}

impl<'a> Slicer<'a> {
    pub(crate) fn new(runs: &'a [Run]) -> Slicer<'a> {
        Slicer {
            runs,
            at: 0,
            pos: 0,
        }
    }

    /// What `slice(runs, range)` gives.
    pub(crate) fn slice(&mut self, range: Range<usize>) -> Vec<Run> {
        // (The runs that end at or before the range's start give nothing to it or to any
        // range after it.)
        while let Some(r) = self.runs.get(self.at) {
            if self.pos + r.len > range.start {
                break;
            }
            self.pos += r.len;
            self.at += 1;
        }
        let mut out = Vec::new();
        let mut pos = self.pos;
        for r in &self.runs[self.at.min(self.runs.len())..] {
            let end = pos + r.len;
            let s = pos.max(range.start);
            let e = end.min(range.end);
            if s < e {
                out.push(Run {
                    len: e - s,
                    attrs: r.attrs.clone(),
                });
            }
            pos = end;
            if pos >= range.end {
                break;
            }
        }
        out
    }
}

/// Applies `f` to the attributes of every byte in `range`.
pub(crate) fn apply(runs: &mut Vec<Run>, range: Range<usize>, mut f: impl FnMut(&mut InlineAttrs)) {
    if range.start >= range.end {
        return;
    }
    let start = split_at(runs, range.start);
    let end = split_at(runs, range.end);
    for r in &mut runs[start..end] {
        f(&mut r.attrs);
    }
    normalize(runs);
}

/// The attributes of the byte at `offset` (the run containing it).
pub(crate) fn attrs_at(runs: &[Run], offset: usize) -> Option<&InlineAttrs> {
    let mut pos = 0;
    for r in runs {
        let end = pos + r.len;
        if offset < end {
            return Some(&r.attrs);
        }
        pos = end;
    }
    None
}

/// Iterates `(byte range, attrs)` for every run.
pub(crate) fn spans(runs: &[Run]) -> impl Iterator<Item = (Range<usize>, &InlineAttrs)> {
    runs.iter().scan(0usize, |pos, r| {
        let start = *pos;
        *pos += r.len;
        Some((start..*pos, &r.attrs))
    })
}

/// Iterates the runs overlapping `range`, clipped to it.
pub(crate) fn spans_in(
    runs: &[Run],
    range: Range<usize>,
) -> impl Iterator<Item = (Range<usize>, &InlineAttrs)> {
    spans(runs).filter_map(move |(r, a)| {
        let s = r.start.max(range.start);
        let e = r.end.min(range.end);
        (s < e).then_some((s..e, a))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> InlineAttrs {
        InlineAttrs {
            bold: true,
            ..Default::default()
        }
    }

    fn plain(len: usize) -> Run {
        Run {
            len,
            attrs: InlineAttrs::default(),
        }
    }

    #[test]
    fn insert_and_merge() {
        let mut runs = vec![plain(5)];
        insert(&mut runs, 2, 3, &bold());
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].len, 2);
        assert_eq!(runs[1].len, 3);
        assert!(runs[1].attrs.bold);
        assert_eq!(runs[2].len, 3);
        insert(&mut runs, 2, 1, &InlineAttrs::default());
        assert_eq!(runs[0].len, 3);
        assert!(is_normalized(&runs, 9));
    }

    #[test]
    fn remove_merges_neighbours() {
        let mut runs = vec![
            plain(2),
            Run {
                len: 3,
                attrs: bold(),
            },
            plain(2),
        ];
        remove(&mut runs, 2..5);
        assert_eq!(runs, vec![plain(4)]);
        remove(&mut runs, 0..4);
        assert!(runs.is_empty());
    }

    #[test]
    fn the_slicer_is_slice() {
        // Runs of lengths 0 to 3 with three attributes, and ranges in order (empty ones,
        // ones that start where the one before started, ones past the end).
        let a = InlineAttrs::default();
        let b = InlineAttrs::default().with(crate::InlineStyle::Bold);
        let c = InlineAttrs::default().with(crate::InlineStyle::Italic);
        let mut seed = 7u64;
        let mut next = |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        for _ in 0..500 {
            let runs: Vec<Run> = (0..next(12))
                .map(|_| Run {
                    len: next(4) as usize,
                    attrs: [&a, &b, &c][next(3) as usize].clone(),
                })
                .collect();
            let total: usize = runs.iter().map(|r| r.len).sum();
            let mut slicer = Slicer::new(&runs);
            let mut start = 0;
            for _ in 0..8 {
                start += next(3) as usize;
                let end = start + next(4) as usize;
                assert_eq!(
                    slicer.slice(start..end),
                    slice(&runs, start..end),
                    "{runs:?} {start}..{end} of {total}"
                );
            }
        }
    }

    /// `append` leaves what `insert` at the end leaves, on normalized runs.
    #[test]
    fn append_is_insert_at_the_end() {
        let kinds = [InlineAttrs::default(), bold(), {
            let mut a = bold();
            a.italic = true;
            a
        }];
        let mut a: Vec<Run> = Vec::new();
        let mut b: Vec<Run> = Vec::new();
        let mut len = 0;
        for k in 0..200usize {
            let attrs = &kinds[(k * 7 + k / 3) % 3];
            let n = k % 4;
            append(&mut a, n, attrs);
            insert(&mut b, len, n, attrs);
            len += n;
            assert_eq!(a, b, "after {k}");
            assert!(is_normalized(&a, len));
        }
    }

    #[test]
    fn apply_and_slice() {
        let mut runs = vec![plain(10)];
        apply(&mut runs, 3..6, |a| a.bold = true);
        assert_eq!(slice(&runs, 2..7).len(), 3);
        assert_eq!(attrs_at(&runs, 3).map(|a| a.bold), Some(true));
        assert_eq!(attrs_at(&runs, 6).map(|a| a.bold), Some(false));
        assert_eq!(attrs_at(&runs, 10), None);
        apply(&mut runs, 0..10, |a| a.bold = false);
        assert_eq!(runs, vec![plain(10)]);
        let spans: Vec<_> = spans_in(&runs, 2..4).map(|(r, _)| r).collect();
        assert_eq!(spans, vec![2..4]);
    }
}
