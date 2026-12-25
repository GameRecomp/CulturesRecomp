// SPDX-License-Identifier: MIT
//! Regions as lists of rectangles that do not overlap, the region objects, and the clip region
//! of a DC. A region that would need more rectangles than it has room for keeps the ones it has.

use super::types::*;
use super::{dc, gobj, new_object};
use crate::api::*;

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect { l, t, r, b }
    }

    pub fn is_empty(&self) -> bool {
        self.l >= self.r || self.t >= self.b
    }

    pub fn and(&self, o: Rect) -> Rect {
        Rect::new(
            self.l.max(o.l),
            self.t.max(o.t),
            self.r.min(o.r),
            self.b.min(o.b),
        )
    }

    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(
            self.l.wrapping_add(dx),
            self.t.wrapping_add(dy),
            self.r.wrapping_add(dx),
            self.b.wrapping_add(dy),
        )
    }
}

impl Rgn {
    pub const EMPTY: Rgn = Rgn {
        n: 0,
        r: [Rect::new(0, 0, 0, 0); RGN_RECTS],
    };

    pub fn from(r: Rect) -> Rgn {
        let mut g = Rgn::EMPTY;
        g.push(r);
        g
    }

    pub fn rects(&self) -> &[Rect] {
        &self.r[..self.n.clamp(0, RGN_RECTS as i32) as usize]
    }

    fn push(&mut self, r: Rect) {
        if !r.is_empty() && (self.n.max(0) as usize) < RGN_RECTS {
            self.r[self.n.max(0) as usize] = r;
            self.n = self.n.max(0) + 1;
        }
    }

    pub fn and_rect(&mut self, r: Rect) {
        let mut out = Rgn::EMPTY;
        for x in self.rects() {
            out.push(x.and(r));
        }
        *self = out;
    }

    pub fn cut_rect(&mut self, c: Rect) {
        let mut out = Rgn::EMPTY;
        for &a in self.rects() {
            let x = a.and(c);
            if x.is_empty() {
                out.push(a);
                continue;
            }
            out.push(Rect::new(a.l, a.t, a.r, x.t)); // above
            out.push(Rect::new(a.l, x.b, a.r, a.b)); // below
            out.push(Rect::new(a.l, x.t, x.l, x.b)); // left
            out.push(Rect::new(x.r, x.t, a.r, x.b)); // right
        }
        *self = out;
    }

    pub fn add_rect(&mut self, r: Rect) {
        if r.is_empty() {
            return;
        }
        // The new rectangle without what is there already.
        let mut add = Rgn::from(r);
        for &x in self.rects() {
            add.cut_rect(x);
        }
        for &a in add.rects() {
            if self.n.max(0) as usize == RGN_RECTS {
                // Full: the bounding box of everything (draws a little more).
                let (b, a) = (self.bounds(), add.bounds());
                *self = Rgn::from(Rect::new(
                    a.l.min(b.l),
                    a.t.min(b.t),
                    a.r.max(b.r),
                    a.b.max(b.b),
                ));
                return;
            }
            self.push(a);
        }
    }

    pub fn and(&mut self, h: &Rgn) {
        let mut out = Rgn::EMPTY;
        for a in self.rects() {
            for &b in h.rects() {
                out.push(a.and(b));
            }
        }
        *self = out;
    }

    pub fn cut(&mut self, h: &Rgn) {
        for &r in h.rects() {
            self.cut_rect(r);
        }
    }

    pub fn add(&mut self, h: &Rgn) {
        for &r in h.rects() {
            self.add_rect(r);
        }
    }

    pub fn offset(&mut self, dx: i32, dy: i32) {
        let n = self.rects().len();
        for r in &mut self.r[..n] {
            *r = r.offset(dx, dy);
        }
    }

    pub fn bounds(&self) -> Rect {
        let mut rects = self.rects().iter();
        let Some(&first) = rects.next() else {
            return Rect::default();
        };
        rects.fold(first, |b, r| {
            Rect::new(b.l.min(r.l), b.t.min(r.t), b.r.max(r.r), b.b.max(r.b))
        })
    }

    pub fn has(&self, x: i32, y: i32) -> bool {
        self.rects()
            .iter()
            .any(|r| x >= r.l && x < r.r && y >= r.t && y < r.b)
    }

    /// NULLREGION, SIMPLEREGION or COMPLEXREGION.
    fn kind(&self) -> u32 {
        match self.n {
            0 => 1,
            1 => 2,
            _ => 3,
        }
    }
}

const RGN_ERROR: u32 = 0;

fn get_rect(p: u32) -> Rect {
    let v = |at| ld32(p + at) as i32;
    Rect::new(v(0), v(4), v(8), v(12))
}

fn put_rect(p: u32, r: Rect) {
    for (i, v) in [r.l, r.t, r.r, r.b].into_iter().enumerate() {
        st32(p + 4 * i as u32, v as u32);
    }
}

fn new_region(r: Rect) -> u32 {
    let h = new_object(OB_REGION);
    if let Some(o) = gobj(h, OB_REGION) {
        o.rgn = Rgn::from(r);
    }
    h
}

fn region(h: u32) -> Option<&'static mut Rgn> {
    gobj(h, OB_REGION).map(|o| &mut o.rgn)
}

impl Dc {
    /// The DC's whole drawing area, as the start of a clip region.
    fn whole(&self) -> Rgn {
        if self.vis.n >= 0 {
            let mut g = self.vis;
            g.offset(-self.org_x, -self.org_y);
            g
        } else {
            Rgn::from(Rect::new(0, 0, self.target.w as i32, self.target.h as i32))
        }
    }

    /// The whole area within the program's clip region.
    fn visible(&self) -> Rgn {
        let mut g = self.whole();
        if self.has_clip {
            g.and(&self.clip);
        }
        g
    }

    /// The clip region, made from the whole area if there is none yet.
    fn clip_region(&mut self) -> &mut Rgn {
        if !self.has_clip {
            self.clip = self.whole();
            self.has_clip = true;
        }
        &mut self.clip
    }

    pub fn logical(&self, l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect::new(self.x(l), self.y(t), self.x(r), self.y(b))
    }
}

stdcall! {
    fn create_rect_rgn(c, l, t, r, b) { new_region(Rect::new(l as i32, t as i32, r as i32, b as i32)) }
    fn create_rect_rgn_indirect(c, rect) { new_region(get_rect(rect)) }
    fn set_rect_rgn(c, h, l, t, r, b) {
        match region(h) {
            Some(g) => {
                *g = Rgn::from(Rect::new(l as i32, t as i32, r as i32, b as i32));
                1
            }
            None => 0,
        }
    }
    // RGN_AND 1, OR 2, XOR 3, DIFF 4, COPY 5.
    fn combine_rgn(c, destination, a, b, mode) {
        let a = region(a).map(|g| *g);
        let b = region(b).map(|g| *g);
        let (Some(d), Some(a)) = (region(destination), a) else {
            return RGN_ERROR;
        };
        if mode != 5 && b.is_none() {
            return RGN_ERROR;
        }
        let b = b.unwrap_or(Rgn::EMPTY);
        let mut r = a;
        match mode {
            1 => r.and(&b),
            2 => r.add(&b),
            3 => {
                let mut both = a;
                both.and(&b);
                r.add(&b);
                r.cut(&both);
            }
            4 => r.cut(&b),
            _ => {}
        }
        *d = r;
        r.kind()
    }
    fn offset_rgn(c, h, dx, dy) {
        match region(h) {
            Some(g) => {
                g.offset(dx as i32, dy as i32);
                g.kind()
            }
            None => RGN_ERROR,
        }
    }
    fn get_rgn_box(c, h, rect) {
        match region(h) {
            Some(g) => {
                put_rect(rect, g.bounds());
                g.kind()
            }
            None => RGN_ERROR,
        }
    }
    fn pt_in_region(c, h, x, y) { region(h).is_some_and(|g| g.has(x as i32, y as i32)).into() }
    fn rect_in_region(c, h, rect) {
        match region(h) {
            Some(g) => {
                let mut r = *g;
                r.and_rect(get_rect(rect));
                (r.n > 0).into()
            }
            None => 0,
        }
    }
    // A copy of the region (device coordinates); null: none.
    fn select_clip_rgn(c, hdc, h) {
        let Some(d) = dc(hdc) else {
            return RGN_ERROR;
        };
        let g = region(h);
        d.has_clip = g.is_some();
        if let Some(g) = g {
            d.clip = *g;
        }
        d.visible().kind()
    }
    fn ext_select_clip_rgn(c, hdc, h, mode) {
        let g = region(h).map(|g| *g);
        let Some(d) = dc(hdc) else {
            return RGN_ERROR;
        };
        match g {
            Some(g) if mode != 5 => {
                let clip = d.clip_region();
                match mode {
                    1 => clip.and(&g),
                    2 => clip.add(&g),
                    4 => clip.cut(&g),
                    _ => {}
                }
            }
            g => {
                d.has_clip = g.is_some();
                if let Some(g) = g {
                    d.clip = g;
                }
            }
        }
        if d.has_clip { d.clip.kind() } else { d.vis.kind() }
    }
    // Logical coordinates.
    fn intersect_clip_rect(c, hdc, l, t, r, b) {
        let Some(d) = dc(hdc) else {
            return RGN_ERROR;
        };
        let rect = d.logical(l as i32, t as i32, r as i32, b as i32);
        let clip = d.clip_region();
        clip.and_rect(rect);
        clip.kind()
    }
    fn exclude_clip_rect(c, hdc, l, t, r, b) {
        let Some(d) = dc(hdc) else {
            return RGN_ERROR;
        };
        let rect = d.logical(l as i32, t as i32, r as i32, b as i32);
        let clip = d.clip_region();
        clip.cut_rect(rect);
        clip.kind()
    }
    fn get_clip_box(c, hdc, rect) {
        let Some(d) = dc(hdc) else {
            return RGN_ERROR;
        };
        // In logical coordinates.
        let b = d.visible().bounds().offset(d.worg_x - d.vorg_x, d.worg_y - d.vorg_y);
        put_rect(rect, b);
        if b.is_empty() { 1 } else { 2 }
    }
    // 1 with a copy of the clip region, 0 if there is none.
    fn get_clip_rgn(c, hdc, h) {
        let (Some(d), Some(g)) = (dc(hdc), region(h)) else {
            return u32::MAX;
        };
        if !d.has_clip {
            return 0;
        }
        *g = d.clip;
        1
    }
    fn pt_visible(c, hdc, x, y) {
        dc(hdc).is_some_and(|d| d.visible().has(d.x(x as i32), d.y(y as i32))).into()
    }
    fn rect_visible(c, hdc, rect) {
        let Some(d) = dc(hdc) else {
            return 0;
        };
        let mut g = d.visible();
        let r = get_rect(rect);
        g.and_rect(d.logical(r.l, r.t, r.r, r.b));
        (g.n > 0).into()
    }
}

pub fn register_all() {
    register(
        "GDI32.dll",
        &[
            ("CreateRectRgn", create_rect_rgn),
            ("CreateRectRgnIndirect", create_rect_rgn_indirect),
            ("SetRectRgn", set_rect_rgn),
            ("CombineRgn", combine_rgn),
            ("OffsetRgn", offset_rgn),
            ("GetRgnBox", get_rgn_box),
            ("PtInRegion", pt_in_region),
            ("RectInRegion", rect_in_region),
            ("SelectClipRgn", select_clip_rgn),
            ("ExtSelectClipRgn", ext_select_clip_rgn),
            ("IntersectClipRect", intersect_clip_rect),
            ("ExcludeClipRect", exclude_clip_rect),
            ("GetClipBox", get_clip_box),
            ("GetClipRgn", get_clip_rgn),
            ("PtVisible", pt_visible),
            ("RectVisible", rect_visible),
        ],
    );
}

// ---- for the modules still in C (dc.h) ----

#[no_mangle]
pub extern "C" fn rc_rgn_empty(g: &mut Rgn) {
    g.n = 0;
}

#[no_mangle]
pub extern "C" fn rc_rgn_set(g: &mut Rgn, l: i32, t: i32, r: i32, b: i32) {
    *g = Rgn::from(Rect::new(l, t, r, b));
}

#[no_mangle]
pub extern "C" fn rc_rgn_and_rect(g: &mut Rgn, r: Rect) {
    g.and_rect(r);
}

#[no_mangle]
pub extern "C" fn rc_rgn_cut_rect(g: &mut Rgn, r: Rect) {
    g.cut_rect(r);
}

#[no_mangle]
pub extern "C" fn rc_rgn_add_rect(g: &mut Rgn, r: Rect) {
    g.add_rect(r);
}

#[no_mangle]
pub extern "C" fn rc_rgn_and(g: &mut Rgn, h: &Rgn) {
    g.and(h);
}

#[no_mangle]
pub extern "C" fn rc_rgn_cut(g: &mut Rgn, h: &Rgn) {
    g.cut(h);
}

#[no_mangle]
pub extern "C" fn rc_rgn_add(g: &mut Rgn, h: &Rgn) {
    g.add(h);
}

#[no_mangle]
pub extern "C" fn rc_rgn_offset(g: &mut Rgn, dx: i32, dy: i32) {
    g.offset(dx, dy);
}

#[no_mangle]
pub extern "C" fn rc_rgn_box(g: &Rgn) -> Rect {
    g.bounds()
}

#[no_mangle]
pub extern "C" fn rc_rgn_has(g: &Rgn, x: i32, y: i32) -> bool {
    g.has(x, y)
}

#[no_mangle]
pub extern "C" fn rc_rect_empty(r: Rect) -> bool {
    r.is_empty()
}

#[no_mangle]
pub extern "C" fn rc_rect_and(a: Rect, b: Rect) -> Rect {
    a.and(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_and_adding_keeps_rectangles_apart() {
        let mut g = Rgn::from(Rect::new(0, 0, 10, 10));
        g.cut_rect(Rect::new(2, 2, 8, 8));
        assert_eq!(g.n, 4);
        assert!(g.has(1, 1) && !g.has(5, 5));
        g.add_rect(Rect::new(0, 0, 10, 10));
        let area: i32 = g.rects().iter().map(|r| (r.r - r.l) * (r.b - r.t)).sum();
        assert_eq!(area, 100);
    }
}
