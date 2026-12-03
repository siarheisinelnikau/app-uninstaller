//! Persist the main client size in DIPs and keep its title bar on a Windows work area.

use serde::{Deserialize, Serialize};
use std::{fs, mem::size_of, path::Path, sync::Arc};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
    UI::{
        HiDpi::AdjustWindowRectExForDpi,
        WindowsAndMessaging::{GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW},
    },
};
use winit::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    monitor::MonitorHandle,
    platform::windows::MonitorHandleExtWindows,
    window::Window,
};

const FILE: &str = "window.json";
const DEFAULT: [u32; 2] = [1120, 760];
const MINIMUM: [u32; 2] = [900, 620];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
struct Geometry {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    dpi: u32,
}

impl Geometry {
    fn valid(self) -> bool {
        (1..=16_384).contains(&self.width)
            && (1..=16_384).contains(&self.height)
            && (48..=768).contains(&self.dpi)
    }
}

struct WorkArea {
    rect: RECT,
    dpi: u32,
}

pub(crate) struct Placement {
    profile: Arc<Path>,
    saved: Option<Geometry>,
    last_normal: Option<Geometry>,
}

impl Placement {
    pub(crate) fn restore(profile: Arc<Path>, window: &Window) -> Self {
        let path = profile.join(FILE);
        let saved = fs::metadata(&path)
            .ok()
            .filter(|metadata| metadata.len() <= 4096)
            .and_then(|_| fs::read(&path).ok())
            .and_then(|bytes| serde_json::from_slice::<Geometry>(&bytes).ok())
            .filter(|geometry| geometry.valid());
        let work_areas: Vec<_> = window.available_monitors().filter_map(work_area).collect();
        let screen = saved
            .and_then(|geometry| nearest_work_area(&work_areas, geometry))
            .or_else(|| {
                let current = window.current_monitor().and_then(work_area)?;
                work_areas.iter().find(|work| {
                    work.rect.left == current.rect.left && work.rect.top == current.rect.top
                })
            })
            .or_else(|| work_areas.first());
        if let Some(screen) = screen {
            let frame = frame_size(window, screen.dpi);
            let fitted = fit(screen, frame, saved);
            let scale = f64::from(screen.dpi) / 96.;
            window.set_min_inner_size(Some(LogicalSize::new(
                f64::from(fitted.min.width) / scale,
                f64::from(fitted.min.height) / scale,
            )));
            // Select the monitor before setting the physical client size at its DPI.
            window.set_outer_position(fitted.position);
            let _ = window.request_inner_size(fitted.size);
            window.set_outer_position(fitted.position);
        }
        Self {
            profile,
            saved,
            last_normal: None,
        }
    }

    pub(crate) fn remember(&mut self, window: &Window) {
        if window.is_visible() != Some(true)
            || window.is_minimized() == Some(true)
            || window.is_maximized()
        {
            return;
        }
        let Ok(position) = window.outer_position() else {
            return;
        };
        let Some(screen) = window.current_monitor().and_then(work_area) else {
            return;
        };
        let outer = window.outer_size();
        let right = i64::from(position.x) + i64::from(outer.width);
        let reachable = position.y < screen.rect.bottom
            && position.y.saturating_add(32) > screen.rect.top
            && position.x < screen.rect.right
            && right > i64::from(screen.rect.left);
        if reachable {
            let scale = window.scale_factor();
            let size = window.inner_size().to_logical::<f64>(scale);
            let geometry = Geometry {
                x: position.x,
                y: position.y,
                width: size.width.round() as u32,
                height: size.height.round() as u32,
                dpi: (scale * 96.).round() as u32,
            };
            if geometry.valid() {
                self.last_normal = Some(geometry);
            }
        }
    }

    pub(crate) fn save(&self) -> anyhow::Result<()> {
        if let Some(geometry) = self.last_normal
            && Some(geometry) != self.saved
        {
            crate::settings::save_json(&self.profile, FILE, &geometry)?;
        }
        Ok(())
    }
}

fn work_area(monitor: MonitorHandle) -> Option<WorkArea> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Winit provides the handle and the sized structure is writable.
    let available = unsafe { GetMonitorInfoW(monitor.hmonitor() as HMONITOR, &mut info) } != 0;
    (available && info.rcWork.left < info.rcWork.right && info.rcWork.top < info.rcWork.bottom)
        .then(|| WorkArea {
            rect: info.rcWork,
            dpi: (monitor.scale_factor() * 96.).round() as u32,
        })
}

fn frame_size(window: &Window, dpi: u32) -> [i32; 2] {
    if let Some(hwnd) = crate::instance::window_handle(window) {
        let mut frame = RECT::default();
        // SAFETY: The live HWND supplies its styles and the adjustment writes to frame.
        let adjusted = unsafe {
            AdjustWindowRectExForDpi(
                &mut frame,
                GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
                0,
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
                dpi,
            )
        };
        if adjusted != 0 {
            return [frame.right - frame.left, frame.bottom - frame.top];
        }
    }
    let outer = window.outer_size();
    let inner = window.inner_size();
    [
        outer.width.saturating_sub(inner.width) as i32,
        outer.height.saturating_sub(inner.height) as i32,
    ]
}

fn nearest_work_area(areas: &[WorkArea], saved: Geometry) -> Option<&WorkArea> {
    let left = f64::from(saved.x);
    let top = f64::from(saved.y);
    let scale = f64::from(saved.dpi) / 96.;
    let right = left + scale * f64::from(saved.width);
    let bottom = top + scale * f64::from(saved.height);
    let center = [(left + right) * 0.5, (top + bottom) * 0.5];
    let score = |work: &WorkArea| {
        let a = work.rect;
        let overlap = (right.min(f64::from(a.right)) - left.max(f64::from(a.left))).max(0.)
            * (bottom.min(f64::from(a.bottom)) - top.max(f64::from(a.top))).max(0.);
        let dx = center[0] - center[0].clamp(f64::from(a.left), f64::from(a.right));
        let dy = center[1] - center[1].clamp(f64::from(a.top), f64::from(a.bottom));
        [overlap, -(dx * dx + dy * dy)]
    };
    areas.iter().max_by(|a, b| {
        let [a_overlap, a_distance] = score(a);
        let [b_overlap, b_distance] = score(b);
        a_overlap
            .total_cmp(&b_overlap)
            .then_with(|| a_distance.total_cmp(&b_distance))
    })
}

struct Fitted {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    min: PhysicalSize<u32>,
}

fn fit(work: &WorkArea, frame: [i32; 2], saved: Option<Geometry>) -> Fitted {
    let area = work.rect;
    let scale = f64::from(work.dpi) / 96.;
    let dimensions = saved.map_or(DEFAULT, |saved| [saved.width, saved.height]);
    let axis =
        |start: i32, end: i32, decoration: i32, minimum: u32, length: u32, anchor: Option<i32>| {
            let total = end.saturating_sub(start);
            let limits = total.saturating_sub(decoration).max(1);
            let minimum = ((f64::from(minimum) * scale).round() as i32).clamp(1, limits);
            let length = ((f64::from(length) * scale).round() as i32).clamp(minimum, limits);
            let occupied = (length + decoration).min(total);
            let requested = anchor.unwrap_or(start + (total - occupied) / 2);
            (
                requested.clamp(start, end - occupied),
                length as u32,
                minimum as u32,
            )
        };
    let (x, width, min_width) = axis(
        area.left,
        area.right,
        frame[0],
        MINIMUM[0],
        dimensions[0],
        saved.map(|g| g.x),
    );
    let (y, height, min_height) = axis(
        area.top,
        area.bottom,
        frame[1],
        MINIMUM[1],
        dimensions[1],
        saved.map(|g| g.y),
    );
    Fitted {
        position: PhysicalPosition::new(x, y),
        size: PhysicalSize::new(width, height),
        min: PhysicalSize::new(min_width, min_height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(left: i32, top: i32, right: i32, bottom: i32, dpi: u32) -> WorkArea {
        WorkArea {
            rect: RECT {
                left,
                top,
                right,
                bottom,
            },
            dpi,
        }
    }

    #[test]
    fn keeps_an_available_negative_monitor_and_rescales_its_client_area() {
        let areas = [work(0, 0, 1920, 1040, 96), work(-2560, -180, 0, 1220, 144)];
        let saved = Geometry {
            x: -2200,
            y: -120,
            width: 1000,
            height: 650,
            dpi: 96,
        };
        let selected = nearest_work_area(&areas, saved).unwrap();
        let fitted = fit(selected, [24, 58], Some(saved));
        assert_eq!(fitted.position, PhysicalPosition::new(-2200, -120));
        assert_eq!(fitted.size, PhysicalSize::new(1500, 975));
    }

    #[test]
    fn clamps_a_removed_monitor_and_keeps_clear_of_a_reserved_edge() {
        let areas = [work(48, 0, 1920, 1040, 96)];
        let saved = Geometry {
            x: -2200,
            y: 1200,
            width: 1100,
            height: 720,
            dpi: 96,
        };
        let fitted = fit(
            nearest_work_area(&areas, saved).unwrap(),
            [16, 40],
            Some(saved),
        );
        assert_eq!(fitted.position, PhysicalPosition::new(48, 280));
        assert_eq!(fitted.size, PhysicalSize::new(1100, 720));
    }

    #[test]
    fn fits_the_minimum_to_a_small_work_area() {
        let fitted = fit(&work(0, 40, 800, 600, 96), [16, 40], None);
        assert_eq!(fitted.position, PhysicalPosition::new(0, 40));
        assert_eq!(fitted.size, PhysicalSize::new(784, 520));
        assert_eq!(fitted.min, fitted.size);
    }
}
