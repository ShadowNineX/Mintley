use std::ffi::c_void;

const PER_MONITOR_V2: isize = -4;
const GET_WORK_AREA: u32 = 0x0030;
const TIME_ZONE_DAYLIGHT: u32 = 2;
const TIME_ZONE_INVALID: u32 = u32::MAX;

#[derive(Default)]
#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[derive(Default)]
#[repr(C)]
struct TimeZoneInformation {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: [u16; 8],
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: [u16; 8],
    daylight_bias: i32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, value: *mut c_void, flags: u32) -> i32;
}

pub fn initial_preview_size(width: usize, height: usize) -> (usize, usize) {
    let mut work_area = Rect::default();
    // Set DPI awareness before creating a window, then query the work area in pixels.
    let queried = unsafe {
        SetProcessDpiAwarenessContext(PER_MONITOR_V2);
        SystemParametersInfoW(GET_WORK_AREA, 0, (&mut work_area as *mut Rect).cast(), 0)
    };
    if queried == 0 {
        return (width / 2, height / 2);
    }

    // Leave room for the title bar and taskbar, and use native pixels when they fit.
    let fit = (f64::from(work_area.right - work_area.left) / width as f64)
        .min(f64::from(work_area.bottom - work_area.top) / height as f64);
    let scale = (fit * 0.9).min(1.0);
    (
        (width as f64 * scale) as usize,
        (height as f64 * scale) as usize,
    )
}

pub fn utc_offset_minutes() -> Option<i32> {
    let mut timezone = TimeZoneInformation::default();
    let status = unsafe { GetTimeZoneInformation(&mut timezone) };
    let seasonal_bias = match status {
        TIME_ZONE_INVALID => return None,
        TIME_ZONE_DAYLIGHT => timezone.daylight_bias,
        1 => timezone.standard_bias,
        _ => 0,
    };
    Some(-(timezone.bias + seasonal_bias))
}
