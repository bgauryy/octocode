//! The box-drawing table (`U+2500..=U+257F`): per character, the style of each of its four
//! arms and its drawing mode.

const fn b(up: u16, right: u16, down: u16, left: u16) -> u16 {
    (up & 3) | ((right & 3) << 2) | ((down & 3) << 4) | ((left & 3) << 6)
}

const fn bm(up: u16, right: u16, down: u16, left: u16, mode: u16) -> u16 {
    b(up, right, down, left) | (mode << 8)
}

pub(super) const MODE_DASH3: u16 = 1;
pub(super) const MODE_DASH4: u16 = 2;
pub(super) const MODE_DASH2: u16 = 3;
pub(super) const MODE_ARC: u16 = 4;
pub(super) const MODE_SLASH: u16 = 5;
pub(super) const MODE_BACKSLASH: u16 = 6;
pub(super) const MODE_CROSS: u16 = 7;

#[rustfmt::skip]
const BOX_SPECS: [u16; 128] = [
    // 2500..=250B: lines & 3/4-dash lines
    b(0,1,0,1), b(0,2,0,2), b(1,0,1,0), b(2,0,2,0),
    bm(0,1,0,1,MODE_DASH3), bm(0,2,0,2,MODE_DASH3), bm(1,0,1,0,MODE_DASH3), bm(2,0,2,0,MODE_DASH3),
    bm(0,1,0,1,MODE_DASH4), bm(0,2,0,2,MODE_DASH4), bm(1,0,1,0,MODE_DASH4), bm(2,0,2,0,MODE_DASH4),
    // 250C..=251B: corners ┌┍┎┏ ┐┑┒┓ └┕┖┗ ┘┙┚┛
    b(0,1,1,0), b(0,2,1,0), b(0,1,2,0), b(0,2,2,0),
    b(0,0,1,1), b(0,0,1,2), b(0,0,2,1), b(0,0,2,2),
    b(1,1,0,0), b(1,2,0,0), b(2,1,0,0), b(2,2,0,0),
    b(1,0,0,1), b(1,0,0,2), b(2,0,0,1), b(2,0,0,2),
    // 251C..=2523: left tees ├┝┞┟┠┡┢┣
    b(1,1,1,0), b(1,2,1,0), b(2,1,1,0), b(1,1,2,0),
    b(2,1,2,0), b(2,2,1,0), b(1,2,2,0), b(2,2,2,0),
    // 2524..=252B: right tees ┤┥┦┧┨┩┪┫
    b(1,0,1,1), b(1,0,1,2), b(2,0,1,1), b(1,0,2,1),
    b(2,0,2,1), b(2,0,1,2), b(1,0,2,2), b(2,0,2,2),
    // 252C..=2533: top tees ┬┭┮┯┰┱┲┳
    b(0,1,1,1), b(0,1,1,2), b(0,2,1,1), b(0,2,1,2),
    b(0,1,2,1), b(0,1,2,2), b(0,2,2,1), b(0,2,2,2),
    // 2534..=253B: bottom tees ┴┵┶┷┸┹┺┻
    b(1,1,0,1), b(1,1,0,2), b(1,2,0,1), b(1,2,0,2),
    b(2,1,0,1), b(2,1,0,2), b(2,2,0,1), b(2,2,0,2),
    // 253C..=254B: crosses ┼..╋
    b(1,1,1,1), b(1,1,1,2), b(1,2,1,1), b(1,2,1,2),
    b(2,1,1,1), b(1,1,2,1), b(2,1,2,1), b(2,1,1,2),
    b(2,2,1,1), b(1,1,2,2), b(1,2,2,1), b(2,2,1,2),
    b(1,2,2,2), b(2,1,2,2), b(2,2,2,1), b(2,2,2,2),
    // 254C..=254F: 2-dash lines ╌╍╎╏
    bm(0,1,0,1,MODE_DASH2), bm(0,2,0,2,MODE_DASH2), bm(1,0,1,0,MODE_DASH2), bm(2,0,2,0,MODE_DASH2),
    // 2550..=256C: double lines & junctions ═..╬
    b(0,3,0,3), b(3,0,3,0),
    b(0,3,1,0), b(0,1,3,0), b(0,3,3,0),
    b(0,0,1,3), b(0,0,3,1), b(0,0,3,3),
    b(1,3,0,0), b(3,1,0,0), b(3,3,0,0),
    b(1,0,0,3), b(3,0,0,1), b(3,0,0,3),
    b(1,3,1,0), b(3,1,3,0), b(3,3,3,0),
    b(1,0,1,3), b(3,0,3,1), b(3,0,3,3),
    b(0,3,1,3), b(0,1,3,1), b(0,3,3,3),
    b(1,3,0,3), b(3,1,0,1), b(3,3,0,3),
    b(1,3,1,3), b(3,1,3,1), b(3,3,3,3),
    // 256D..=2570: rounded corners ╭╮╯╰
    bm(0,1,1,0,MODE_ARC), bm(0,0,1,1,MODE_ARC), bm(1,0,0,1,MODE_ARC), bm(1,1,0,0,MODE_ARC),
    // 2571..=2573: diagonals ╱╲╳
    bm(0,0,0,0,MODE_SLASH), bm(0,0,0,0,MODE_BACKSLASH), bm(0,0,0,0,MODE_CROSS),
    // 2574..=257B: half arms ╴╵╶╷ ╸╹╺╻
    b(0,0,0,1), b(1,0,0,0), b(0,1,0,0), b(0,0,1,0),
    b(0,0,0,2), b(2,0,0,0), b(0,2,0,0), b(0,0,2,0),
    // 257C..=257F: mixed half arms ╼╽╾╿
    b(0,2,0,1), b(1,0,2,0), b(0,1,0,2), b(2,0,1,0),
];

/// One box-drawing character: each arm is 0 (none), 1 (light), 2 (heavy) or 3 (double), and
/// `mode` is 0 for plain arms or one of the `MODE_*` shapes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Arms {
    pub(super) up: u16,
    pub(super) right: u16,
    pub(super) down: u16,
    pub(super) left: u16,
    pub(super) mode: u16,
}

impl Arms {
    /// The arms of `U+2500 + idx`.
    pub(super) fn of(idx: usize) -> Self {
        let spec = BOX_SPECS[idx];
        Self {
            up: spec & 3,
            right: (spec >> 2) & 3,
            down: (spec >> 4) & 3,
            left: (spec >> 6) & 3,
            mode: spec >> 8,
        }
    }
}
