use super::{CITIES, Clock, Mode, Stopwatch, Tab};
use mintley_api::native::{navigation::NavigationInput as Input, touch::Zone};

pub(super) const PRESETS: [u32; 7] = [10, 60, 300, 900, 1800, 3600, 0];
const TABS: [Tab; 4] = [Tab::Clock, Tab::Alarms, Tab::Timer, Tab::Stopwatch];

fn cycle(index: usize, direction: i32, len: usize) -> usize {
    (index as i32 + direction.signum()).rem_euclid(len as i32) as usize
}

impl Clock {
    /// Back in a tool cancels editing. Back at the tabs leaves Clock, while
    /// active intervals and the stopwatch continue to run in the background.
    pub fn input(&mut self, input: Input) -> bool {
        if input == Input::Back {
            self.mode = match self.mode {
                Mode::Tabs => return false,
                Mode::AlarmEdit(_) => {
                    self.tens = None;
                    Mode::Tabs
                }
                Mode::TimerEdit(_) => Mode::Presets(PRESETS.len() - 1),
                _ => Mode::Tabs,
            };
            return true;
        }
        if self.alarm_selected() {
            match input {
                Input::Group(d) | Input::Page(d) | Input::Vertical(d) => {
                    self.selected = cycle(self.selected, d, self.state.alarms.len());
                    return true;
                }
                Input::Delete => {
                    let alarm = self.state.alarms[self.selected];
                    self.set_alarm(alarm.minute, !alarm.enabled);
                    self.changed = true;
                    return true;
                }
                _ => {}
            }
        }
        if let Mode::AlarmEdit(field) = self.mode {
            match input {
                Input::Character(c) => {
                    if field == 2 && self.format.twelve_hour {
                        match c.to_ascii_lowercase() {
                            'a' => self.set_period(false),
                            'p' => self.set_period(true),
                            _ => (),
                        }
                    } else if let Some(d) = c.to_digit(10) {
                        self.type_digit(field, d);
                    }
                    return true;
                }
                Input::Delete => {
                    if self.tens.take().is_none() {
                        self.mode = Mode::AlarmEdit(if self.format.twelve_hour && field == 2 {
                            1
                        } else {
                            0
                        });
                    }
                    return true;
                }
                _ if input.activates() && self.tens.is_some() => return true,
                _ => self.tens = None,
            }
        }
        let step = match input {
            Input::Touch(Zone::Left) => -1,
            Input::Touch(Zone::Right) => 1,
            Input::Move(d) | Input::Vertical(d) => d.signum(),
            Input::Page(d) | Input::Group(d) => d.signum() * 10,
            _ if input.activates() => 0,
            _ => return true,
        };
        let before = self.state;
        match self.mode {
            Mode::Tabs if step != 0 => self.tab = TABS[cycle(self.tab as usize, step, TABS.len())],
            Mode::Tabs => {
                self.mode = match self.tab {
                    Tab::Clock => Mode::World,
                    Tab::Alarms => {
                        self.draft = u32::from(self.state.alarms[self.selected].minute) * 60;
                        Mode::AlarmEdit(0)
                    }
                    Tab::Timer if self.running() || self.state.paused_ms > 0 => Mode::Countdown,
                    Tab::Timer => Mode::Presets(
                        PRESETS
                            .iter()
                            .position(|&s| s == self.state.timer_seconds)
                            .unwrap_or(PRESETS.len() - 1),
                    ),
                    Tab::Stopwatch => Mode::Stopwatch,
                }
            }
            Mode::World if step == 0 => self.mode = Mode::Tabs,
            Mode::World => self.state.city = cycle(self.state.city, step, CITIES.len()),
            Mode::AlarmEdit(field) | Mode::TimerEdit(field) => self.edit(field, step),
            Mode::Presets(i) if step != 0 => {
                self.mode = Mode::Presets(cycle(i, step, PRESETS.len()))
            }
            Mode::Presets(i) if PRESETS[i] == 0 => {
                self.draft = self.state.timer_seconds;
                self.mode = Mode::TimerEdit(0);
            }
            Mode::Presets(i) => self.start(PRESETS[i]),
            Mode::Countdown => self.countdown(step),
            Mode::Stopwatch => self.stopwatch(step),
        }
        self.changed |= self.state != before;
        true
    }

    pub fn alarm_selected(&self) -> bool {
        self.tab == Tab::Alarms && self.mode == Mode::Tabs
    }

    pub fn editing_alarm(&self) -> bool {
        matches!(self.mode, Mode::AlarmEdit(_))
    }

    fn set_alarm(&mut self, minute: u16, enabled: bool) {
        let alarm = &mut self.state.alarms[self.selected];
        alarm.minute = minute;
        alarm.enabled = enabled;
        // A time saved within the current minute should next ring tomorrow.
        alarm.last_day = self
            .local
            .filter(|&(_, m)| m == minute)
            .map_or(0, |(day, _)| day);
        self.clear(self.selected + 1);
    }

    // Desktop keyboards can enter HHMM directly. The X can always edit
    // either field by one with taps and by ten with swipes.
    fn type_digit(&mut self, field: usize, digit: u32) {
        let max = if field == 0 {
            if self.format.twelve_hour { 12 } else { 23 }
        } else {
            59
        };
        if let Some(tens) = self.tens {
            let value = tens * 10 + digit;
            if value <= max && !(self.format.twelve_hour && field == 0 && value == 0) {
                self.tens = None;
                self.draft = if field == 0 {
                    self.mode = Mode::AlarmEdit(1);
                    let hour = if self.format.twelve_hour {
                        value % 12 + (self.draft / 3600 / 12) * 12
                    } else {
                        value
                    };
                    hour * 3600 + self.draft % 3600
                } else {
                    if self.format.twelve_hour {
                        self.mode = Mode::AlarmEdit(2);
                    }
                    self.draft / 3600 * 3600 + value * 60
                };
            }
        } else if digit <= max / 10 {
            self.tens = Some(digit);
        }
    }

    fn set_period(&mut self, pm: bool) {
        let hour = self.draft / 3600;
        self.draft = (hour % 12 + if pm { 12 } else { 0 }) * 3600 + self.draft % 3600;
    }

    fn edit(&mut self, field: usize, step: i32) {
        let alarm = matches!(self.mode, Mode::AlarmEdit(_));
        if alarm && self.format.twelve_hour && field == 2 {
            if step == 0 {
                self.set_alarm((self.draft / 60) as u16, true);
                self.mode = Mode::Tabs;
            } else {
                self.set_period(step > 0);
            }
        } else if step != 0 && alarm && self.format.twelve_hour && field == 0 {
            let hour = self.draft / 3600;
            let display = (hour % 12 + 11) % 12;
            let next = (display as i32 + step).rem_euclid(12) as u32 + 1;
            self.draft = (next % 12 + (hour / 12) * 12) * 3600 + self.draft % 3600;
        } else if step != 0 {
            let unit = [3600, 60, 1][field];
            let base = if field == 0 { 24 } else { 60 };
            let old = (self.draft as i32 / unit) % base;
            let new = (old + step).rem_euclid(base);
            self.draft = (self.draft as i32 + (new - old) * unit) as u32;
        } else if alarm && field == 1 && self.format.twelve_hour {
            self.mode = Mode::AlarmEdit(2);
        } else if alarm && field == 1 {
            self.set_alarm((self.draft / 60) as u16, true);
            self.mode = Mode::Tabs;
        } else if alarm {
            self.mode = Mode::AlarmEdit(1);
        } else if field < 2 {
            self.mode = Mode::TimerEdit(field + 1);
        } else if self.draft > 0 {
            self.start(self.draft);
        }
    }

    fn start(&mut self, seconds: u32) {
        self.state.timer_seconds = seconds;
        self.state.paused_ms = 0;
        self.set_delay(0, u64::from(seconds) * 1000);
        self.mode = Mode::Countdown;
    }

    fn countdown(&mut self, step: i32) {
        let remaining = self.remaining();
        if step < 0 {
            self.clear(0);
            self.state.paused_ms = 0;
            self.mode = Mode::Tabs;
        } else if remaining == 0 {
            // A timer restored before the clock synchronizes has no anchor yet.
        } else if step > 0 {
            let extended = (remaining + 60_000).min(86_399_000);
            if self.running() {
                self.set_delay(0, extended);
            } else {
                self.state.paused_ms = extended;
            }
        } else if self.running() {
            self.state.paused_ms = remaining;
            self.clear(0);
        } else {
            self.state.paused_ms = 0;
            self.set_delay(0, remaining);
        }
    }

    fn stopwatch(&mut self, step: i32) {
        let ms = self.watch.time(self.ms);
        let running = self.watch.started.is_some();
        match step {
            0 if running => {
                self.watch.elapsed = ms;
                self.watch.started = None;
            }
            0 => self.watch.started = Some(self.ms),
            ..0 if !running => self.watch = Stopwatch::default(),
            1.. if running => {
                self.watch.laps.rotate_right(1);
                self.watch.laps[0] = ms;
                self.watch.lap_count = self.watch.lap_count.saturating_add(1);
            }
            _ => {}
        }
    }
}
