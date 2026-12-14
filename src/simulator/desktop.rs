use std::{
    error::Error,
    io,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use minifb::{ScaleMode, Window, WindowOptions};
use mintley::drivers::display;
use mintley::os::session::Session;
use mintley::os::{
    navigation::{NavigationBurst, NavigationInput, Response},
    touch::Gesture,
};
use mintley::ui::Panel;

use crate::{
    keyboard::Keyboard,
    peripherals::{FRAME_HEIGHT, PreviewDisplay},
    target::Target,
    touchbar::Touchbar,
};

pub fn run(mut target: Target) -> Result<(), Box<dyn Error>> {
    let mut display_driver = PreviewDisplay::new();
    let mut touchbar = Touchbar::new();
    let mut presented_size = (0, 0);
    let monotonic_start = Instant::now();
    let mut panel = Panel::new(move || monotonic_start.elapsed())
        .map_err(|error| io::Error::other(error.to_string()))?;
    let mut session = Session::default();
    if let Target::Native(device) = &target {
        session.hostname_saved(device.storage().hostname());
        session.set_navigation_hidden(device.storage().navigation_hidden());
        session.set_twelve_hour(device.storage().twelve_hour());
        session.set_available(false);
        session.home_layout(device.storage().home_layout());
        session.restore_clock(device.storage().clock_state());
        session.startup(device.storage().startup().0);
        let effect = session.boot();
        target.apply(&mut session, now_ms()?, effect)?;
    }
    let mut burst = NavigationBurst::default();
    let mut last_gesture = None;
    let mut title = target.title(last_gesture, session.is_asleep());
    let (width, height) = (display::WIDTH as usize, FRAME_HEIGHT as usize);
    #[cfg(windows)]
    let (width, height) = crate::windows::initial_preview_size(width, height);
    #[cfg(not(windows))]
    let (width, height) = (width / 2, height / 2);
    let mut window = Window::new(
        &title,
        width,
        height,
        WindowOptions {
            resize: true,
            scale_mode: ScaleMode::AspectRatioStretch,
            ..WindowOptions::default()
        },
    )?;
    let keyboard = Keyboard::default();
    window.set_input_callback(Box::new(keyboard.clone()));
    window.set_target_fps(60);
    let mut drawing_confirmation = false;

    'window: while window.is_open() {
        let size = window.get_size();
        let elapsed = monotonic_start.elapsed();
        let now = now_ms()?;
        target.poll(&mut session, now, elapsed)?;
        // Discard input captured while a confirmation is still in the virtual
        // panel's queue. Navigation elsewhere should stay responsive.
        let focused = window.is_active() && !(drawing_confirmation && display_driver.busy());
        let ms = elapsed.as_millis() as u64;
        for gesture in touchbar.poll(
            &window,
            &keyboard,
            focused,
            ms,
            session.navigating(),
            session.typing(),
        ) {
            last_gesture = Some(gesture);
            let effect = session.gesture(gesture);
            burst.record(ms, session.navigating());
            if !target.apply(&mut session, now, effect)? {
                break 'window;
            }
        }
        while let Some(input) = keyboard.next(focused) {
            match input {
                NavigationInput::Touch(zone) => last_gesture = Some(Gesture::Tap(zone)),
                NavigationInput::Sleep => last_gesture = None,
                _ => {}
            }
            let effect = session.input(input);
            burst.record(ms, session.navigating());
            if !target.apply(&mut session, now, effect)? {
                break 'window;
            }
        }
        target.save_clock(&mut session);
        keyboard.set_typing(session.typing() || session.editing_alarm());
        let new_title = target.title(last_gesture, session.is_asleep());
        if new_title != title {
            window.set_title(&new_title);
            title = new_title;
        }
        // Keep polling the e-paper waveform even when the OS has nothing to draw.
        let response = burst.response(ms, touchbar.touching(), session.typing());
        display_driver.preview(
            matches!(response, Response::Wait | Response::Preview) && session.navigating(),
        );
        let indicator_changed = panel.standby(&mut display_driver, session.is_asleep())?;
        // Sample before next_frame marks the prompt as shown, as on the X.
        let confirmation = session.requires_fresh_input();
        let frame = if response == Response::Wait {
            None
        } else {
            session.next_frame(elapsed)
        };
        let changed = match frame {
            Some(frame) => {
                drawing_confirmation = confirmation;
                panel.present_frame(&mut display_driver, frame)?
            }
            None => panel.present(&mut display_driver, None, display::FrameUpdate::Unchanged)?,
        };
        if size.0 > 0 && size.1 > 0 && (indicator_changed || changed || presented_size != size) {
            window.update_with_buffer(
                display_driver.pixels(),
                display::WIDTH as usize,
                FRAME_HEIGHT as usize,
            )?;
            presented_size = size;
        } else {
            window.update();
        }
    }
    Ok(())
}

fn now_ms() -> io::Result<u64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    u64::try_from(elapsed.as_millis()).map_err(io::Error::other)
}
