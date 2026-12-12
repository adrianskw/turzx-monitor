//! Shape rasterizers ported from Pillow's libImaging/Draw.c and the ImageDraw wrappers
//! around them (rounded rectangles, curve joints), so shapes cover the same pixels as
//! they did under Pillow. Coordinates arrive as Pillow's C layer sees them: integers,
//! already truncated or snapped by the caller.

use crate::img::Image;

#[inline]
fn round_up32(f: f32) -> i32 {
    if f >= 0.0 {
        ((f + 0.5) as f64).floor() as i32
    } else {
        -((f.abs() + 0.5) as f64).floor() as i32
    }
}

#[inline]
fn round_down32(f: f32) -> i32 {
    if f >= 0.0 {
        ((f - 0.5) as f64).ceil() as i32
    } else {
        -((f.abs() - 0.5) as f64).ceil() as i32
    }
}

#[inline]
fn round_up64(f: f64) -> i32 {
    if f >= 0.0 {
        (f + 0.5).floor() as i32
    } else {
        -(f.abs() + 0.5).floor() as i32
    }
}

#[inline]
fn round_down64(f: f64) -> i32 {
    if f >= 0.0 {
        (f - 0.5).ceil() as i32
    } else {
        -(f.abs() - 0.5).ceil() as i32
    }
}

pub fn point(im: &mut Image, x: i32, y: i32, ink: &[u8]) {
    if x >= 0 && x < im.w && y >= 0 && y < im.h {
        let i = im.idx(x, y);
        let n = im.ch;
        im.data[i..i + n].copy_from_slice(&ink[..n]);
    }
}

pub fn hline(im: &mut Image, x0: i32, y0: i32, x1: i32, ink: &[u8]) {
    if y0 < 0 || y0 >= im.h {
        return;
    }
    let mut x0 = x0;
    let mut x1 = x1;
    if x0 < 0 {
        x0 = 0;
    } else if x0 >= im.w {
        return;
    }
    if x1 < 0 {
        return;
    } else if x1 >= im.w {
        x1 = im.w - 1;
    }
    let n = im.ch;
    for x in x0..=x1 {
        let i = im.idx(x, y0);
        im.data[i..i + n].copy_from_slice(&ink[..n]);
    }
}

/// Bresenham line, end point excluded (Pillow line32).
pub fn line(im: &mut Image, x0: i32, y0: i32, x1: i32, y1: i32, ink: &[u8]) {
    let (mut x0, mut y0) = (x0, y0);
    let (mut dx, xs) = if x1 - x0 < 0 {
        (x0 - x1, -1)
    } else {
        (x1 - x0, 1)
    };
    let (mut dy, ys) = if y1 - y0 < 0 {
        (y0 - y1, -1)
    } else {
        (y1 - y0, 1)
    };
    if dx == 0 {
        for _ in 0..dy {
            point(im, x0, y0, ink);
            y0 += ys;
        }
    } else if dy == 0 {
        for _ in 0..dx {
            point(im, x0, y0, ink);
            x0 += xs;
        }
    } else if dx > dy {
        let n = dx;
        dy += dy;
        let mut e = dy - dx;
        dx += dx;
        for _ in 0..n {
            point(im, x0, y0, ink);
            if e >= 0 {
                y0 += ys;
                e -= dx;
            }
            e += dy;
            x0 += xs;
        }
    } else {
        let n = dy;
        dx += dx;
        let mut e = dx - dy;
        dy += dy;
        for _ in 0..n {
            point(im, x0, y0, ink);
            if e >= 0 {
                x0 += xs;
                e -= dy;
            }
            e += dx;
            y0 += ys;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Edge {
    x0: i32,
    y0: i32,
    xmin: i32,
    ymin: i32,
    xmax: i32,
    ymax: i32,
    dx: f32,
}

fn add_edge(x0: i32, y0: i32, x1: i32, y1: i32) -> Edge {
    let (xmin, xmax) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    let (ymin, ymax) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
    let dx = if y0 == y1 {
        0.0
    } else {
        (x1 - x0) as f32 / (y1 - y0) as f32
    };
    Edge {
        x0,
        y0,
        xmin,
        ymin,
        xmax,
        ymax,
        dx,
    }
}

/// Scan-line polygon filler (Pillow polygon_generic, non-blending path).
fn polygon_generic(im: &mut Image, e: &[Edge], ink: &[u8]) {
    if e.is_empty() {
        return;
    }
    let mut ymin = im.h - 1;
    let mut ymax = 0;
    let mut table: Vec<&Edge> = Vec::new();
    for edge in e {
        ymin = ymin.min(edge.ymin);
        ymax = ymax.max(edge.ymax);
        if edge.ymin == edge.ymax {
            hline(im, edge.xmin, edge.ymin, edge.xmax, ink);
            continue;
        }
        table.push(edge);
    }
    if ymin < 0 {
        ymin = 0;
    }
    if ymax > im.h {
        ymax = im.h;
    }
    let at = |edge: &Edge, y: i32| -> f32 { (y - edge.y0) as f32 * edge.dx + edge.x0 as f32 };
    let mut xx: Vec<f32> = Vec::with_capacity(table.len() * 2);
    while ymin <= ymax {
        xx.clear();
        for i in 0..table.len() {
            let current = table[i];
            if ymin >= current.ymin && ymin <= current.ymax {
                xx.push(at(current, ymin));
                if ymin == current.ymax && ymin < ymax {
                    let last = *xx.last().unwrap();
                    xx.push(last);
                } else if (ymin == current.ymin || ymin == current.ymax) && current.dx != 0.0 {
                    for other in table.iter().take(i) {
                        if (ymin != other.ymin && ymin != other.ymax) || other.dx == 0.0 {
                            continue;
                        }
                        let last = *xx.last().unwrap();
                        if last.round() == at(other, ymin).round() {
                            let offset = if ymin == current.ymax { -1 } else { 1 };
                            let adjacent = at(current, ymin + offset);
                            if ymin + offset >= other.ymin && ymin + offset <= other.ymax {
                                let adjacent_other = at(other, ymin + offset);
                                let j = xx.len() - 1;
                                if xx[j] > adjacent + 1.0 && xx[j] > adjacent_other + 1.0 {
                                    xx[j] = ((adjacent as f64).max(adjacent_other as f64) as f32)
                                        .round()
                                        + 1.0;
                                } else if xx[j] < adjacent - 1.0 && xx[j] < adjacent_other - 1.0 {
                                    xx[j] = ((adjacent as f64).min(adjacent_other as f64) as f32)
                                        .round()
                                        - 1.0;
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }
        xx.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut i = 1;
        while i < xx.len() {
            hline(im, round_up32(xx[i - 1]), ymin, round_down32(xx[i]), ink);
            i += 2;
        }
        ymin += 1;
    }
}

pub fn wide_line(im: &mut Image, x0: i32, y0: i32, x1: i32, y1: i32, ink: &[u8], width: i32) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    if dx == 0 && dy == 0 {
        point(im, x0, y0, ink);
        return;
    }
    let big = (dx as f64).hypot(dy as f64);
    let small = (width - 1) as f64 / 2.0;
    let ratio_max = round_up64(small) as f64 / big;
    let ratio_min = round_down64(small) as f64 / big;
    let dxmin = round_down64(ratio_min * dy as f64);
    let dxmax = round_down64(ratio_max * dy as f64);
    let dymin = round_down64(ratio_min * dx as f64);
    let dymax = round_down64(ratio_max * dx as f64);
    let v = [
        (x0 - dxmin, y0 + dymax),
        (x1 - dxmin, y1 + dymax),
        (x1 + dxmax, y1 - dymin),
        (x0 + dxmax, y0 - dymin),
    ];
    let e = [
        add_edge(v[0].0, v[0].1, v[1].0, v[1].1),
        add_edge(v[1].0, v[1].1, v[2].0, v[2].1),
        add_edge(v[2].0, v[2].1, v[3].0, v[3].1),
        add_edge(v[3].0, v[3].1, v[0].0, v[0].1),
    ];
    polygon_generic(im, &e, ink);
}

/// ImagingDrawRectangle. Inclusive corners; callers guarantee x1 >= x0, y1 >= y0.
#[allow(clippy::too_many_arguments)]
pub fn rectangle(
    im: &mut Image,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    ink: &[u8],
    fill: bool,
    width: i32,
) {
    let (mut y0, mut y1) = if y0 > y1 { (y1, y0) } else { (y0, y1) };
    if fill {
        if y0 < 0 {
            y0 = 0;
        } else if y0 >= im.h {
            return;
        }
        if y1 < 0 {
            return;
        } else if y1 > im.h {
            y1 = im.h;
        }
        for y in y0..=y1 {
            hline(im, x0, y, x1, ink);
        }
    } else {
        let width = if width == 0 { 1 } else { width };
        for i in 0..width {
            hline(im, x0, y0 + i, x1, ink);
            hline(im, x0, y1 - i, x1, ink);
            if y0 + width <= y1 - width + 1 {
                line(im, x1 - i, y0 + width, x1 - i, y1 - width + 1, ink);
                line(im, x0 + i, y0 + width, x0 + i, y1 - width + 1, ink);
            }
        }
    }
}

/// ImagingDrawPolygon, filled.
pub fn polygon_fill(im: &mut Image, xy: &[(i32, i32)], ink: &[u8]) {
    let count = xy.len();
    if count == 0 {
        return;
    }
    let mut e: Vec<Edge> = Vec::with_capacity(count);
    let mut i = 0;
    while i + 1 < count {
        let (x0, y0) = xy[i];
        let (x1, y1) = xy[i + 1];
        if y0 == y1 && i != 0 && y0 == xy[i - 1].1 {
            // a horizontal line straight after another: extend that one
            let px = xy[i - 1].0;
            if x1 > x0 && x0 > px {
                e.last_mut().unwrap().xmax = x1;
                i += 1;
                continue;
            } else if x1 < x0 && x0 < px {
                e.last_mut().unwrap().xmin = x1;
                i += 1;
                continue;
            }
        }
        e.push(add_edge(x0, y0, x1, y1));
        i += 1;
    }
    if xy[i] != xy[0] {
        e.push(add_edge(xy[i].0, xy[i].1, xy[0].0, xy[0].1));
    }
    polygon_generic(im, &e, ink);
}

/// ImageDraw draw_lines: width 1 Bresenham segments plus the last point, or wide segments.
pub fn lines(im: &mut Image, xy: &[(i32, i32)], ink: &[u8], width: i32) {
    if width == 1 {
        for p in xy.windows(2) {
            line(im, p[0].0, p[0].1, p[1].0, p[1].1, ink);
        }
        if xy.len() >= 2 {
            let last = xy[xy.len() - 1];
            point(im, last.0, last.1, ink);
        }
    } else {
        for p in xy.windows(2) {
            wide_line(im, p[0].0, p[0].1, p[1].0, p[1].1, ink, width);
        }
    }
}

// ---- ellipses, arcs and pies (Pillow's quarter/ellipse/clip-tree machinery) ----

#[derive(Clone, Copy, Default)]
struct Quarter {
    cx: i32,
    cy: i32,
    ex: i32,
    ey: i32,
    a2: i64,
    b2: i64,
    a2b2: i64,
    finished: bool,
}

impl Quarter {
    fn new(a: i32, b: i32) -> Quarter {
        if a < 0 || b < 0 {
            return Quarter {
                finished: true,
                ..Default::default()
            };
        }
        let a2 = a as i64 * a as i64;
        let b2 = b as i64 * b as i64;
        Quarter {
            cx: a,
            cy: b % 2,
            ex: a % 2,
            ey: b,
            a2,
            b2,
            a2b2: a2 * b2,
            finished: false,
        }
    }

    fn delta(&self, x: i64, y: i64) -> i64 {
        (self.a2 * y * y + self.b2 * x * x - self.a2b2).abs()
    }

    fn next(&mut self) -> Option<(i32, i32)> {
        if self.finished {
            return None;
        }
        let ret = (self.cx, self.cy);
        if self.cx == self.ex && self.cy == self.ey {
            self.finished = true;
        } else {
            let mut nx = self.cx;
            let mut ny = self.cy + 2;
            let mut nd = self.delta(nx as i64, ny as i64);
            if nx > 1 {
                let d = self.delta((self.cx - 2) as i64, (self.cy + 2) as i64);
                if nd > d {
                    nx = self.cx - 2;
                    ny = self.cy + 2;
                    nd = d;
                }
                let d = self.delta((self.cx - 2) as i64, self.cy as i64);
                if nd > d {
                    nx = self.cx - 2;
                    ny = self.cy;
                }
            }
            self.cx = nx;
            self.cy = ny;
        }
        Some(ret)
    }
}

struct EllipseState {
    st_o: Quarter,
    st_i: Quarter,
    py: i32,
    pl: i32,
    pr: i32,
    buf: Vec<(i32, i32, i32)>, // (x0, y, x1), popped from the end
    finished: bool,
    leftmost: i32,
}

impl EllipseState {
    fn new(a: i32, b: i32, w: i32) -> EllipseState {
        let mut s = EllipseState {
            st_o: Quarter::new(a, b),
            st_i: Quarter::default(),
            py: 0,
            pl: 0,
            pr: 0,
            buf: Vec::with_capacity(4),
            finished: false,
            leftmost: a % 2,
        };
        let first = if w < 1 { None } else { s.st_o.next() };
        match first {
            None => s.finished = true,
            Some((pr, py)) => {
                s.pr = pr;
                s.py = py;
                s.st_i = Quarter::new(a - 2 * (w - 1), b - 2 * (w - 1));
                s.pl = s.leftmost;
            }
        }
        s
    }

    fn next(&mut self) -> Option<(i32, i32, i32)> {
        if self.buf.is_empty() {
            if self.finished {
                return None;
            }
            let y = self.py;
            let mut l = self.pl;
            let r = self.pr;
            let mut cx = 0;
            let mut cy = 0;
            let mut got;
            loop {
                got = self.st_o.next();
                match got {
                    Some((x, yy)) => {
                        cx = x;
                        cy = yy;
                        if cy > y {
                            break;
                        }
                    }
                    None => break,
                }
            }
            if got.is_none() {
                self.finished = true;
            } else {
                self.pr = cx;
                self.py = cy;
            }
            loop {
                got = self.st_i.next();
                match got {
                    Some((x, yy)) => {
                        cx = x;
                        cy = yy;
                        if cy > y {
                            break;
                        }
                        l = cx;
                    }
                    None => break,
                }
            }
            self.pl = if got.is_none() { self.leftmost } else { cx };
            let _ = cy;
            if (l > 0 || l < r) && y > 0 {
                self.buf.push((if l == 0 { 2 } else { l }, y, r));
            }
            if y > 0 {
                self.buf.push((-r, y, -l));
            }
            if l > 0 || l < r {
                self.buf.push((if l == 0 { 2 } else { l }, -y, r));
            }
            self.buf.push((-r, -y, -l));
        }
        self.buf.pop()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ClipType {
    And,
    Or,
    Clip,
}

#[derive(Clone)]
struct ClipNode {
    kind: ClipType,
    a: f64,
    b: f64,
    c: f64,
    l: Option<Box<ClipNode>>,
    r: Option<Box<ClipNode>>,
}

impl ClipNode {
    fn clip(a: f64, b: f64, c: f64) -> ClipNode {
        ClipNode {
            kind: ClipType::Clip,
            a,
            b,
            c,
            l: None,
            r: None,
        }
    }

    fn join(kind: ClipType, l: ClipNode, r: ClipNode) -> ClipNode {
        ClipNode {
            kind,
            a: 0.0,
            b: 0.0,
            c: 0.0,
            l: Some(Box::new(l)),
            r: Some(Box::new(r)),
        }
    }

    fn transpose(&mut self) {
        if self.kind == ClipType::Clip {
            std::mem::swap(&mut self.a, &mut self.b);
        }
        if let Some(l) = self.l.as_mut() {
            l.transpose();
        }
        if let Some(r) = self.r.as_mut() {
            r.transpose();
        }
    }
}

/// Events (x, type): 1 opens a segment, -1 closes it (clip_tree_do_clip).
fn do_clip(root: Option<&ClipNode>, x0: i32, y: i32, x1: i32) -> Vec<(i32, i8)> {
    let Some(root) = root else {
        return vec![(x0, 1), (x1, -1)];
    };
    match root.kind {
        ClipType::Clip => {
            let eps = 1e-9;
            let (a, b, c) = (root.a, root.b, root.c);
            let (mut x0, mut x1) = (x0, x1);
            if a.abs() < eps {
                if b * y as f64 + c < -eps {
                    x0 = 1;
                    x1 = 0;
                }
            } else {
                let ix = -(b * y as f64 + c) / a;
                if a * x0 as f64 + b * y as f64 + c < eps {
                    x0 = (x0 as f64).max(ix).round() as i32;
                }
                if a * x1 as f64 + b * y as f64 + c < eps {
                    x1 = (x1 as f64).min(ix).round() as i32;
                }
            }
            if x0 <= x1 {
                vec![(x0, 1), (x1, -1)]
            } else {
                Vec::new()
            }
        }
        kind => {
            let l1 = do_clip(root.l.as_deref(), x0, y, x1);
            let l2 = do_clip(root.r.as_deref(), x0, y, x1);
            let (mut i, mut j) = (0, 0);
            let (mut k1, mut k2) = (0i32, 0i32);
            let mut out: Vec<(i32, i8)> = Vec::new();
            while i < l1.len() || j < l2.len() {
                let t;
                if j >= l2.len()
                    || (i < l1.len()
                        && (l1[i].0 < l2[j].0 || (l1[i].0 == l2[j].0 && l1[i].1 > l2[j].1)))
                {
                    t = l1[i];
                    k1 += t.1 as i32;
                    i += 1;
                } else {
                    t = l2[j];
                    k2 += t.1 as i32;
                    j += 1;
                }
                let tail = out.last().map(|e| e.1);
                let keep = if kind == ClipType::Or {
                    (t.1 == 1 && (tail.is_none() || tail == Some(-1)))
                        || (t.1 == -1 && k1 == 0 && k2 == 0)
                } else {
                    (t.1 == 1 && (tail.is_none() || tail == Some(-1)) && k1 > 0 && k2 > 0)
                        || (t.1 == -1 && tail == Some(1) && (k1 == 0 || k2 == 0))
                };
                if keep {
                    out.push(t);
                }
            }
            out
        }
    }
}

/// normalize_angles on float angles: 0 <= al < 360, al <= ar <= al + 360.
fn normalize_angles(al: f32, ar: f32) -> (f32, f32) {
    if ar - al >= 360.0 {
        return (0.0, 360.0);
    }
    // C promotes to double for fmod, but the differences are taken in float
    let al2 = {
        let v = (if al < 0.0 {
            360.0 - (-(al as f64) % 360.0)
        } else {
            al as f64
        } % 360.0) as f32;
        if v >= 360.0 { 0.0 } else { v }
    };
    let span = if ar < al2 {
        360.0 - ((al2 - ar) as f64 % 360.0)
    } else {
        (ar - al2) as f64
    };
    let ar2 = (al2 as f64 + span % 360.0) as f32;
    (al2, ar2)
}

const PI: f64 = std::f64::consts::PI;

fn arc_tree(a: i32, b: i32, al: f32, ar: f32) -> Option<ClipNode> {
    if a < b {
        let mut t = arc_tree(b, a, 90.0 - ar, 90.0 - al);
        if let Some(t) = t.as_mut() {
            t.transpose();
        }
        return t;
    }
    let (al, ar) = normalize_angles(al, ar);
    if ar == al + 360.0 {
        return None;
    }
    let (a, b) = (a as f64, b as f64);
    let (alf, arf) = (al as f64, ar as f64);
    let lc = ClipNode::clip(
        -a * (alf * PI / 180.0).sin(),
        b * (alf * PI / 180.0).cos(),
        (a * a - b * b) * (alf * PI / 90.0).sin() / 2.0,
    );
    let rc = ClipNode::clip(
        a * (arf * PI / 180.0).sin(),
        -b * (arf * PI / 180.0).cos(),
        (b * b - a * a) * (arf * PI / 90.0).sin() / 2.0,
    );
    if alf % 180.0 == 0.0 || arf % 180.0 == 0.0 {
        Some(ClipNode::join(
            if ar - al < 180.0 {
                ClipType::And
            } else {
                ClipType::Or
            },
            lc,
            rc,
        ))
    } else if ((al / 180.0) as i32 + (ar / 180.0) as i32) % 2 == 1 {
        let lb = if (al / 180.0) as i32 % 2 == 0 {
            1.0
        } else {
            -1.0
        };
        let rb = if (ar / 180.0) as i32 % 2 == 0 {
            1.0
        } else {
            -1.0
        };
        let l = ClipNode::join(ClipType::And, ClipNode::clip(0.0, lb, 0.0), lc);
        let r = ClipNode::join(ClipType::And, ClipNode::clip(0.0, rb, 0.0), rc);
        Some(ClipNode::join(ClipType::Or, l, r))
    } else {
        let kind = if ar - al < 180.0 {
            ClipType::And
        } else {
            ClipType::Or
        };
        let rb = if ar < 180.0 || ar > 540.0 { 1.0 } else { -1.0 };
        Some(ClipNode::join(
            kind,
            ClipNode::join(kind, lc, rc),
            ClipNode::clip(0.0, rb, 0.0),
        ))
    }
}

fn pie_tree(a: i32, b: i32, al: f32, ar: f32) -> ClipNode {
    let (af, bf) = (a as f64, b as f64);
    let (alf, arf) = (al as f64, ar as f64);
    let xl = af * (alf * PI / 180.0).cos();
    let xr = af * (arf * PI / 180.0).cos();
    let yl = bf * (alf * PI / 180.0).sin();
    let yr = bf * (arf * PI / 180.0).sin();
    let lc = ClipNode::clip(-yl, xl, 0.0);
    let rc = ClipNode::clip(yr, -xr, 0.0);
    let mut root = ClipNode::join(
        if ar - al < 180.0 {
            ClipType::And
        } else {
            ClipType::Or
        },
        lc,
        rc,
    );
    if ar - al < 90.0 {
        // one more half-plane to avoid spikes
        root = ClipNode::join(
            ClipType::And,
            root,
            ClipNode::clip((xl + xr) / 2.0, (yl + yr) / 2.0, 0.0),
        );
    }
    root
}

fn pie_side_tree(a: i32, b: i32, w: i32, al: f32) -> ClipNode {
    let xl = a as f64 * (al as f64 * PI / 180.0).cos();
    let yl = b as f64 * (al as f64 * PI / 180.0).sin();
    let a1 = -yl;
    let b1 = xl;
    let c1 = w as f64 * (a1 * a1 + b1 * b1).sqrt();
    let l = ClipNode::join(
        ClipType::And,
        ClipNode::clip(a1, b1, c1),
        ClipNode::clip(-a1, -b1, c1),
    );
    ClipNode::join(ClipType::And, l, ClipNode::clip(b1, -a1, 0.0))
}

#[allow(clippy::too_many_arguments)]
fn clip_ellipse(
    im: &mut Image,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    ink: &[u8],
    w: i32,
    root: Option<ClipNode>,
) {
    let a = x1 - x0;
    let b = y1 - y0;
    if a < 0 || b < 0 {
        return;
    }
    let mut st = EllipseState::new(a, b, w);
    while let Some((ex0, y, ex1)) = st.next() {
        let events = do_clip(root.as_ref(), ex0, y, ex1);
        for seg in events.chunks(2) {
            if seg.len() == 2 {
                hline(
                    im,
                    x0 + (seg[0].0 + a) / 2,
                    y0 + (y + b) / 2,
                    x0 + (seg[1].0 + a) / 2,
                    ink,
                );
            }
        }
    }
}

/// ImagingDrawEllipse (fill, or an outline `width` thick).
#[allow(clippy::too_many_arguments)]
pub fn ellipse(
    im: &mut Image,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    ink: &[u8],
    fill: bool,
    width: i32,
) {
    let a = x1 - x0;
    let b = y1 - y0;
    if a < 0 || b < 0 {
        return;
    }
    let width = if fill { a + b + 1 } else { width };
    let mut st = EllipseState::new(a, b, width);
    while let Some((ex0, y, ex1)) = st.next() {
        hline(
            im,
            x0 + (ex0 + a) / 2,
            y0 + (y + b) / 2,
            x0 + (ex1 + a) / 2,
            ink,
        );
    }
}

/// ImagingDrawArc.
#[allow(clippy::too_many_arguments)]
pub fn arc(
    im: &mut Image,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    start: f32,
    end: f32,
    ink: &[u8],
    width: i32,
) {
    if !start.is_finite() || !end.is_finite() {
        return;
    }
    let (start, end) = normalize_angles(start, end);
    if start + 360.0 == end {
        ellipse(im, x0, y0, x1, y1, ink, false, width);
        return;
    }
    if start == end {
        return;
    }
    let a = x1 - x0;
    let b = y1 - y0;
    if a < 0 || b < 0 {
        return;
    }
    clip_ellipse(im, x0, y0, x1, y1, ink, width, arc_tree(a, b, start, end));
}

/// ImagingDrawPieslice.
#[allow(clippy::too_many_arguments)]
pub fn pieslice(
    im: &mut Image,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    start: f32,
    end: f32,
    ink: &[u8],
    fill: bool,
    width: i32,
) {
    if !start.is_finite() || !end.is_finite() {
        return;
    }
    let (start, end) = normalize_angles(start, end);
    if start + 360.0 == end {
        ellipse(im, x0, y0, x1, y1, ink, fill, width);
        return;
    }
    if start == end {
        return;
    }
    let a = x1 - x0;
    let b = y1 - y0;
    if fill {
        clip_ellipse(
            im,
            x0,
            y0,
            x1,
            y1,
            ink,
            x1 + y1 - x0 - y0,
            Some(pie_tree(a, b, start, end)),
        );
    } else {
        clip_ellipse(
            im,
            x0,
            y0,
            x1,
            y1,
            ink,
            a + b + 1,
            Some(pie_side_tree(a, b, width, start)),
        );
        clip_ellipse(
            im,
            x0,
            y0,
            x1,
            y1,
            ink,
            a + b + 1,
            Some(pie_side_tree(a, b, width, end)),
        );
        clip_ellipse(
            im,
            x0,
            y0,
            x1,
            y1,
            ink,
            width,
            Some(pie_tree(a, b, start, end)),
        );
    }
}

/// Python round() on a float: halves to even.
fn pyround(v: f64) -> i32 {
    v.round_ties_even() as i32
}

/// ImageDraw.rounded_rectangle, fill only (all four corners).
pub fn rounded_rectangle(im: &mut Image, xy: (f64, f64, f64, f64), radius: f64, ink: &[u8]) {
    let (fx0, fy0, fx1, fy1) = xy;
    if fx1 < fx0 || fy1 < fy0 {
        return;
    }
    let mut d = (fx1 - fx0).min(fy1 - fy0).min(radius * 2.0);
    if d <= 0.0 {
        rectangle(
            im, fx0 as i32, fy0 as i32, fx1 as i32, fy1 as i32, ink, true, 0,
        );
        return;
    }
    let (x0, y0, x1, y1) = (pyround(fx0), pyround(fy0), pyround(fx1), pyround(fy1));
    let full_x = d >= (x1 - x0 - 1) as f64;
    if full_x {
        d = (x1 - x0) as f64;
    }
    let full_y = d >= (y1 - y0 - 1) as f64;
    if full_y {
        d = (y1 - y0) as f64;
    }
    if full_x && full_y {
        ellipse(
            im, fx0 as i32, fy0 as i32, fx1 as i32, fy1 as i32, ink, true, 1,
        );
        return;
    }
    let r = (d / 2.0).floor() as i32;
    let dd = d;
    let pie = |im: &mut Image, bx: (f64, f64, f64, f64), s: f32, e: f32| {
        pieslice(
            im,
            bx.0 as i32,
            bx.1 as i32,
            bx.2 as i32,
            bx.3 as i32,
            s,
            e,
            ink,
            true,
            1,
        );
    };
    let (x0f, y0f, x1f, y1f) = (x0 as f64, y0 as f64, x1 as f64, y1 as f64);
    if full_x {
        pie(im, (x0f, y0f, x0f + dd, y0f + dd), 180.0, 360.0);
        pie(im, (x0f, y1f - dd, x0f + dd, y1f), 0.0, 180.0);
    } else if full_y {
        pie(im, (x0f, y0f, x0f + dd, y0f + dd), 90.0, 270.0);
        pie(im, (x1f - dd, y0f, x1f, y0f + dd), 270.0, 90.0);
    } else {
        pie(im, (x0f, y0f, x0f + dd, y0f + dd), 180.0, 270.0);
        pie(im, (x1f - dd, y0f, x1f, y0f + dd), 270.0, 360.0);
        pie(im, (x1f - dd, y1f - dd, x1f, y1f), 0.0, 90.0);
        pie(im, (x0f, y1f - dd, x0f + dd, y1f), 90.0, 180.0);
    }
    if full_x {
        rectangle(im, x0, y0 + r + 1, x1, y1 - r - 1, ink, true, 0);
    } else if x1 - r > x0 + r + 1 {
        rectangle(im, x0 + r + 1, y0, x1 - r - 1, y1, ink, true, 0);
    }
    if !full_x && !full_y {
        rectangle(im, x0, y0 + r + 1, x0 + r, y1 - r - 1, ink, true, 0);
        rectangle(im, x1 - r, y0 + r + 1, x1, y1 - r - 1, ink, true, 0);
    }
}

/// ImageDraw.line on float points (truncated as Pillow's C layer does), with
/// joint="curve" pies at the joints of wide lines.
pub fn polyline(im: &mut Image, pts: &[(f64, f64)], ink: &[u8], width: i32, curve: bool) {
    if width <= 0 {
        return;
    }
    let ipts: Vec<(i32, i32)> = pts.iter().map(|&(x, y)| (x as i32, y as i32)).collect();
    lines(im, &ipts, ink, width);
    if !(curve && width > 4) {
        return;
    }
    for i in 1..pts.len().saturating_sub(1) {
        let point = pts[i];
        let ang = |s: (f64, f64), e: (f64, f64)| {
            (e.0 - s.0).atan2(s.1 - e.1).to_degrees().rem_euclid(360.0)
        };
        let angles = [ang(pts[i - 1], point), ang(point, pts[i + 1])];
        if angles[0] == angles[1] {
            continue;
        }
        let flipped = (angles[1] > angles[0] && angles[1] - 180.0 > angles[0])
            || (angles[1] < angles[0] && angles[1] + 180.0 > angles[0]);
        let w2 = width as f64 / 2.0;
        let c0 = (point.0 - w2 + 1.0, point.1 - w2 + 1.0);
        let c1 = (point.0 + w2 - 1.0, point.1 + w2 - 1.0);
        let (start, end) = if flipped {
            (angles[1] + 90.0, angles[0] + 90.0)
        } else {
            (angles[0] - 90.0, angles[1] - 90.0)
        };
        // ImageDraw.pieslice: fill only (outline None); the C layer truncates the box
        // and takes float angles
        pieslice(
            im,
            c0.0 as i32,
            c0.1 as i32,
            c1.0 as i32,
            c1.1 as i32,
            (start - 90.0) as f32,
            (end - 90.0) as f32,
            ink,
            true,
            1,
        );
        if width > 8 {
            let at = |c: (f64, f64), angle: f64| -> (f64, f64) {
                let angle = angle - 90.0;
                let distance = width as f64 / 2.0 - 1.0;
                let f = |p: f64, pd: f64| p + if pd > 0.0 { pd.floor() } else { pd.ceil() };
                (
                    f(c.0, distance * angle.to_radians().cos()),
                    f(c.1, distance * angle.to_radians().sin()),
                )
            };
            let gap = if flipped {
                [
                    at(point, angles[0] + 90.0),
                    point,
                    at(point, angles[1] + 90.0),
                ]
            } else {
                [
                    at(point, angles[0] - 90.0),
                    point,
                    at(point, angles[1] - 90.0),
                ]
            };
            polyline(im, &gap, ink, 3, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitives_clip_safely_against_negative_and_out_of_bounds_coordinates() {
        let ink = [255, 128, 64];
        for mut im in [Image::rgb(20, 20, [0, 0, 0]), Image::rgb(0, 0, [0, 0, 0])] {
            point(&mut im, -5, 5, &ink);
            point(&mut im, 5, 5, &ink);
            hline(&mut im, -10, 5, 30, &ink);
            line(&mut im, -5, -5, 25, 25, &ink);
            wide_line(&mut im, -4, 15, 24, 3, &ink, 5);
            rectangle(&mut im, -3, 2, 10, 12, &ink, true, 0);
            rectangle(&mut im, 2, 2, 18, 18, &ink, false, 2);
            polygon_fill(&mut im, &[(-2, 4), (10, -2), (18, 12), (4, 22)], &ink);
            ellipse(&mut im, -4, -4, 16, 16, &ink, true, 1);
            arc(&mut im, 2, 2, 18, 18, 0.0, 135.0, &ink, 2);
            pieslice(&mut im, 2, 2, 18, 18, 270.0, 90.0, &ink, true, 1);
            rounded_rectangle(&mut im, (1.0, 1.0, 18.0, 18.0), 0.0, &ink);
            rounded_rectangle(&mut im, (1.0, 1.0, 18.0, 18.0), -3.0, &ink);
            rounded_rectangle(&mut im, (1.0, 1.0, 18.0, 18.0), 50.0, &ink);
            polyline(
                &mut im,
                &[(-3.0, 2.0), (10.0, 15.0), (22.0, 4.0)],
                &ink,
                10,
                true,
            );
        }

        let mut im = Image::rgb(12, 12, [0, 0, 0]);
        rounded_rectangle(&mut im, (2.0, 2.0, 9.0, 9.0), -5.0, &ink);
        assert_eq!(&im.data[0..3], &[0, 0, 0]);
        assert_eq!(&im.data[im.idx(5, 5)..im.idx(5, 5) + 3], &ink);
    }

    #[test]
    fn normalize_angles_keeps_start_in_0_to_360_and_preserves_full_circle() {
        assert_eq!(normalize_angles(0.0, 360.0), (0.0, 360.0));
        let (a0, a1) = normalize_angles(-90.0, 90.0);
        assert!((0.0..360.0).contains(&a0));
        assert!(a1 >= a0 && a1 <= a0 + 360.0);
        let (tiny0, _) = normalize_angles(-1e-6, 45.0);
        assert!((0.0..360.0).contains(&tiny0));
        let (w0, w1) = normalize_angles(270.0, 90.0);
        assert_eq!((w0, w1), (270.0, 450.0));
        assert_eq!(normalize_angles(10.0, 400.0), (0.0, 360.0));
    }
}
