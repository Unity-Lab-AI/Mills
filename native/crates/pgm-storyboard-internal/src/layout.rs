//! Where a new item goes when nobody dragged it there: a breakdown's children in a row or grid under their parent,
//! a `near` spot right of (else below) an item, the next free spot at the bottom of a level, and the bounds a view
//! fits to. All positions are in the coordinates of the level they are for (the parent's coordinate space); the gap
//! between items is [`GAP`]. Nothing here moves an existing item: a block that would overlap one shifts down.
use crate::model::{Doc, Item};

/// The space kept between items the library places (px).
pub const GAP: f64 = 24.0;

/// A rectangle in a level's coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect { pub x: f64, pub y: f64, pub w: f64, pub h: f64 }

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Rect { Rect { x, y, w, h } }
    /// An item's own rectangle (in its parent's coordinates).
    pub fn of(it: &Item) -> Rect { Rect { x: it.x, y: it.y, w: it.w, h: it.h } }
    /// Do the two rectangles share any area (touching edges do not count)?
    pub fn overlaps(&self, o: &Rect) -> bool { self.x < o.x + o.w && self.x + self.w > o.x && self.y < o.y + o.h && self.y + self.h > o.y }
    /// The lower edge (`y + h`).
    pub fn bottom(&self) -> f64 { self.y + self.h }
    /// The right edge (`x + w`).
    pub fn right(&self) -> f64 { self.x + self.w }
}

/// The box around some rectangles (None when there are none).
pub fn bounds(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    let (mut x1, mut y1, mut x2, mut y2, mut n) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, 0);
    for r in rects { n += 1; x1 = x1.min(r.x); y1 = y1.min(r.y); x2 = x2.max(r.right()); y2 = y2.max(r.bottom()); }
    if n == 0 { None } else { Some(Rect { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }) }
}

/// The board-coordinate box a view fits to: around the given items (else every top-level item), plus `pad` on each
/// side. None for an empty board.
pub fn fit_bounds(doc: &Doc, ids: Option<&[String]>, pad: f64) -> Option<Rect> {
    let rects: Vec<Rect> = match ids {
        Some(ids) if !ids.is_empty() => ids.iter().filter_map(|id| doc.items.get(id)).map(|it| { let (x, y) = doc.abs_pos(&it.id); Rect::new(x, y, it.w, it.h) }).collect(),
        _ => doc.children(None).iter().map(|it| Rect::of(it)).collect(),
    };
    bounds(rects).map(|b| Rect::new(b.x - pad, b.y - pad, b.w + 2.0 * pad, b.h + 2.0 * pad))
}

/// Is this rectangle free of every item on the level `parent` (ignoring the ids in `ignore`)?
pub fn is_free(doc: &Doc, parent: Option<&str>, r: &Rect, ignore: &[&str]) -> bool {
    !doc.children(parent).iter().any(|it| !ignore.contains(&it.id.as_str()) && Rect::of(it).overlaps(r))
}

/// Shifts a block down until it overlaps nothing on the level (at most 1000 steps; each step lands it just under the
/// lowest item it overlaps).
fn settle(doc: &Doc, parent: Option<&str>, mut r: Rect, ignore: &[&str]) -> Rect {
    for _ in 0..1000 {
        let lowest = doc.children(parent).iter().filter(|it| !ignore.contains(&it.id.as_str()) && Rect::of(it).overlaps(&r)).map(|it| it.y + it.h).fold(f64::NEG_INFINITY, f64::max);
        if lowest == f64::NEG_INFINITY { break; }
        r.y = lowest + GAP;
    }
    r
}

/// Positions for `n` children of `size` under the item `parent_id`, in the coordinates of that item's level: a row
/// for up to 4, else a grid as square as it gets, [`GAP`] apart, the whole block shifted down past anything it would
/// overlap. Empty when there is no such item.
pub fn breakdown(doc: &Doc, parent_id: &str, n: usize, size: (f64, f64)) -> Vec<(f64, f64)> {
    let Some(p) = doc.items.get(parent_id) else { return vec![] };
    if n == 0 { return vec![]; }
    let cols = if n <= 4 { n } else { (n as f64).sqrt().ceil() as usize };
    let rows = n.div_ceil(cols);
    let block = Rect::new(p.x, p.y + p.h + GAP, cols as f64 * size.0 + (cols as f64 - 1.0) * GAP, rows as f64 * size.1 + (rows as f64 - 1.0) * GAP);
    let block = settle(doc, p.parent.as_deref(), block, &[parent_id]);
    (0..n).map(|i| (block.x + (i % cols) as f64 * (size.0 + GAP), block.y + (i / cols) as f64 * (size.1 + GAP))).collect()
}

/// A free spot for an item of `size` next to `item_id` (same level): right of it when free, else below it, else
/// further down. None when there is no such item.
pub fn near(doc: &Doc, item_id: &str, size: (f64, f64)) -> Option<(f64, f64)> {
    let it = doc.items.get(item_id)?;
    let level = it.parent.as_deref();
    let right = Rect::new(it.x + it.w + GAP, it.y, size.0, size.1);
    if is_free(doc, level, &right, &[]) { return Some((right.x, right.y)); }
    let below = settle(doc, level, Rect::new(it.x, it.y + it.h + GAP, size.0, size.1), &[]);
    Some((below.x, below.y))
}

/// The next free spot at the bottom of a level for an item of `size`: under everything there, at the level's left
/// edge ((0, 0) on an empty level).
pub fn free_spot(doc: &Doc, parent: Option<&str>, size: (f64, f64)) -> (f64, f64) {
    match bounds(doc.children(parent).iter().map(|it| Rect::of(it))) {
        Some(b) => { let r = settle(doc, parent, Rect::new(b.x, b.bottom() + GAP, size.0, size.1), &[]); (r.x, r.y) }
        None => (0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::normalize;
    use serde_json::json;

    fn board() -> Doc {
        normalize(&json!({ "items": {
            "c1": { "kind": "card", "x": 0, "y": 0, "w": 240, "h": 160 },
            "c2": { "kind": "card", "x": 100, "y": 200, "w": 240, "h": 160 },
            "c3": { "kind": "card", "x": 264, "y": 0, "w": 240, "h": 160 } } })).unwrap()
    }

    #[test]
    fn a_breakdown_lands_under_its_parent_without_overlapping() {
        let d = board();
        let pos = breakdown(&d, "c1", 5, (240.0, 160.0));
        assert_eq!(pos.len(), 5);
        let rects: Vec<Rect> = pos.iter().map(|(x, y)| Rect::new(*x, *y, 240.0, 160.0)).collect();
        for r in &rects { for it in d.items.values() { assert!(!r.overlaps(&Rect::of(it)), "{r:?} overlaps {}", it.id); } }
        for (i, a) in rects.iter().enumerate() { for b in &rects[i + 1..] { assert!(!a.overlaps(b)); } }
        assert_eq!(pos[0], (0.0, 384.0), "c2 (bottom 360) pushed the block down");
        assert_eq!(pos[1], (264.0, 384.0));
        assert_eq!(pos[3], (0.0, 568.0), "5 children: a 3-column grid");
        assert!(breakdown(&d, "zz", 2, (1.0, 1.0)).is_empty());
    }

    #[test]
    fn near_goes_right_then_below() {
        let d = board();
        assert_eq!(near(&d, "c3", (240.0, 160.0)), Some((528.0, 0.0)), "right of c3 is free");
        assert_eq!(near(&d, "c1", (240.0, 160.0)), Some((0.0, 384.0)), "right of c1 is c3, below c1 is c2: further down");
        assert_eq!(free_spot(&d, None, (100.0, 100.0)), (0.0, 384.0));
        assert_eq!(free_spot(&d, Some("c1"), (100.0, 100.0)), (0.0, 0.0));
        let fit = fit_bounds(&d, None, 10.0).unwrap();
        assert_eq!((fit.x, fit.y, fit.w, fit.h), (-10.0, -10.0, 524.0, 380.0));
    }
}
