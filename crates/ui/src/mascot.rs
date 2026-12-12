//! A small pixel creature in the bottom right corner of the window. It trippels on its four legs,
//! blinks, looks left and right, takes a short walk, waves now and then and hops with a pixel
//! heart when the pointer is on it.
//!
//! Everything is drawn in whole cells with flat colours, and it moves in a few steps per second,
//! like a pixel animation: the window is only redrawn when the next step is due, so it costs
//! next to no processor time. It has a layer of its own without interaction: clicks go through it.

use std::time::Duration;

use egui::{Color32, Id, LayerId, Order, Pos2, Rect, Vec2, pos2, vec2};

/// Steps per second.
pub const STEPS_PER_SECOND: f64 = 6.0;
/// Size of one "pixel" of the creature, in points.
const CELL: f32 = 4.0;
/// Gap to the window's right and bottom edge: the right one keeps the scroll bars free, the bottom
/// one the status line.
const MARGIN: Vec2 = vec2(18.0, 38.0);

/// Cells of the standing area: the creature is 14 wide and walks up to 3 cells to each side; above
/// it there is room for the heart.
const AREA_CELLS: Vec2 = vec2(22.0, 14.0);
/// Where the creature's top left cell is when it stands still in the middle.
const HOME: Vec2 = vec2(4.0, 5.0);

const BODY: Color32 = Color32::from_rgb(217, 119, 87);
const SHADE: Color32 = Color32::from_rgb(190, 98, 68);
const LEGS: Color32 = Color32::from_rgb(170, 84, 56);
const INK: Color32 = Color32::from_rgb(20, 16, 16);
const HEART: Color32 = Color32::from_rgb(232, 72, 96);

/// The body, one character per cell: `B` body, `S` shaded edge, `a`/`A` left/right arm.
/// Eyes and legs are drawn on top because they move.
const BODY_ROWS: [&str; 7] = [
    "..SBBBBBBBBB..",
    "..SBBBBBBBBB..",
    "..SBBBBBBBBB..",
    "aaSBBBBBBBBBAA",
    "aaSBBBBBBBBBAA",
    "..SBBBBBBBBB..",
    "..SBBBBBBBBB..",
];
const LEG_COLUMNS: [f32; 4] = [3.0, 5.0, 8.0, 10.0];
const HEART_ROWS: [&str; 4] = ["XX.XX", "XXXXX", ".XXX.", "..X.."];

/// How the eyes look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eyes {
    Open,
    /// Blinking: only the lower half of the eye is left.
    Closed,
    /// Two little arches, when the pointer is on the creature.
    Happy,
}

/// What the creature does in one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pose {
    /// Cells to the right (left when negative) of its home spot.
    pub dx: i32,
    /// Cells it is lifted off the ground (hopping).
    pub lift: i32,
    pub eyes: Eyes,
    /// Cells the eyes look to the right (left when negative).
    pub look: i32,
    /// Which pair of legs is the long one: 0 or 1.
    pub legs: u8,
    /// While waving: 0 or 1, the two positions of the raised arm.
    pub wave: Option<u8>,
    pub happy: bool,
}

/// One walk is 90 steps (15 seconds): a rest, a 12 steps walk, a rest, a wave.
const CYCLE: u64 = 90;

/// The pose in step number `step`. `hovered`: the pointer is on the creature.
pub fn pose(step: u64, hovered: bool) -> Pose {
    let in_cycle = step % CYCLE;
    let going_left = (step / CYCLE) % 2 == 1;
    let walking = (40..52).contains(&in_cycle);
    let dx = if walking {
        let phase = (in_cycle - 40) as i32;
        let out = phase.min(12 - phase) / 2;
        if going_left { -out } else { out }
    } else {
        0
    };
    let eyes = if hovered {
        Eyes::Happy
    } else if step.is_multiple_of(19) {
        Eyes::Closed
    } else {
        Eyes::Open
    };
    let look = match (step / 13) % 5 {
        1 => -1,
        3 => 1,
        _ => 0,
    };
    // Walking trippels fast, standing still it shuffles its feet now and then.
    let legs = if walking {
        (step % 2) as u8
    } else {
        ((step / 6) % 2) as u8
    };
    let wave = (!hovered && (70..80).contains(&in_cycle)).then_some((step % 2) as u8);
    Pose {
        dx,
        lift: if hovered { (step % 2) as i32 } else { 0 },
        eyes,
        look,
        legs,
        wave,
        happy: hovered,
    }
}

/// Where the creature stands: the bottom right corner of `screen`, on whole points.
pub fn area(screen: Rect) -> Rect {
    let size = AREA_CELLS * CELL;
    Rect::from_min_size(
        pos2(
            (screen.right() - MARGIN.x - size.x).round(),
            (screen.bottom() - MARGIN.y - size.y).round(),
        ),
        size,
    )
}

/// Draws the creature and asks for the next step, and nothing more: between two steps nothing
/// is redrawn because of it, and while the window is not in front it only looks once a second.
pub fn show(ctx: &egui::Context) {
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("mascot")));
    let spot = area(ctx.content_rect());
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    let hovered = pointer.is_some_and(|p| spot.expand(6.0).contains(p));
    let (time, focused) = ctx.input(|i| (i.time, i.focused));
    let step = (time * STEPS_PER_SECOND) as u64;
    paint(&painter, spot, pose(step, hovered));
    let until_next = ((step + 1) as f64 / STEPS_PER_SECOND - time).max(0.01);
    ctx.request_repaint_after(Duration::from_secs_f64(if focused { until_next } else { 1.0 }));
}

/// Fills `w` × `h` cells at cell position (`x`, `y`) relative to `origin`.
fn cells(painter: &egui::Painter, origin: Pos2, (x, y): (f32, f32), (w, h): (f32, f32), color: Color32) {
    let min = origin + vec2(x, y) * CELL;
    painter.rect_filled(Rect::from_min_size(min, vec2(w, h) * CELL), 0.0, color);
}

/// Draws one pose; `spot` is the standing area.
pub fn paint(painter: &egui::Painter, spot: Rect, pose: Pose) {
    let origin = spot.min + (HOME + vec2(pose.dx as f32, -(pose.lift as f32))) * CELL;
    let waving = pose.wave.is_some();

    // The body, one rectangle per run of equal cells in a row so there are no seams.
    for (row, line) in BODY_ROWS.iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let mut col = 0;
        while col < chars.len() {
            let ch = chars[col];
            let run = chars[col..].iter().take_while(|c| **c == ch).count();
            let color = match ch {
                'B' => Some(BODY),
                'S' | 'a' => Some(SHADE),
                // The right arm is raised while waving, see below.
                'A' if !waving => Some(BODY),
                'A' => None,
                _ => None,
            };
            if let Some(color) = color {
                cells(painter, origin, (col as f32, row as f32), (run as f32, 1.0), color);
            }
            col += run;
        }
    }
    if let Some(position) = pose.wave {
        let top = 1.0 - f32::from(position);
        cells(painter, origin, (12.0, top), (2.0, 2.0), BODY);
    }

    // Legs: one pair is long, the other short, and they swap.
    for (i, x) in LEG_COLUMNS.iter().enumerate() {
        let long = (i % 2) as u8 == pose.legs;
        cells(painter, origin, (*x, 7.0), (1.0, if long { 2.0 } else { 1.0 }), LEGS);
    }

    // Eyes: two cells tall; they look to one side by a cell.
    let look = pose.look as f32;
    for base in [4.0_f32, 9.0] {
        let x = base + look;
        match pose.eyes {
            Eyes::Open => cells(painter, origin, (x, 1.0), (1.0, 2.0), INK),
            Eyes::Closed => cells(painter, origin, (x, 2.0), (1.0, 1.0), INK),
            Eyes::Happy => {
                cells(painter, origin, (x - 1.0, 2.0), (1.0, 1.0), INK);
                cells(painter, origin, (x, 1.0), (1.0, 1.0), INK);
                cells(painter, origin, (x + 1.0, 2.0), (1.0, 1.0), INK);
            }
        }
    }

    // A pixel heart above the head when the pointer is on it.
    if pose.happy {
        for (r, row) in HEART_ROWS.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                if ch == 'X' {
                    cells(painter, origin, (9.0 + c as f32, -5.0 + r as f32), (1.0, 1.0), HEART);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_blinks_looks_around_and_waves_in_steps() {
        assert_eq!(pose(1, false).eyes, Eyes::Open);
        assert_eq!(pose(19, false).eyes, Eyes::Closed);
        assert!((0..CYCLE).any(|s| pose(s, false).look != 0));
        assert!(pose(75, false).wave.is_some());
        assert!(pose(10, false).wave.is_none());
        assert!(pose(75, true).wave.is_none(), "no waving while it is happy");
    }

    #[test]
    fn it_walks_a_few_cells_and_comes_back() {
        let walk: Vec<i32> = (40..52).map(|s| pose(s, false).dx).collect();
        assert!(walk.contains(&3), "{walk:?}");
        assert_eq!(pose(52, false).dx, 0);
        assert_eq!(pose(0, false).dx, 0);
        // The next time it goes the other way.
        assert!((CYCLE + 40..CYCLE + 52).any(|s| pose(s, false).dx == -3));
        // It never leaves its standing area: home is 4 cells from the left edge, 14 wide, 4 to spare.
        assert!((0..CYCLE * 4).all(|s| pose(s, false).dx.abs() <= 3));
    }

    #[test]
    fn the_pointer_makes_it_happy_and_hop() {
        let p = pose(7, true);
        assert!(p.happy && p.eyes == Eyes::Happy);
        assert!(pose(6, true).lift != pose(7, true).lift, "hops every step");
        assert_eq!(pose(7, false).lift, 0);
    }

    #[test]
    fn it_stands_in_the_bottom_right_corner_inside_the_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 860.0));
        let spot = area(screen);
        assert!(screen.contains_rect(spot));
        assert!(spot.right() > screen.right() - 120.0 && spot.bottom() > screen.bottom() - 70.0);
        assert_eq!(
            spot.min,
            spot.min.round(),
            "on whole points, so the cells have no seams"
        );
    }
}
