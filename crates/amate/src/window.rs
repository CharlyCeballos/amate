//! The place of the window: it opens again where it was closed (ADR 0006).

use std::time::{Duration, Instant};

use amate_io::session::Placement;
use eframe::egui::{self, ViewportCommand};
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, Position, Size};
use winit::window::Window;

/// Macs place windows in points, the only unit that means the same on all their monitors. The other
/// systems use pixels.
const USES_POINTS: bool = cfg!(target_os = "macos");

/// About as high as every system draws it, in pixels or points.
const TITLE_BAR_HEIGHT: i64 = 30;
/// How much of the title bar has to show to be able to drag the window.
const GRIP: (i64, i64) = (60, 10);
const MIN_SIZE: u32 = 100;
/// Longer than a window stays anywhere on its way to being maximized, and shorter than a person takes
/// between moving it and maximizing it.
const SETTLING_TIME: Duration = Duration::from_millis(200);

/// The rectangle of a monitor, in the unit in which the system places windows.
#[derive(Clone, Copy)]
struct Monitor {
    x: i64,
    y: i64,
    width: u32,
    height: u32,
}

/// Remembers where the window has to open next time.
pub struct Tracker {
    placement: Option<Placement>,
    /// Since when it is there.
    since: Instant,
    /// The last place, not maximized, where it stayed for a while.
    settled: Option<Placement>,
}

impl Tracker {
    pub fn new(placement: Option<Placement>) -> Self {
        Self {
            placement,
            since: Instant::now(),
            settled: placement,
        }
    }

    pub fn placement(&self) -> Option<Placement> {
        self.placement
    }

    /// Call it on every frame.
    pub fn observe(&mut self, window: &Window) {
        // Windows says that a minimized window is at -32000, without size.
        if window.is_minimized() == Some(true) || window.fullscreen().is_some() {
            return;
        }
        let units = units(window.scale_factor());
        let size = window.inner_size();
        let now = Placement {
            position: window
                .outer_position()
                .ok()
                .map(|corner| (to_units(corner.x, units), to_units(corner.y, units))),
            size: (
                to_units(size.width, units) as u32,
                to_units(size.height, units) as u32,
            ),
            maximized: window.is_maximized(),
        };
        self.see(now, Instant::now());
    }

    /// The systems move a window before they say that it is maximized, some of them little by
    /// little, so the last place seen may not be the one to go back to.
    fn see(&mut self, now: Placement, time: Instant) {
        let Some(last) = self.placement else {
            self.placement = Some(now);
            self.settled = Some(now);
            return;
        };
        if now == last {
            return;
        }
        let stayed = last.maximized || time - self.since >= SETTLING_TIME;
        if stayed {
            self.settled = Some(last);
        }
        self.since = time;
        self.placement = Some(if now.maximized {
            Placement {
                maximized: true,
                ..self.settled.unwrap_or(last)
            }
        } else {
            now
        });
    }
}

/// Call it while the window is still hidden, so that nobody sees it jump.
pub fn restore(context: &egui::Context, window: &Window, placement: Placement) {
    let monitors: Vec<Monitor> = window
        .available_monitors()
        .map(|monitor| {
            let units = units(monitor.scale_factor());
            let (corner, size) = (monitor.position(), monitor.size());
            Monitor {
                x: to_units(corner.x, units).into(),
                y: to_units(corner.y, units).into(),
                width: to_units(size.width, units) as u32,
                height: to_units(size.height, units) as u32,
            }
        })
        .collect();
    let placement = fit(placement, &monitors);
    if let Some((x, y)) = placement.position {
        window.set_outer_position(if USES_POINTS {
            Position::Logical(LogicalPosition::new(x.into(), y.into()))
        } else {
            Position::Physical(PhysicalPosition::new(x, y))
        });
    }
    // After moving: a monitor with another scale changes the size.
    let (width, height) = placement.size;
    // The new size arrives as an event, here or later; there is nothing to do with it now.
    let _ = window.request_inner_size(if USES_POINTS {
        Size::Logical(LogicalSize::new(width.into(), height.into()))
    } else {
        Size::Physical(PhysicalSize::new(width, height))
    });
    if !placement.maximized {
        return;
    }
    if cfg!(target_os = "linux") {
        // X11 ignores it on a hidden window; this waits for the first frame.
        context.send_viewport_cmd(ViewportCommand::Maximized(true));
    } else {
        egui_winit::set_maximized(window, true);
    }
}

/// Never where the user could not reach it, nor larger than the screen.
fn fit(placement: Placement, monitors: &[Monitor]) -> Placement {
    let (width, height) = placement.size;
    let largest = |side: fn(&Monitor) -> u32| monitors.iter().map(side).max().unwrap_or(u32::MAX);
    let limit = |length: u32, largest: u32| length.max(MIN_SIZE).min(largest);
    let is_reachable = |(x, y): &(i32, i32)| {
        monitors
            .iter()
            .any(|monitor| shows_title_bar(monitor, (*x).into(), (*y).into(), width.into()))
    };
    Placement {
        position: placement.position.filter(is_reachable),
        size: (
            limit(width, largest(|monitor| monitor.width)),
            limit(height, largest(|monitor| monitor.height)),
        ),
        maximized: placement.maximized,
    }
}

fn shows_title_bar(monitor: &Monitor, x: i64, y: i64, width: i64) -> bool {
    let overlap = |start: i64, length: i64, from: i64, size: u32| {
        (start + length).min(from + i64::from(size)) - start.max(from)
    };
    overlap(x, width, monitor.x, monitor.width) >= GRIP.0
        && overlap(y, TITLE_BAR_HEIGHT, monitor.y, monitor.height) >= GRIP.1
}

fn units(scale_factor: f64) -> f64 {
    if USES_POINTS { scale_factor } else { 1.0 }
}

fn to_units(pixels: impl Into<f64>, units: f64) -> i32 {
    (pixels.into() / units).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Monitor = Monitor {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    const LEFT: Monitor = Monitor {
        x: -2560,
        y: -200,
        width: 2560,
        height: 1440,
    };

    fn at(x: i32, y: i32) -> Placement {
        Placement {
            position: Some((x, y)),
            size: (960, 640),
            maximized: false,
        }
    }

    #[test]
    fn a_place_on_the_screen_is_kept_to_the_pixel() {
        // Whole, touching the borders as Windows leaves it, and partly outside.
        for (x, y) in [(0, 0), (333, 77), (-7, 0), (1800, 500), (-800, 1040)] {
            assert_eq!(fit(at(x, y), &[MAIN]), at(x, y));
        }
        assert_eq!(fit(at(-1500, -150), &[MAIN, LEFT]), at(-1500, -150));
    }

    #[test]
    fn a_place_nobody_can_reach_is_forgotten_but_not_the_size() {
        let lost = [
            (-1500, -150), // The monitor on the left is gone.
            (5000, 100),
            (100, 5000),
            (100, -25), // The title bar is above the screen.
            (-32000, -32000),
            (i32::MIN, i32::MAX),
        ];
        for (x, y) in lost {
            let expected = Placement {
                position: None,
                ..at(x, y)
            };
            assert_eq!(fit(at(x, y), &[MAIN]), expected, "{x}, {y}");
        }
    }

    #[test]
    fn the_size_always_fits_the_screen() {
        let with_size = |size| Placement { size, ..at(10, 10) };
        let fitted = |size| fit(with_size(size), &[MAIN, LEFT]).size;
        assert_eq!(fitted((u32::MAX, u32::MAX)), (2560, 1440));
        assert_eq!(fitted((0, 1)), (MIN_SIZE, MIN_SIZE));
        assert_eq!(fitted((1000, 700)), (1000, 700));
        // Some systems do not say which monitors there are.
        assert_eq!(fit(with_size((1000, 700)), &[]).size, (1000, 700));
    }

    /// Shows the tracker one place after another, with the milliseconds that each one lasts.
    fn after(seen: &[(Placement, u64)]) -> Placement {
        let mut tracker = Tracker::new(None);
        let mut time = Instant::now();
        for (placement, milliseconds) in seen {
            tracker.see(*placement, time);
            time += Duration::from_millis(*milliseconds);
        }
        tracker.placement().unwrap()
    }

    fn maximized(placement: Placement) -> Placement {
        Placement {
            maximized: true,
            ..placement
        }
    }

    const WHOLE_SCREEN: Placement = Placement {
        position: Some((-8, -8)),
        size: (1920, 1009),
        maximized: false,
    };

    #[test]
    fn the_last_place_counts_even_if_it_closes_right_after_moving() {
        assert_eq!(after(&[(at(1, 2), 9000), (at(3, 4), 0)]), at(3, 4));
        let restored = [(maximized(WHOLE_SCREEN), 9000), (at(3, 4), 0)];
        assert_eq!(after(&restored), at(3, 4));
    }

    #[test]
    fn a_maximized_window_remembers_the_place_it_goes_back_to() {
        let own = at(333, 77);
        let full = maximized(WHOLE_SCREEN);
        assert_eq!(after(&[(own, 9000), (full, 0)]), maximized(own));
        // Windows moves it first and says that it is maximized later.
        let moved_first = [(own, 9000), (WHOLE_SCREEN, 1), (full, 9000)];
        assert_eq!(after(&moved_first), maximized(own));
        let twice = [&[(at(1, 2), 9000)], &moved_first[..]].concat();
        assert_eq!(after(&twice), maximized(own));
        // Macs draw every step.
        let steps = [(own, 9000), (at(200, 40), 16), (at(90, 10), 16), (full, 0)];
        assert_eq!(after(&steps), maximized(own));
        // Even right after opening.
        let at_once = [(own, 1), (WHOLE_SCREEN, 1), (full, 0)];
        assert_eq!(after(&at_once), maximized(own));
        // Minimized and brought back, it goes through the same again.
        let back = [&moved_first[..], &moved_first[1..]].concat();
        assert_eq!(after(&back), maximized(own));
    }
}
