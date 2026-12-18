//! Placing the diagram, and the edge geometry that follows the placement.
//!
//! The flat layout is one layered (left-to-right) drawing of every node. The
//! grouped layout first lays out each subfactory on its own, then lays out the
//! subfactories and the remaining nodes as boxes, so subfactories never overlap.
//! Either can be changed afterwards with [`Layout::translate`].
//!
//! Plans are long chains, so a left-to-right drawing comes out much wider
//! than tall. Both layouts wrap their columns into rows, like lines of text,
//! choosing the number of rows that brings the drawing closest to the golden
//! ratio. Flows between rows run along lanes in the gaps between them.

use std::collections::HashSet;

use super::{Graph, NODE_WIDTH};

pub const ARROW_LENGTH: f64 = 9.0;
/// Space between a subfactory's border and its nodes.
pub const GROUP_PAD: f64 = 18.0;
/// Height of a subfactory's title area, above its nodes.
pub const GROUP_HEADER: f64 = 46.0;
const COLUMN_GAP: f64 = 170.0;
const ROW_GAP: f64 = 28.0;
/// Vertical space between subfactories.
const GROUP_GAP: f64 = 48.0;
const MARGIN: f64 = 40.0;
/// Width : height the wrapped drawing aims for.
const GOLDEN_RATIO: f64 = 1.618;
/// Most rows a drawing is wrapped into.
const MAX_ROWS: usize = 8;
/// Space above and below the lanes between two rows.
const LANE_PAD: f64 = 30.0;
/// Distance between neighbouring lanes.
const LANE_GAP: f64 = 8.0;
/// Extra room on the left of a wrapped drawing, for flows that skip rows.
const WRAP_CHANNEL: f64 = 50.0;
/// Corner radius of flows routed between rows.
const CORNER: f64 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    /// Overlap with some tolerance for rounding.
    pub fn overlaps(&self, other: &Rect) -> bool {
        const E: f64 = 0.01;
        self.x + E < other.right()
            && other.x + E < self.right()
            && self.y + E < other.bottom()
            && other.y + E < self.bottom()
    }

    pub fn contains(&self, other: &Rect) -> bool {
        const E: f64 = 0.01;
        other.x + E >= self.x
            && other.y + E >= self.y
            && other.right() <= self.right() + E
            && other.bottom() <= self.bottom() + E
    }
}

/// Free vertical strips between columns, where edge labels can go.
#[derive(Debug, Clone, Copy)]
struct Channel {
    x: f64,
    /// Only for edges inside this subfactory (`None`: edges between them).
    group: Option<usize>,
    /// The row the strip is in.
    row: usize,
}

/// Node positions (top-left corners) and edge attachment points.
#[derive(Debug, Clone)]
pub struct Layout {
    pub grouped: bool,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Vertical offset of each edge's attachment point from the top of its nodes.
    pub from_port: Vec<f64>,
    pub to_port: Vec<f64>,
    /// Nodes the user has moved; their edges are drawn as plain curves.
    moved: Vec<bool>,
    channels: Vec<Channel>,
    /// The row each node was placed in.
    row: Vec<usize>,
    /// Top and bottom of the gap below each row but the last.
    gaps: Vec<(f64, f64)>,
    /// For flows between rows: the lane (y) they leave along, and the one
    /// they arrive along (the same one between neighbouring rows).
    lanes: Vec<(f64, f64)>,
    /// The x of the vertical channel on the left, for flows that skip rows.
    channel_x: f64,
}

impl Layout {
    pub fn node_rect(&self, g: &Graph, i: usize) -> Rect {
        let n = &g.nodes[i];
        Rect {
            x: self.x[i],
            y: self.y[i],
            w: n.width,
            h: n.height,
        }
    }

    /// The box drawn around a subfactory: its members plus padding and a title area.
    /// `None` in the flat layout.
    pub fn group_rect(&self, g: &Graph, group: usize) -> Option<Rect> {
        if !self.grouped {
            return None;
        }
        let mut members = g.groups[group].members.iter().map(|&i| self.node_rect(g, i));
        let first = members.next()?;
        let (x0, y0, x1, y1) = members.fold(
            (first.x, first.y, first.right(), first.bottom()),
            |(a, b, c, d), r| (a.min(r.x), b.min(r.y), c.max(r.right()), d.max(r.bottom())),
        );
        Some(Rect {
            x: x0 - GROUP_PAD,
            y: y0 - GROUP_PAD - GROUP_HEADER,
            w: x1 - x0 + 2.0 * GROUP_PAD,
            h: y1 - y0 + 2.0 * GROUP_PAD + GROUP_HEADER,
        })
    }

    /// The size of the drawing, including a margin on the right and bottom.
    pub fn size(&self, g: &Graph) -> (f64, f64) {
        let mut w: f64 = 0.0;
        let mut h: f64 = 0.0;
        for i in 0..g.nodes.len() {
            let r = self.node_rect(g, i);
            w = w.max(r.right());
            h = h.max(r.bottom());
        }
        for gi in 0..g.groups.len() {
            if let Some(r) = self.group_rect(g, gi) {
                w = w.max(r.right());
                h = h.max(r.bottom());
            }
        }
        (w + MARGIN, h + MARGIN)
    }

    /// Moves nodes by (`dx`, `dy`), keeping them (and their subfactory's box)
    /// on the canvas. Returns the distance actually moved.
    pub fn translate(&mut self, g: &Graph, nodes: &[usize], dx: f64, dy: f64) -> (f64, f64) {
        if nodes.is_empty() {
            return (0.0, 0.0);
        }
        let (left, top) = if self.grouped {
            (GROUP_PAD, GROUP_PAD + GROUP_HEADER)
        } else {
            (MARGIN / 2.0, MARGIN / 2.0)
        };
        let min_x = nodes.iter().map(|&i| self.x[i]).fold(f64::INFINITY, f64::min);
        let min_y = nodes.iter().map(|&i| self.y[i]).fold(f64::INFINITY, f64::min);
        let dx = dx.max(left - min_x);
        let dy = dy.max(top - min_y);
        for &i in nodes {
            self.x[i] += dx;
            self.y[i] += dy;
            self.moved[i] = true;
        }
        self.assign_ports(g);
        (dx, dy)
    }

    pub fn start(&self, g: &Graph, e: usize) -> (f64, f64) {
        let edge = &g.edges[e];
        (
            self.x[edge.from] + g.nodes[edge.from].width,
            self.y[edge.from] + self.from_port[e],
        )
    }

    pub fn end(&self, g: &Graph, e: usize) -> (f64, f64) {
        let edge = &g.edges[e];
        (self.x[edge.to], self.y[edge.to] + self.to_port[e])
    }

    /// The edge as a cubic Bézier: start, control 1, control 2, end (the end
    /// stops short of the target node to leave room for the arrowhead).
    pub fn curve(&self, g: &Graph, e: usize) -> [(f64, f64); 4] {
        let (x1, y1) = self.start(g, e);
        let (x2, y2) = self.end(g, e);
        let x2 = x2 - ARROW_LENGTH;
        let reach = ((x2 - x1).abs() * 0.45).max(60.0);
        [(x1, y1), (x1 + reach, y1), (x2 - reach, y2), (x2, y2)]
    }

    /// Where to centre the edge's label: in the column gap nearest the middle
    /// of the edge, so labels on long edges do not sit on top of nodes.
    pub fn label_position(&self, g: &Graph, e: usize) -> (f64, f64) {
        let edge = &g.edges[e];
        if self.wrapped(g, e) {
            // On the drop from the source to its lane, in the gap after the source.
            let (x1, y1) = self.start(g, e);
            let lane = self.lanes[e].0;
            return (x1 + COLUMN_GAP / 2.0, y1 + (lane - y1) * 0.3);
        }
        let c = self.curve(g, e);
        let (x1, x2) = (c[0].0, c[3].0);
        if self.moved[edge.from] || self.moved[edge.to] || x2 <= x1 {
            return bezier(&c, 0.5);
        }
        let group = match (g.nodes[edge.from].group, g.nodes[edge.to].group) {
            (Some(a), Some(b)) if a == b && self.grouped => Some(a),
            _ => None,
        };
        let best = if self.grouped && group.is_none() {
            // Between subfactories: just past the box the edge leaves, which
            // the compact placement keeps clear.
            let from = match g.nodes[edge.from].group {
                Some(gi) => self.group_rect(g, gi),
                None => Some(self.node_rect(g, edge.from)),
            };
            from.map(|r| r.right() + COLUMN_GAP / 2.0)
                .filter(|&x| x > x1 && x < x2)
        } else {
            let mid = (x1 + x2) / 2.0;
            self.channels
                .iter()
                .filter(|ch| ch.group == group && ch.row == self.row[edge.from] && ch.x > x1 && ch.x < x2)
                .map(|ch| ch.x)
                .min_by(|a, b| (a - mid).abs().total_cmp(&(b - mid).abs()))
        };
        let Some(x) = best else {
            return bezier(&c, 0.5);
        };
        // x(t) increases along the curve; find t by bisection.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let t = (lo + hi) / 2.0;
            if bezier(&c, t).0 < x { lo = t } else { hi = t }
        }
        bezier(&c, (lo + hi) / 2.0)
    }

    /// Whether the edge runs between rows along lanes.
    fn wrapped(&self, g: &Graph, e: usize) -> bool {
        let edge = &g.edges[e];
        self.row[edge.from] != self.row[edge.to] && !self.moved[edge.from] && !self.moved[edge.to]
    }

    /// The edge as a chain of cubic Béziers, each (start, control 1, control 2,
    /// end). Within a row it is one [`curve`](Self::curve); between rows it
    /// drops from the source to a lane in the gap below (or above), runs along
    /// it (and down the left channel if it skips rows) and rises into the target.
    pub fn path(&self, g: &Graph, e: usize) -> Vec<[(f64, f64); 4]> {
        if !self.wrapped(g, e) {
            return vec![self.curve(g, e)];
        }
        let edge = &g.edges[e];
        let (x1, y1) = self.start(g, e);
        let (x2, y2) = self.end(g, e);
        let x2 = x2 - ARROW_LENGTH;
        let (out_lane, in_lane) = self.lanes[e];
        let cx = self.channel_x;
        let xa = x1 + COLUMN_GAP / 2.0;
        let xb = (x2 - COLUMN_GAP / 2.0).max((cx + x2) / 2.0);
        let (from_row, to_row) = (self.row[edge.from], self.row[edge.to]);
        let points: Vec<(f64, f64)> = if to_row == from_row + 1 {
            vec![
                (x1, y1),
                (xa, y1),
                (xa, out_lane),
                (xb, out_lane),
                (xb, y2),
                (x2, y2),
            ]
        } else {
            vec![
                (x1, y1),
                (xa, y1),
                (xa, out_lane),
                (cx, out_lane),
                (cx, in_lane),
                (xb, in_lane),
                (xb, y2),
                (x2, y2),
            ]
        };
        rounded(&points, CORNER)
    }

    /// Picks a lane in the gaps for every flow between rows.
    fn assign_lanes(&mut self, g: &Graph) {
        self.lanes = vec![(0.0, 0.0); g.edges.len()];
        let mut users: Vec<Vec<(usize, bool)>> = vec![Vec::new(); self.gaps.len()];
        for (e, edge) in g.edges.iter().enumerate() {
            let (a, b) = (self.row[edge.from], self.row[edge.to]);
            for (gap, outgoing) in gaps_used(a, b) {
                users[gap].push((e, outgoing));
            }
        }
        for (gap, list) in users.iter_mut().enumerate() {
            // Lanes nearer the top for flows heading further left, so fewer cross.
            list.sort_by(|a, b| self.x[g.edges[a.0].to].total_cmp(&self.x[g.edges[b.0].to]));
            for (i, &(e, outgoing)) in list.iter().enumerate() {
                let y = self.gaps[gap].0 + LANE_PAD + i as f64 * LANE_GAP;
                if outgoing {
                    self.lanes[e].0 = y;
                } else {
                    self.lanes[e].1 = y;
                }
            }
        }
        for (e, edge) in g.edges.iter().enumerate() {
            if self.row[edge.to] == self.row[edge.from] + 1 {
                self.lanes[e].1 = self.lanes[e].0;
            }
        }
    }

    /// Spreads each node's edges along its side, ordered by where they lead.
    pub fn assign_ports(&mut self, g: &Graph) {
        let n = g.nodes.len();
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut inc: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, e) in g.edges.iter().enumerate() {
            out[e.from].push(i);
            inc[e.to].push(i);
        }
        let centre: Vec<f64> = (0..n).map(|v| self.y[v] + g.nodes[v].height / 2.0).collect();
        self.from_port.resize(g.edges.len(), 0.0);
        self.to_port.resize(g.edges.len(), 0.0);
        for v in 0..n {
            let h = g.nodes[v].height;
            let spread = |count: usize, i: usize| {
                if count <= 1 {
                    h / 2.0
                } else {
                    h * (0.2 + 0.6 * i as f64 / (count - 1) as f64)
                }
            };
            let list = &mut out[v];
            list.sort_by(|&a, &b| centre[g.edges[a].to].total_cmp(&centre[g.edges[b].to]));
            for (i, &e) in list.iter().enumerate() {
                self.from_port[e] = spread(list.len(), i);
            }
            let list = &mut inc[v];
            list.sort_by(|&a, &b| centre[g.edges[a].from].total_cmp(&centre[g.edges[b].from]));
            for (i, &e) in list.iter().enumerate() {
                self.to_port[e] = spread(list.len(), i);
            }
        }
    }
}

/// The gaps a flow from row `a` to row `b` uses, and whether it leaves (rather
/// than arrives) along each: the gap after the source's row (before it, for a
/// flow going up) and the gap before the target's row.
fn gaps_used(a: usize, b: usize) -> Vec<(usize, bool)> {
    if a == b {
        Vec::new()
    } else if b == a + 1 {
        vec![(a, true)]
    } else if b > a {
        vec![(a, true), (b - 1, false)]
    } else {
        vec![(a - 1, true), (b, false)]
    }
}

/// A polyline with rounded corners, as cubic Béziers.
fn rounded(points: &[(f64, f64)], radius: f64) -> Vec<[(f64, f64); 4]> {
    let line = |a: (f64, f64), b: (f64, f64)| {
        let at = |t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        [a, at(1.0 / 3.0), at(2.0 / 3.0), b]
    };
    let towards = |from: (f64, f64), to: (f64, f64), r: f64| {
        let d = (to.0 - from.0).hypot(to.1 - from.1);
        if d <= f64::EPSILON {
            from
        } else {
            (from.0 + (to.0 - from.0) * r / d, from.1 + (to.1 - from.1) * r / d)
        }
    };
    let mut out = Vec::new();
    let mut at = points[0];
    for w in points.windows(3) {
        let (prev, corner, next) = (w[0], w[1], w[2]);
        let r = radius
            .min((corner.0 - prev.0).hypot(corner.1 - prev.1) / 2.0)
            .min((next.0 - corner.0).hypot(next.1 - corner.1) / 2.0);
        let a = towards(corner, prev, r);
        let b = towards(corner, next, r);
        out.push(line(at, a));
        out.push([a, corner, corner, b]);
        at = b;
    }
    out.push(line(at, points[points.len() - 1]));
    out
}

fn bezier(c: &[(f64, f64); 4], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    (
        w.iter().zip(c).map(|(w, p)| w * p.0).sum(),
        w.iter().zip(c).map(|(w, p)| w * p.1).sum(),
    )
}

pub(super) fn compute(g: &Graph, grouped: bool) -> Layout {
    let n = g.nodes.len();
    let mut lay = Layout {
        grouped,
        x: vec![0.0; n],
        y: vec![0.0; n],
        from_port: vec![0.0; g.edges.len()],
        to_port: vec![0.0; g.edges.len()],
        moved: vec![false; n],
        channels: Vec::new(),
        row: vec![0; n],
        gaps: Vec::new(),
        lanes: vec![(0.0, 0.0); g.edges.len()],
        channel_x: MARGIN + WRAP_CHANNEL * 0.4,
    };
    if n == 0 {
        return lay;
    }
    let width: Vec<f64> = g.nodes.iter().map(|n| n.width).collect();
    let height: Vec<f64> = g.nodes.iter().map(|n| n.height).collect();
    let first: Vec<bool> = g.nodes.iter().map(|n| n.kind.is_source()).collect();

    if !grouped || g.groups.is_empty() {
        let pairs: Vec<(usize, usize)> = g.edges.iter().map(|e| (e.from, e.to)).collect();
        let p = layered(&width, &height, &pairs, &first, ROW_GAP, false);
        let w = wrap(&p.x, &p.y, &width, &height, &p.layer, &pairs);
        for v in 0..n {
            let (dx, dy) = w.shift[w.row[v]];
            lay.x[v] = MARGIN + p.x[v] + dx;
            lay.y[v] = MARGIN + p.y[v] + dy;
        }
        for &x in &p.gaps {
            // A column gap belongs to the row whose columns are on both sides.
            if let Some(r) = w.span.iter().position(|&(a, b)| a < x && x < b) {
                lay.channels.push(Channel {
                    x: MARGIN + x + w.shift[r].0,
                    group: None,
                    row: r,
                });
            }
        }
        lay.row = w.row;
        lay.gaps = w.gaps.iter().map(|&(a, b)| (MARGIN + a, MARGIN + b)).collect();
        lay.assign_lanes(g);
        lay.assign_ports(g);
        return lay;
    }

    // Each subfactory on its own.
    let mut local: Vec<Placed> = Vec::with_capacity(g.groups.len());
    for group in &g.groups {
        let index = |v: usize| group.members.iter().position(|&m| m == v);
        let pairs: Vec<(usize, usize)> = g
            .edges
            .iter()
            .filter_map(|e| Some((index(e.from)?, index(e.to)?)))
            .collect();
        let pick = |list: &[f64]| group.members.iter().map(|&m| list[m]).collect::<Vec<_>>();
        let f: Vec<bool> = group.members.iter().map(|&m| first[m]).collect();
        local.push(layered(&pick(&width), &pick(&height), &pairs, &f, ROW_GAP, false));
    }

    // Subfactories and the remaining nodes, as boxes.
    let groups = g.groups.len();
    let mut meta_of = vec![0usize; n];
    let mut loose = Vec::new();
    for v in 0..n {
        meta_of[v] = match g.nodes[v].group {
            Some(gi) => gi,
            None => {
                loose.push(v);
                groups + loose.len() - 1
            }
        };
    }
    let mut meta_w = Vec::new();
    let mut meta_h = Vec::new();
    let mut meta_first = Vec::new();
    for (gi, p) in local.iter().enumerate() {
        meta_w.push(p.width.max(NODE_WIDTH) + 2.0 * GROUP_PAD);
        meta_h.push(p.height + 2.0 * GROUP_PAD + GROUP_HEADER);
        meta_first.push(g.groups[gi].members.iter().any(|&m| first[m]));
    }
    for &v in &loose {
        meta_w.push(width[v]);
        meta_h.push(height[v]);
        meta_first.push(first[v]);
    }
    let pairs: Vec<(usize, usize)> = g
        .edges
        .iter()
        .map(|e| (meta_of[e.from], meta_of[e.to]))
        .filter(|(a, b)| a != b)
        .collect();
    let mut meta = layered(&meta_w, &meta_h, &pairs, &meta_first, GROUP_GAP, true);
    let all_pairs: Vec<(usize, usize)> = g.edges.iter().map(|e| (meta_of[e.from], meta_of[e.to])).collect();
    let w = wrap(&meta.x, &meta.y, &meta_w, &meta_h, &meta.layer, &all_pairs);
    for b in 0..meta_w.len() {
        let (dx, dy) = w.shift[w.row[b]];
        meta.x[b] += dx;
        meta.y[b] += dy;
    }
    lay.row = (0..n).map(|v| w.row[meta_of[v]]).collect();
    lay.gaps = w.gaps.iter().map(|&(a, b)| (MARGIN + a, MARGIN + b)).collect();

    for (gi, p) in local.iter().enumerate() {
        let ox = MARGIN + meta.x[gi] + GROUP_PAD;
        let oy = MARGIN + meta.y[gi] + GROUP_PAD + GROUP_HEADER;
        for (k, &m) in g.groups[gi].members.iter().enumerate() {
            lay.x[m] = ox + p.x[k];
            lay.y[m] = oy + p.y[k];
        }
        lay.channels.extend(p.gaps.iter().map(|&x| Channel {
            x: ox + x,
            group: Some(gi),
            row: w.row[gi],
        }));
    }
    for (k, &v) in loose.iter().enumerate() {
        lay.x[v] = MARGIN + meta.x[groups + k];
        lay.y[v] = MARGIN + meta.y[groups + k];
    }
    lay.assign_lanes(g);
    lay.assign_ports(g);
    lay
}

/// How [`wrap`] splits a drawing into rows.
struct Wrap {
    /// The row of each box.
    row: Vec<usize>,
    /// How far each row moves (dx, dy).
    shift: Vec<(f64, f64)>,
    /// Each row's horizontal extent before moving.
    span: Vec<(f64, f64)>,
    /// Top and bottom of the gap below each row but the last, after moving.
    gaps: Vec<(f64, f64)>,
}

/// Splits a left-to-right drawing's columns into rows, stacked top to bottom,
/// choosing the number of rows that brings its shape closest to the golden
/// ratio. `pairs` are the flows between boxes, which need lanes between rows.
fn wrap(x: &[f64], y: &[f64], w: &[f64], h: &[f64], layer: &[usize], pairs: &[(usize, usize)]) -> Wrap {
    let n = x.len();
    let mut layers: Vec<usize> = layer.to_vec();
    layers.sort_unstable();
    layers.dedup();
    let column: Vec<usize> = layer
        .iter()
        .map(|l| layers.binary_search(l).unwrap_or(0))
        .collect();
    let columns = layers.len();

    // Splits the columns at `starts` (the first column of each row) and measures.
    let measure = |starts: &[usize]| {
        let rows = starts.len();
        let row: Vec<usize> = column
            .iter()
            .map(|&c| starts.iter().rposition(|&s| s <= c).unwrap_or(0))
            .collect();
        let mut bounds = vec![(f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY); rows];
        for v in 0..n {
            let b = &mut bounds[row[v]];
            *b = (
                b.0.min(x[v]),
                b.1.max(x[v] + w[v]),
                b.2.min(y[v]),
                b.3.max(y[v] + h[v]),
            );
        }
        let mut lanes = vec![0usize; rows.saturating_sub(1)];
        for &(a, b) in pairs {
            for (gap, _) in gaps_used(row[a], row[b]) {
                lanes[gap] += 1;
            }
        }
        let channel = if rows > 1 { WRAP_CHANNEL } else { 0.0 };
        let mut shift = Vec::with_capacity(rows);
        let mut gaps = Vec::with_capacity(rows);
        let mut top = 0.0;
        let mut width: f64 = 0.0;
        for (r, b) in bounds.iter().enumerate() {
            shift.push((channel - b.0, top - b.2));
            width = width.max(channel + b.1 - b.0);
            top += b.3 - b.2;
            if r + 1 < rows {
                let gap = 2.0 * LANE_PAD + lanes[r].saturating_sub(1) as f64 * LANE_GAP;
                gaps.push((top, top + gap));
                top += gap;
            }
        }
        let span = bounds.iter().map(|b| (b.0, b.1)).collect();
        (
            width / top.max(1.0),
            Wrap {
                row,
                shift,
                span,
                gaps,
            },
        )
    };

    // Column extents, for balancing row widths.
    let mut extent = vec![(f64::INFINITY, f64::NEG_INFINITY); columns];
    for v in 0..n {
        let e = &mut extent[column[v]];
        *e = (e.0.min(x[v]), e.1.max(x[v] + w[v]));
    }
    let row_width = |i: usize, j: usize| {
        let (a, b) = extent[i..=j]
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |acc, e| {
                (acc.0.min(e.0), acc.1.max(e.1))
            });
        b - a
    };

    let mut best: Option<(f64, Wrap)> = None;
    for rows in 1..=columns.clamp(1, MAX_ROWS) {
        // Cut the columns into `rows` runs, keeping the widest run as narrow as
        // possible: cost[k][j] is that width for columns 0..=j in k+1 runs.
        let mut cost = vec![vec![f64::INFINITY; columns]; rows];
        let mut cut = vec![vec![0usize; columns]; rows];
        for (j, c) in cost[0].iter_mut().enumerate() {
            *c = row_width(0, j);
        }
        for k in 1..rows {
            for j in k..columns {
                for i in k..=j {
                    let c = cost[k - 1][i - 1].max(row_width(i, j));
                    if c < cost[k][j] {
                        cost[k][j] = c;
                        cut[k][j] = i;
                    }
                }
            }
        }
        let mut starts = vec![0usize; rows];
        let mut j = columns - 1;
        for k in (1..rows).rev() {
            starts[k] = cut[k][j];
            j = cut[k][j] - 1;
        }
        let (ratio, wrapped) = measure(&starts);
        let score = (ratio / GOLDEN_RATIO).ln().abs();
        if best.as_ref().is_none_or(|(s, _)| score < *s) {
            best = Some((score, wrapped));
        }
    }
    best.map(|(_, w)| w).unwrap_or_else(|| measure(&[0]).1)
}

/// Boxes placed by [`layered`], relative to (0, 0).
struct Placed {
    x: Vec<f64>,
    y: Vec<f64>,
    width: f64,
    height: f64,
    /// Centres of the gaps between columns.
    gaps: Vec<f64>,
    /// The column of each box.
    layer: Vec<usize>,
}

/// Columns for a directed graph: each node one column right of its furthest
/// predecessor, ignoring the edges that close cycles. Sources (nodes with no
/// predecessor) move up to just left of their first successor.
///
/// Returns each node's column and the set of edges treated as going backwards.
pub(super) fn rank(succ: &[Vec<usize>], first: &[bool]) -> (Vec<usize>, HashSet<(usize, usize)>) {
    let n = succ.len();
    let back = back_edges(succ, first);
    let forward = |u: usize, v: usize| !back.contains(&(u, v));

    let mut indeg = vec![0usize; n];
    for (u, next) in succ.iter().enumerate() {
        for &v in next {
            if forward(u, v) {
                indeg[v] += 1;
            }
        }
    }
    let mut layer = vec![0usize; n];
    let mut queue: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    while let Some(u) = queue.pop() {
        for &v in &succ[u] {
            if forward(u, v) {
                layer[v] = layer[v].max(layer[u] + 1);
                indeg[v] -= 1;
                if indeg[v] == 0 {
                    queue.push(v);
                }
            }
        }
    }
    let mut has_pred = vec![false; n];
    for (u, next) in succ.iter().enumerate() {
        for &v in next {
            if forward(u, v) {
                has_pred[v] = true;
            }
        }
    }
    for u in 0..n {
        if !has_pred[u]
            && let Some(min) = succ[u]
                .iter()
                .filter(|&&v| forward(u, v))
                .map(|&v| layer[v])
                .min()
        {
            layer[u] = min.saturating_sub(1);
        }
    }
    (layer, back)
}

/// Unique successor lists from (from, to) pairs, without self-loops.
pub(super) fn successors(n: usize, pairs: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(u, v) in pairs {
        if u != v && !succ[u].contains(&v) {
            succ[u].push(v);
        }
    }
    succ
}

/// A left-to-right layered drawing of boxes of the given sizes.
fn layered(
    width: &[f64],
    height: &[f64],
    pairs: &[(usize, usize)],
    first: &[bool],
    row_gap: f64,
    compact: bool,
) -> Placed {
    let n = width.len();
    if n == 0 {
        return Placed {
            x: Vec::new(),
            y: Vec::new(),
            width: 0.0,
            height: 0.0,
            gaps: Vec::new(),
            layer: Vec::new(),
        };
    }
    let succ = successors(n, pairs);
    let (layer, _) = rank(&succ, first);
    let layers = layer.iter().max().copied().unwrap_or(0) + 1;

    // Neighbours in both directions, for ordering and placement.
    let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); n];
    for u in 0..n {
        for &v in &succ[u] {
            neighbours[u].push(v);
            neighbours[v].push(u);
        }
    }

    // Order within layers: start from a depth-first order, then barycentre sweeps.
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); layers];
    let mut seen = vec![false; n];
    let mut roots: Vec<usize> = (0..n).collect();
    roots.sort_by_key(|&v| (layer[v], !first[v]));
    for root in roots {
        let mut stack = vec![root];
        while let Some(u) = stack.pop() {
            if !seen[u] {
                seen[u] = true;
                rows[layer[u]].push(u);
                stack.extend(succ[u].iter().rev().copied());
            }
        }
    }
    let mut rank = vec![0.0f64; n];
    for row in &rows {
        for (i, &v) in row.iter().enumerate() {
            rank[v] = (i as f64 + 0.5) / row.len() as f64;
        }
    }
    for sweep in 0..12 {
        let left_to_right = sweep % 2 == 0;
        let range: Vec<usize> = if left_to_right {
            (1..layers).collect()
        } else {
            (0..layers.saturating_sub(1)).rev().collect()
        };
        for l in range {
            let mut keyed: Vec<(f64, usize)> = rows[l]
                .iter()
                .map(|&v| {
                    let side: Vec<f64> = neighbours[v]
                        .iter()
                        .filter(|&&u| if left_to_right { layer[u] < l } else { layer[u] > l })
                        .map(|&u| rank[u])
                        .collect();
                    let key = if side.is_empty() {
                        rank[v]
                    } else {
                        side.iter().sum::<f64>() / side.len() as f64
                    };
                    (key, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            rows[l] = keyed.into_iter().map(|(_, v)| v).collect();
            for (i, &v) in rows[l].iter().enumerate() {
                rank[v] = (i as f64 + 0.5) / rows[l].len() as f64;
            }
        }
    }

    // Vertical placement: pull each node toward its neighbours, keep order, no overlap.
    let mut y = vec![0.0f64; n];
    for row in &rows {
        let mut top = 0.0;
        for &v in row {
            y[v] = top;
            top += height[v] + row_gap;
        }
    }
    for pass in 0..16 {
        let range: Vec<usize> = if pass % 2 == 0 {
            (0..layers).collect()
        } else {
            (0..layers).rev().collect()
        };
        for l in range {
            let row = &rows[l];
            if row.is_empty() {
                continue;
            }
            let desired: Vec<f64> = row
                .iter()
                .map(|&v| {
                    let centres: Vec<f64> = neighbours[v].iter().map(|&u| y[u] + height[u] / 2.0).collect();
                    if centres.is_empty() {
                        y[v]
                    } else {
                        centres.iter().sum::<f64>() / centres.len() as f64 - height[v] / 2.0
                    }
                })
                .collect();
            place_row(row, &desired, height, row_gap, &mut y);
        }
    }
    let min_y = y.iter().copied().fold(f64::INFINITY, f64::min);
    for v in &mut y {
        *v -= min_y;
    }

    // Columns as wide as their widest box.
    let mut col_w = vec![0.0f64; layers];
    for v in 0..n {
        col_w[layer[v]] = col_w[layer[v]].max(width[v]);
    }
    let mut col_x = vec![0.0f64; layers];
    for l in 1..layers {
        col_x[l] = col_x[l - 1] + col_w[l - 1] + COLUMN_GAP;
    }
    let x: Vec<f64> = if compact {
        // Each box as far left as the boxes before it in its own band allow,
        // instead of in a column as wide as the widest box.
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&v| layer[v]);
        let mut x = vec![0.0f64; n];
        for (k, &v) in order.iter().enumerate() {
            for &u in &order[..k] {
                let band = y[u] < y[v] + height[v] + row_gap && y[v] < y[u] + height[u] + row_gap;
                if layer[u] < layer[v] && (band || succ[u].contains(&v)) {
                    x[v] = x[v].max(x[u] + width[u] + COLUMN_GAP);
                }
            }
        }
        x
    } else {
        (0..n).map(|v| col_x[layer[v]]).collect()
    };
    Placed {
        width: (0..n).map(|v| x[v] + width[v]).fold(0.0, f64::max),
        height: (0..n).map(|v| y[v] + height[v]).fold(0.0, f64::max),
        gaps: (0..layers - 1)
            .map(|l| col_x[l] + col_w[l] + COLUMN_GAP / 2.0)
            .collect(),
        x,
        y,
        layer,
    }
}

/// Places a row's nodes as close to `desired` as their order and spacing allow.
fn place_row(row: &[usize], desired: &[f64], height: &[f64], gap: f64, y: &mut [f64]) {
    // Pack into blocks of touching nodes, each block centred on its members' wishes
    // (a simple form of isotonic regression).
    struct Block {
        start: usize,
        end: usize,
        top: f64,
        span: f64,
        offset_sum: f64,
    }
    let mut blocks: Vec<Block> = Vec::new();
    for (i, &v) in row.iter().enumerate() {
        let mut block = Block {
            start: i,
            end: i + 1,
            top: desired[i],
            span: height[v] + gap,
            offset_sum: desired[i],
        };
        while let Some(prev) = blocks.last() {
            if prev.top + prev.span <= block.top {
                break;
            }
            let prev = blocks.pop().expect("checked");
            // Each member wants top = desired - its offset within the block.
            let offset_sum =
                prev.offset_sum + block.offset_sum - prev.span * (block.end - block.start) as f64;
            let count = (block.end - prev.start) as f64;
            block = Block {
                start: prev.start,
                end: block.end,
                top: offset_sum / count,
                span: prev.span + block.span,
                offset_sum,
            };
        }
        blocks.push(block);
    }
    for block in blocks {
        let mut top = block.top;
        for i in block.start..block.end {
            y[row[i]] = top;
            top += height[row[i]] + gap;
        }
    }
}

/// Edges found going "backwards" by a depth-first search, starting from the
/// `first` nodes (sources).
fn back_edges(succ: &[Vec<usize>], first: &[bool]) -> HashSet<(usize, usize)> {
    let n = succ.len();
    let mut state = vec![0u8; n]; // 0 new, 1 on stack, 2 done
    let mut back = HashSet::new();
    let mut roots: Vec<usize> = (0..n).collect();
    roots.sort_by_key(|&v| !first[v]);
    for root in roots {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some(&mut (u, ref mut i)) = stack.last_mut() {
            if *i < succ[u].len() {
                let v = succ[u][*i];
                *i += 1;
                match state[v] {
                    0 => {
                        state[v] = 1;
                        stack.push((v, 0));
                    }
                    1 => {
                        back.insert((u, v));
                    }
                    _ => {}
                }
            } else {
                state[u] = 2;
                stack.pop();
            }
        }
    }
    back
}
