use whispernow_domain::WindowGeometry;

use crate::overlay::MonitorArea;

use super::config::PillSize;

const EDGE_MARGIN: f64 = 24.0;
const BOTTOM_EXTRA_MARGIN: f64 = 32.0;

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "window dimensions and DPI scale are well within i32"
)]
pub fn physical_size(size: (f64, f64), scale_factor: f64) -> (i32, i32) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    (
        (size.0 * scale).round().max(1.0) as i32,
        (size.1 * scale).round().max(1.0) as i32,
    )
}

/// Default anchor: bottom-right of the primary monitor work area so it stays clear
/// of `WhisperNow`'s bottom-center recording bar and easily reachable by mouse.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "monitor work area coordinates fit inside i32"
)]
pub fn default_origin(monitor: &MonitorArea, size: PillSize) -> (i32, i32) {
    let scale = monitor.scale_factor;
    let (width, height) = physical_size(size.logical_size(), scale);
    let margin_x = (EDGE_MARGIN * scale).round() as i32;
    let margin_y = (BOTTOM_EXTRA_MARGIN * scale).round() as i32;
    let work = monitor.work_area;
    let work_w = i32::try_from(work.width).unwrap_or(i32::MAX);
    let work_h = i32::try_from(work.height).unwrap_or(i32::MAX);
    (
        work.x + (work_w - width - margin_x).max(0),
        work.y + (work_h - height - margin_y).max(0),
    )
}

/// Finds the monitor that overlaps a point or falls back to the first (primary) monitor.
#[must_use]
pub fn monitor_for_point(pos: (i32, i32), monitors: &[MonitorArea]) -> Option<&MonitorArea> {
    monitors
        .iter()
        .find(|m| {
            let b = m.bounds;
            let right = i64::from(b.x) + i64::from(b.width);
            let bottom = i64::from(b.y) + i64::from(b.height);
            i64::from(pos.0) >= i64::from(b.x)
                && i64::from(pos.0) < right
                && i64::from(pos.1) >= i64::from(b.y)
                && i64::from(pos.1) < bottom
        })
        .or_else(|| monitors.first())
}

/// Clamps `(x, y)` so a window of `logical_size` remains completely inside its monitor's
/// work area even after monitor disconnects or DPI/resolution changes.
#[must_use]
pub fn clamp_origin(
    pos: (i32, i32),
    logical_size: (f64, f64),
    monitors: &[MonitorArea],
) -> (i32, i32) {
    let Some(monitor) = monitor_for_point(pos, monitors) else {
        return pos;
    };
    let (w, h) = physical_size(logical_size, monitor.scale_factor);
    let work: WindowGeometry = monitor.work_area;
    let max_x = i64::from(work.x) + (i64::from(work.width) - i64::from(w)).max(0);
    let max_y = i64::from(work.y) + (i64::from(work.height) - i64::from(h)).max(0);
    let x = i64::from(pos.0)
        .clamp(i64::from(work.x), max_x)
        .try_into()
        .unwrap_or(work.x);
    let y = i64::from(pos.1)
        .clamp(i64::from(work.y), max_y)
        .try_into()
        .unwrap_or(work.y);
    (x, y)
}

/// Re-anchors the pill around its horizontal and vertical center when switching
/// between Small, Medium, and Large so the pill doesn't jump away from the cursor.
#[must_use]
pub fn resize_around_center(
    old_pos: (i32, i32),
    old_logical: (f64, f64),
    new_logical: (f64, f64),
    monitors: &[MonitorArea],
) -> (i32, i32) {
    let scale = monitor_for_point(old_pos, monitors).map_or(1.0, |m| m.scale_factor);
    let (ow, oh) = physical_size(old_logical, scale);
    let (nw, nh) = physical_size(new_logical, scale);
    let next = (old_pos.0 + (ow - nw) / 2, old_pos.1 + (oh - nh) / 2);
    clamp_origin(next, new_logical, monitors)
}
